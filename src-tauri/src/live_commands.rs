//! Connection, live data, logs and watchlists.
use crate::{
    AppState,
    commands::{Reply, with},
    error::AppError,
};
use lkdiag_adapters::elm;
use lkdiag_pid::{
    catalogue::{Blocked, SignalQuery},
    engine::{Engine, EngineConfig, ManufacturerSession, SessionPolicy, Transport, discovery::discover},
    live::{LiveBatch, LiveSession, LiveSignal, Pace, Sample, Worker},
    scan::{self, About, ScanReport, ScanUpdate},
    sim::{Demo, Simulator},
    store::{CsvOptions, Exported, LogInfo, LogStart, LogWriter, Store, WatchItem, Watchlist, time},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::Ordering},
};
use tauri::{AppHandle, Manager, State, ipc::Channel};
use ts_rs::TS;

type Sink = Arc<Mutex<Option<Channel<LiveBatch>>>>;

/// The open connection. One at a time.
pub struct Connection {
    worker: Worker,
    sink: Sink,
    adapter: String,
    vehicle: i64,
    demo: bool,
}

/// Kept after the connection ends, so that it can still be saved.
pub struct LastScan {
    report: ScanReport,
    about: About,
    slug: Option<String>,
}

#[derive(Debug, Clone, Deserialize, TS)]
#[ts(export, optional_fields)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConnectTo {
    Demo,
    Serial { path: String, baud: Option<u32> },
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionInfo {
    adapter: String,
    demo: bool,
    voltage: Option<f64>,
    /// "can11" or "can29". `None`: no module answered the standard requests.
    bus: Option<&'static str>,
    bitrate: Option<u32>,
    /// Standard PIDs the car says it has.
    standard_pids: u32,
    /// What the adapter cannot do, in words.
    limits: Vec<&'static str>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct SerialPort {
    path: String,
    product: Option<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct DemoVehicle {
    slug: String,
    year: i32,
}

/// What to poll. Replaces the earlier choice.
#[derive(Debug, Clone, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct LiveRequest {
    slug: Option<String>,
    year: Option<i32>,
    include_shared: bool,
    uids: Vec<String>,
    /// Signals on a visible chart or gauge. They go first.
    focus: Vec<String>,
    pace: Pace,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct LiveStarted {
    /// Channel number of every signal that is polled.
    channels: HashMap<String, u32>,
    /// Signals that are blocked or not in this vehicle's lists.
    missing: Vec<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct LogState {
    #[ts(type = "number")]
    id: i64,
    #[ts(type = "number")]
    saved: u64,
    error: Option<String>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn store(state: &AppState) -> Reply<MutexGuard<'_, Store>> {
    state.store.as_ref().map(|s| lock(s)).map_err(Clone::clone)
}

/// A running scan holds the connection, so it is stopped first.
fn hang_up(state: &AppState) {
    state.stop_scan.store(true, Ordering::Relaxed);
    *lock(&state.connection) = None;
}

fn connected<T>(state: &AppState, f: impl FnOnce(&Connection) -> Reply<T>) -> Reply<T> {
    let open = lock(&state.connection);
    let none = || AppError { code: "not_connected", message: "No adapter is connected.".into() };
    f(open.as_ref().ok_or_else(none)?)
}

#[tauri::command(async)]
pub fn list_ports() -> Reply<Vec<SerialPort>> {
    let ports = lkdiag_adapters::list_ports().map_err(|e| AppError { code: "ports", message: e.to_string() })?;
    Ok(ports.into_iter().map(|p| SerialPort { path: p.path, product: p.product }).collect())
}

/// Connects and asks the car which standard values it has. The demo vehicle sets its own model and year.
#[tauri::command(async)]
pub fn connect(
    state: State<AppState>,
    to: ConnectTo,
    slug: Option<String>,
    year: Option<i32>,
) -> Reply<(ConnectionInfo, Option<DemoVehicle>)> {
    hang_up(&state);
    let mut demo = None;
    let transport: Box<dyn Transport> = match &to {
        ConnectTo::Demo => {
            let d = Demo::open(&state.demo_path)
                .map_err(|e| AppError { code: "demo", message: format!("{e} Reinstall LKdiag.") })?;
            demo = Some(DemoVehicle { slug: d.vehicle, year: d.year });
            Box::new(Simulator::live(d.car))
        }
        ConnectTo::Serial { path, baud } => {
            Box::new(elm::open(path, *baud).map_err(|e| AppError { code: "adapter", message: e.to_string() })?)
        }
    };
    let (slug, year) = match &demo {
        Some(d) => (Some(d.slug.clone()), Some(d.year)),
        None => (slug, year),
    };
    let mut engine = Engine::new(transport, EngineConfig::default());
    let voltage = engine.transport().voltage()?;
    let pids = discover(&mut engine)?;
    let (name, caps) = (engine.transport().name(), engine.transport().capabilities().clone());
    let limits = [
        (!caps.can29, "29-bit CAN"),
        (!caps.ext_addr, "extended addresses"),
        (caps.auto_flow_control && !caps.manual_flow_control, "manual flow control"),
    ];
    let info = ConnectionInfo {
        adapter: name.clone(),
        demo: demo.is_some(),
        voltage,
        bus: pids.as_ref().map(|p| if p.bus == lkdiag_pid::engine::Bus::Can29 { "can29" } else { "can11" }),
        bitrate: pids.as_ref().and_then(|p| p.bitrate),
        standard_pids: pids.as_ref().map_or(0, |p| {
            let all: std::collections::BTreeSet<_> = p.modules.values().flatten().filter(|p| **p % 0x20 != 0).collect();
            all.len() as u32
        }),
        limits: limits.iter().filter(|l| l.0).map(|l| l.1).collect(),
    };

    let (vehicle, learned) = {
        let s = store(&state)?;
        let v = s.vehicle(slug.as_deref(), year)?;
        (v, s.learned(v)?)
    };
    let sink: Sink = Arc::default();
    let (out, own_data) = (sink.clone(), state.store.clone().ok());
    let worker = Worker::start(LiveSession::new(engine, pids, learned), move |session, batch| {
        for (module, rx) in session.take_learned() {
            if let Some(Err(e)) = own_data.as_ref().map(|s| lock(s).learn(vehicle, module, rx)) {
                tracing::warn!("reply ID not saved: {e}");
            }
        }
        // A closed window is no reason to stop a log.
        if let Some(c) = &*lock(&out) {
            let _ = c.send(batch);
        }
    });
    *lock(&state.connection) = Some(Connection { worker, sink, adapter: name, vehicle, demo: demo.is_some() });
    Ok((info, demo))
}

#[tauri::command(async)]
pub fn disconnect(state: State<AppState>) {
    hang_up(&state);
}

#[tauri::command(async)]
pub fn voltage(state: State<AppState>) -> Reply<Option<f64>> {
    connected(&state, |c| Ok(c.worker.call(|s| s.engine().transport().voltage())??))
}

/// Starts sending batches to `channel`.
#[tauri::command(async)]
pub fn live_start(state: State<AppState>, request: LiveRequest, channel: Channel<LiveBatch>) -> Reply<LiveStarted> {
    connected(&state, |c| {
        *lock(&c.sink) = Some(channel);
        Ok(())
    })?;
    live_update(state, request)
}

#[tauri::command(async)]
pub fn live_update(state: State<AppState>, request: LiveRequest) -> Reply<LiveStarted> {
    let mut missing = request.uids.clone();
    let signals = with(&state, |c| {
        let q = SignalQuery {
            slug: request.slug.clone(),
            year: request.year,
            include_shared: request.include_shared,
            uids: Some(request.uids.clone()),
            limit: Some(500),
            ..SignalQuery::default()
        };
        let found = c.list_signals(&q)?.items.into_iter().filter(|s| s.blocked != Some(Blocked::DefinitionError));
        found.filter(|s| s.blocked.is_none()).map(|s| LiveSignal::load(c, s)).collect::<Result<Vec<_>, _>>()
    })?;
    missing.retain(|u| !signals.iter().any(|s| s.summary.uid == *u));
    connected(&state, |c| {
        let channels = c.worker.call(move |session| {
            let uids: Vec<String> = signals.iter().map(|s| s.summary.uid.clone()).collect();
            let channels: HashMap<String, u32> = uids.into_iter().zip(session.set_signals(signals)).collect();
            let focus: Vec<u32> = request.focus.iter().filter_map(|u| channels.get(u).copied()).collect();
            session.set_focus(&focus);
            session.set_pace(request.pace);
            channels
        })?;
        Ok(LiveStarted { channels, missing })
    })
}

#[tauri::command(async)]
pub fn live_stop(state: State<AppState>) -> Reply<()> {
    connected(&state, |c| {
        *lock(&c.sink) = None;
        c.worker.call(|s| s.set_signals(Vec::new()))?;
        Ok(())
    })
}

/// Samples of the last ten minutes, for a chart that has just opened.
#[tauri::command(async)]
pub fn live_history(state: State<AppState>, ch: u32) -> Reply<Vec<Sample>> {
    connected(&state, |c| Ok(c.worker.call(move |s| s.history(ch))?))
}

/// Which diagnostic sessions the user has allowed, for this connection only.
#[tauri::command(async)]
pub fn allow_sessions(state: State<AppState>, extended: bool, advanced: bool) -> Reply<()> {
    let manufacturer = if advanced { [ManufacturerSession::C0, ManufacturerSession::X92].into() } else { [].into() };
    connected(&state, |c| Ok(c.worker.call(move |s| s.allow_sessions(SessionPolicy { extended, manufacturer }))??))
}

#[tauri::command(async)]
pub fn log_start(state: State<AppState>) -> Reply<LogState> {
    drop(store(&state)?);
    let catalogue_version = with(&state, |c| c.info())?.catalogue_version;
    connected(&state, |c| {
        let about = LogStart { vehicle: Some(c.vehicle), catalogue_version, adapter: Some(c.adapter.clone()) };
        let log = LogWriter::start(&state.store_path, &about)?;
        let id = log.session_id;
        c.worker.call(move |s| s.start_log(log))?;
        Ok(LogState { id, saved: 0, error: None })
    })
}

#[tauri::command(async)]
pub fn log_stop(state: State<AppState>) -> Reply<Option<LogState>> {
    connected(&state, |c| {
        let Some(log) = c.worker.call(LiveSession::stop_log)? else { return Ok(None) };
        let id = log.session_id;
        let end = log.finish();
        Ok(Some(LogState { id, saved: end.saved, error: end.error }))
    })
}

#[tauri::command(async)]
pub fn log_status(state: State<AppState>) -> Reply<Option<LogState>> {
    connected(&state, |c| {
        let now = c.worker.call(|s| s.log().map(|l| (l.session_id, l.status())))?;
        Ok(now.map(|(id, l)| LogState { id, saved: l.saved, error: l.error }))
    })
}

#[tauri::command(async)]
pub fn log_list(state: State<AppState>) -> Reply<Vec<LogInfo>> {
    Ok(store(&state)?.logs()?)
}

#[tauri::command(async)]
pub fn log_delete(state: State<AppState>, id: i64) -> Reply<()> {
    Ok(store(&state)?.delete_log(id)?)
}

/// Looks for the modules of the chosen vehicle and reads their fault codes. Returns when the scan has ended.
#[tauri::command(async)]
pub fn scan_start(
    state: State<AppState>,
    slug: Option<String>,
    year: Option<i32>,
    include_shared: bool,
    channel: Channel<ScanUpdate>,
) -> Reply<ScanReport> {
    let known = with(&state, |c| c.modules(slug.as_deref(), year, include_shared))?;
    connected(&state, |c| {
        if c.worker.call(|s| s.log().is_some())? {
            let message = "A log is running. Stop it first, because a scan would leave a gap in it.";
            return Err(AppError { code: "log_running", message: message.into() });
        }
        state.stop_scan.store(false, Ordering::Relaxed);
        let stop = state.stop_scan.clone();
        let report = c.worker.call(move |s| {
            s.scan(known, &stop, |u| {
                let _ = channel.send(u);
            })
        })?;
        let about = About { adapter: c.adapter.clone(), demo: c.demo, ..About::default() };
        *lock(&state.last_scan) = Some(LastScan { report: report.clone(), about, slug });
        Ok(report)
    })
}

/// Does not wait. `scan_start` then returns what was found so far.
#[tauri::command(async)]
pub fn scan_stop(state: State<AppState>) {
    state.stop_scan.store(true, Ordering::Relaxed);
}

/// Saves the last scan as an HTML file in Documents/LKdiag. `when` is its local time, in words.
#[tauri::command(async)]
pub fn scan_save(app: AppHandle, state: State<AppState>, vehicle: String, when: String) -> Reply<String> {
    let credit = with(&state, |c| c.info())?.attribution;
    let last = lock(&state.last_scan);
    let last =
        last.as_ref().ok_or_else(|| AppError { code: "no_scan", message: "There is no scan to save.".into() })?;
    let page = scan::html(&last.report, &About { vehicle, when, credit, ..last.about.clone() });
    let day = time::now_iso().get(..19).unwrap_or_default().replace(':', "").replace('T', "-");
    let name = format!("scan-{}-{day}", last.slug.as_deref().unwrap_or("standard"));
    let path = free_path(&app, &name, &["html"])?;
    std::fs::write(&path, page).map_err(|e| not_saved(e.to_string()))?;
    Ok(path.to_string_lossy().into_owned())
}

fn not_saved(e: String) -> AppError {
    AppError { code: "file", message: format!("The file could not be saved: {e}") }
}

/// A path in Documents/LKdiag that no earlier export uses with any of these endings. It has the first one.
fn free_path(app: &AppHandle, name: &str, endings: &[&str]) -> Reply<PathBuf> {
    let folder = app.path().document_dir().map_err(|e| not_saved(e.to_string()))?.join("LKdiag");
    std::fs::create_dir_all(&folder).map_err(|e| not_saved(e.to_string()))?;
    let free = |n: u32| {
        let suffix = if n == 1 { String::new() } else { format!("-{n}") };
        let path = |ending: &&str| folder.join(format!("{name}{suffix}.{ending}"));
        endings.iter().all(|e| !path(e).exists()).then(|| path(&endings[0]))
    };
    Ok((1..).find_map(free).expect("some name is free"))
}

/// Saves a log as CSV and JSON in Documents/LKdiag. An earlier export is never overwritten.
#[tauri::command(async)]
pub fn export_csv(app: AppHandle, state: State<AppState>, id: i64, options: CsvOptions) -> Reply<Exported> {
    let attribution = with(&state, |c| c.info())?.attribution;
    let store = store(&state)?;
    let log = store.logs()?.into_iter().find(|l| l.id == id).ok_or(lkdiag_pid::store::StoreError::NoSuchLog)?;
    let day = log.started_at.get(..19).unwrap_or_default().replace(':', "").replace('T', "-");
    let name = format!("{}-{day}", log.slug.as_deref().unwrap_or("standard"));
    let path = free_path(&app, &name, &["csv", "json"])?;
    Ok(store.export_csv(id, &path, options, &attribution)?)
}

#[tauri::command(async)]
pub fn watchlist_list(state: State<AppState>) -> Reply<Vec<Watchlist>> {
    Ok(store(&state)?.watchlists()?)
}

#[tauri::command(async)]
pub fn watchlist_save(
    state: State<AppState>,
    id: Option<i64>,
    name: String,
    slug: Option<String>,
    items: Vec<WatchItem>,
) -> Reply<i64> {
    Ok(store(&state)?.save_watchlist(id, &name, slug.as_deref(), &items)?)
}

#[tauri::command(async)]
pub fn watchlist_delete(state: State<AppState>, id: i64) -> Reply<()> {
    Ok(store(&state)?.delete_watchlist(id)?)
}

mod common;
use lkdiag_pid::{
    catalogue::{Catalogue, SignalQuery},
    decode::Quality,
    engine::{Bus, Engine, EngineConfig, SessionPolicy, discovery::discover},
    live::{ChannelState, LiveBatch, LiveSession, LiveSignal, Pace, Sample, SignalSource, Worker},
    sim::{Demo, Fault, Simulator, VirtualCar},
    store::{CsvLayout, CsvOptions, LogStart, LogWriter, Store, WatchItem, time},
};
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::{Duration, Instant},
};

const S: Duration = Duration::from_secs(1);

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lkdiag-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn demo() -> Demo {
    Demo::open(&common::pack("../demo/demo-vehicle.json")).unwrap()
}

/// Signals of the demo car on 11-bit CAN, without a special session.
fn signals(c: &Catalogue, n: usize, want: impl Fn(&LiveSignal) -> bool) -> Vec<LiveSignal> {
    let d = demo();
    let q = SignalQuery { slug: Some(d.vehicle), year: Some(d.year), limit: Some(500), ..SignalQuery::default() };
    let all = [0, 500, 1000]
        .into_iter()
        .flat_map(|offset| c.list_signals(&SignalQuery { offset, ..q.clone() }).unwrap().items);
    all.filter(|s| s.blocked.is_none() && s.transport == "can11" && s.session.is_none())
        .map(|s| LiveSignal::load(c, s).unwrap())
        .filter(|s| s.request.to.rx.is_some() && want(s))
        .take(n)
        .collect()
}

fn session(car: VirtualCar) -> LiveSession {
    let mut engine = Engine::new(Box::new(Simulator::instant(car)), EngineConfig::default());
    let pids = discover(&mut engine).unwrap();
    LiveSession::new(engine, pids, HashMap::new())
}

/// Is there a recording for it?
fn answers(car: &mut LiveSession, s: &LiveSignal) -> bool {
    car.set_signals(vec![s.clone()]);
    let until = car.now() + S;
    while car.now() < until {
        car.step(until).unwrap();
    }
    car.take_batch().samples.iter().any(|x| x.q == Quality::Ok)
}

fn resident_kb() -> Option<u64> {
    let t = std::fs::read_to_string("/proc/self/status").ok()?;
    t.lines().find_map(|l| l.strip_prefix("VmRSS:"))?.trim().strip_suffix(" kB")?.trim().parse().ok()
}

/// Acceptance: 30 simulated minutes, 40 signals, stable memory, no sample lost between engine, log and CSV.
#[test]
fn thirty_minutes_with_forty_signals() {
    let c = common::open();
    let mut probe = session(demo().car);
    let chosen: Vec<LiveSignal> =
        signals(&c, 500, |_| true).into_iter().filter(|s| answers(&mut probe, s)).take(40).collect();
    assert_eq!(chosen.len(), 40);

    let dir = temp("long");
    let db = dir.join("user.sqlite");
    let store = Store::open(&db).unwrap();
    let vehicle = store.vehicle(Some("ford-f-150"), Some(2023)).unwrap();
    let about = LogStart { vehicle: Some(vehicle), catalogue_version: "test".into(), adapter: Some("Demo".into()) };
    let mut live = session(demo().car);
    let numbers = live.set_signals(chosen.clone());
    live.set_pace(Pace::Fast);
    let log = LogWriter::start(&db, &about).unwrap();
    let log_id = log.session_id;
    let begin = live.now();
    live.start_log(log);

    let mut seen: Vec<Sample> = Vec::new();
    let mut memory = Vec::new();
    for minute in 1..=30u32 {
        let until = begin + S * 60 * minute;
        while live.now() < until {
            live.step(until.min(live.now() + S / 15)).unwrap();
            seen.extend(live.take_batch().samples);
        }
        memory.extend(resident_kb());
    }
    let saved = live.stop_log().unwrap().finish();
    assert_eq!((saved.saved, saved.error), (seen.len() as u64, None));
    for ch in &numbers {
        let h = live.history(*ch);
        assert!(h.len() <= 6000 && h[0].t_ms + 600_000 >= h[h.len() - 1].t_ms);
        assert!(h.iter().any(|s| s.q == Quality::Ok), "{}", chosen[*ch as usize].summary.name);
    }
    // The list `seen` belongs to the test, so its own size is taken off.
    if let [.., last] = memory[..] {
        let middle = memory[14];
        let own = (seen.len() / 2 * size_of::<Sample>() / 1024) as u64 * 3;
        println!("resident memory: {middle} KB after 15 min, {last} KB after 30 min");
        assert!(last < middle + own + 20_000, "{memory:?}");
    }

    let base = begin.as_millis() as u64;
    let mut expected: BTreeMap<(u64, String), &Sample> = BTreeMap::new();
    for s in &seen {
        expected.insert((s.t_ms - base, chosen[s.ch as usize].summary.uid.clone()), s);
    }
    assert_eq!(expected.len(), seen.len());

    // Long layout: every cell against the sample the engine gave.
    let path = dir.join("long.csv");
    let done = store.export_csv(log_id, &path, CsvOptions::default(), "credit").unwrap();
    assert_eq!(done.rows, seen.len() as u64);
    let by_uid: HashMap<&str, &LiveSignal> = chosen.iter().map(|s| (&*s.summary.uid, s)).collect();
    let mut file = csv::Reader::from_path(&path).unwrap();
    let head = file.headers().unwrap().clone();
    assert_eq!(
        head.iter().collect::<Vec<_>>().join(", "),
        "time_iso, elapsed_ms, signal_uid, name, module, send_id, service, identifier, raw, value, unit, label, status, quality"
    );
    let info = &store.logs().unwrap()[0];
    let started = time::parse(&info.started_at).unwrap();
    let mut rows = 0;
    for r in file.records() {
        let r = r.unwrap();
        let s = expected[&(r[1].parse().unwrap(), r[2].to_owned())];
        let m = &by_uid[&r[2]].summary;
        assert_eq!(time::parse(&r[0]), Some(started + r[1].parse::<i64>().unwrap()));
        assert_eq!((&r[3], &r[6], &r[7]), (&*m.name, &*m.service, &*m.identifier));
        assert_eq!(r[8].parse().ok(), s.raw);
        assert_eq!(r[9].parse::<f64>().ok().map(f64::to_bits), s.v.map(f64::to_bits));
        assert_eq!(&r[11], s.label.as_deref().unwrap_or_default());
        assert_eq!(&r[13] == "ok", s.q == Quality::Ok);
        rows += 1;
    }
    assert_eq!(rows, seen.len());

    // Wide layout: as many filled cells as samples with a value, each with the same value.
    let path = dir.join("wide.csv");
    store.export_csv(log_id, &path, CsvOptions { layout: CsvLayout::Wide, fill_forward: false }, "credit").unwrap();
    let mut file = csv::Reader::from_path(&path).unwrap();
    assert_eq!(file.headers().unwrap().len(), 42);
    let mut cells = 0;
    for r in file.records() {
        let r = r.unwrap();
        let t: u64 = r[1].replace('.', "").parse().unwrap();
        for (i, cell) in r.iter().skip(2).enumerate().filter(|(_, c)| !c.is_empty()) {
            let s = expected[&(t, chosen[i].summary.uid.clone())];
            match &s.label {
                Some(l) => assert_eq!(cell, l),
                None => assert_eq!(cell.parse::<f64>().ok(), s.v),
            }
            cells += 1;
        }
    }
    assert_eq!(cells, seen.iter().filter(|s| s.v.is_some() || s.label.is_some()).count());

    let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(done.json).unwrap()).unwrap();
    assert_eq!(json["signals"].as_array().unwrap().len(), 40);
    assert_eq!((json["year"].as_i64(), json["vehicle"].as_str()), (Some(2023), Some("ford-f-150")));
    assert!(json["dataCredit"].as_str().unwrap().starts_with("credit"));
    println!("{} samples, log {} KB", seen.len(), std::fs::metadata(&db).unwrap().len() / 1024);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn one_reply_serves_all_signals_of_a_request() {
    let c = common::open();
    let first = signals(&c, 1, |s| s.request.identifier.len() == 2)[0].clone();
    let same =
        signals(&c, 50, |s| s.request.to == first.request.to && s.request.identifier == first.request.identifier);
    let mut live = session(demo().car);
    let before = live.engine().stats().sent;
    live.set_signals(same.clone());
    live.step(live.now() + S).unwrap();
    let b = live.take_batch();
    assert_eq!(live.engine().stats().sent - before, 1);
    assert_eq!(b.samples.len(), same.len());
    assert!(b.samples.iter().all(|s| s.t_ms == b.samples[0].t_ms));
}

/// A slow adapter lengthens all intervals evenly and the shown rate is the real one.
#[test]
fn a_slow_adapter_slows_everything_evenly() {
    let c = common::open();
    let mut probe = session(demo().car);
    let mut seen = Vec::new();
    let chosen: Vec<LiveSignal> = signals(&c, 500, |_| true)
        .into_iter()
        .filter(|s| {
            let key = (s.request.to.clone(), s.request.identifier.clone());
            !seen.contains(&key) && answers(&mut probe, s) && {
                seen.push(key);
                true
            }
        })
        .take(30)
        .map(|mut s| {
            s.summary.poll_interval_s = 0.2;
            s
        })
        .collect();
    let mut sim = Simulator::instant(demo().car);
    sim.capabilities_mut().max_in_flight = 1;
    let mut engine = Engine::new(Box::new(sim), EngineConfig::default());
    let pids = discover(&mut engine).unwrap();
    let mut live = LiveSession::new(engine, pids, HashMap::new());
    let numbers = live.set_signals(chosen);
    let from = live.now() + S * 10;
    let until = from + S * 20;
    let mut counts: HashMap<u32, usize> = HashMap::new();
    let mut batch = live.take_batch();
    while live.now() < until {
        live.step(until).unwrap();
        batch = live.take_batch();
        for s in batch.samples.iter().filter(|s| s.t_ms >= from.as_millis() as u64) {
            *counts.entry(s.ch).or_default() += 1;
        }
    }
    assert!(batch.stats.stretch > 1.5, "{:?}", batch.stats);
    let (least, most) = (counts.values().min().unwrap(), counts.values().max().unwrap());
    assert!(counts.len() == numbers.len() && most - least <= most / 5 + 2, "{counts:?}");
    for (ch, n) in &counts {
        let real = *n as f64 / 20.0;
        assert!((batch.stats.channel_hz[ch] - real).abs() < real * 0.25, "{real} {:?}", batch.stats.channel_hz[ch]);
    }
}

#[test]
fn silence_gives_no_values_and_the_rate_falls_to_zero() {
    let c = common::open();
    let mut probe = session(demo().car);
    let s = signals(&c, 200, |_| true)
        .into_iter()
        .find(|s| s.summary.poll_interval_s <= 1.0 && answers(&mut probe, s))
        .unwrap();
    let request = [&[s.request.service][..], &s.request.identifier].concat();
    let mut car = demo().car;
    car.fail(&s.request.to, &request, (0..5).map(|_| Fault::LoseFrame(99)).chain((0..40).map(|_| Fault::Silence)));
    let mut live = session(car);
    let ch = live.set_signals(vec![s])[0];
    let mut state = None;
    while live.now() < S * 60 {
        live.step(S * 60).unwrap();
        let b = live.take_batch();
        for x in &b.samples {
            assert!(x.q == Quality::Ok || (x.q == Quality::Timeout && x.v.is_none() && x.raw.is_none()));
        }
        state = b.states.into_iter().next_back().or(state);
        if state.as_ref().is_some_and(|s| s.state == ChannelState::NoReply) {
            assert_eq!(live.take_batch().stats.channel_hz[&ch], 0.0);
        }
    }
    assert_eq!(state.unwrap().state, ChannelState::NoReply);
}

#[test]
fn standard_values_go_to_the_module_that_has_them() {
    let c = common::open();
    let q = SignalQuery { query: Some("0C".into()), ..SignalQuery::default() };
    let rpm = c.list_signals(&q).unwrap().items.into_iter().find(|s| s.identifier == "0C").unwrap();
    let rpm = LiveSignal::load(&c, rpm).unwrap();
    // A car on 29-bit CAN. The catalogue lists 7E0 for standard values.
    let mut car = VirtualCar::default();
    let a = lkdiag_pid::engine::Address::new(Bus::Can29, 0x18DA_10F1, Some(0x18DA_F110));
    car.record(&a, &[1, 0x0C], vec![(0x18DA_F110, vec![4, 0x41, 0x0C, 0x1A, 0xF8])]);
    car.add_support_masks(Bus::Can29);
    let mut live = session(car);
    live.set_signals(vec![rpm.clone()]);
    live.step(live.now() + S).unwrap();
    let b = live.take_batch();
    assert_eq!(b.samples[0].v, Some(1726.0));
    assert_eq!(b.states[0].reply_id.as_deref(), Some("18DAF110"));

    // A car that does not list the PID is not asked for it.
    let mut car = VirtualCar::default();
    car.record(&a, &[1, 0x0D], vec![(0x18DA_F110, vec![3, 0x41, 0x0D, 0x1A])]);
    car.add_support_masks(Bus::Can29);
    let mut live = session(car);
    live.set_signals(vec![rpm]);
    live.step(live.now() + S).unwrap();
    let b = live.take_batch();
    assert!(b.samples.is_empty() && b.states[0].state == ChannelState::NotSupported);
}

#[test]
fn sessions_wait_for_consent() {
    let c = common::open();
    let d = demo();
    let mut s = signals(&c, 1, |s| s.request.service == 0x22)[0].clone();
    s.request.session = Some(3);
    let mut live = session(d.car);
    live.set_signals(vec![s]);
    live.step(live.now() + S).unwrap();
    let b = live.take_batch();
    assert!(b.samples.is_empty() && b.states[0].state == ChannelState::NeedsSession, "{b:?}");
    live.allow_sessions(SessionPolicy { extended: true, ..Default::default() }).unwrap();
    live.step(live.now() + S).unwrap();
    assert!(!live.take_batch().samples.is_empty());
}

#[test]
fn a_log_that_was_cut_off_is_closed_and_readable() {
    let dir = temp("crash");
    let db = dir.join("user.sqlite");
    drop(Store::open(&db).unwrap());
    let raw = rusqlite::Connection::open(&db).unwrap();
    raw.execute_batch(
        "INSERT INTO log_session(id, catalogue_version, started_at) VALUES(1,'v','2027-01-01T10:00:00.000Z');
         INSERT INTO log_channel VALUES(1,1,'u','=SUM(A1)','-mod','7E0',NULL,'22','F40C','@unit','confirmed','{}');
         INSERT INTO log_sample(channel_id,t_ms,value,label,quality,raw) VALUES(1,0,-1.5,NULL,'ok','-3'),
            (1,500,NULL,NULL,'timeout',NULL),(1,61000,2.0,'+on','ok','2');",
    )
    .unwrap();
    drop(raw);
    let store = Store::open(&db).unwrap();
    let info = &store.logs().unwrap()[0];
    assert_eq!(info.ended_at.as_deref(), Some("2027-01-01T10:01:01.000Z"));
    assert!(info.note.as_deref().unwrap().contains("closed during this log"));
    // Text that looks like a formula is made safe. Negative numbers stay numbers.
    let csv = |layout, fill_forward| {
        let p = dir.join("x.csv");
        store.export_csv(1, &p, CsvOptions { layout, fill_forward }, "").unwrap();
        std::fs::read_to_string(p).unwrap()
    };
    let long = csv(CsvLayout::Long, false);
    assert!(long.contains(",'=SUM(A1),'-mod,7E0,22,F40C,-3,-1.5,'@unit,,confirmed,ok\r\n"), "{long}");
    let wide = csv(CsvLayout::Wide, true);
    assert_eq!(
        wide,
        "time_iso,elapsed_s,'=SUM(A1) [@unit]\r\n2027-01-01T10:00:00.000Z,0.000,-1.5\r\n\
         2027-01-01T10:00:00.500Z,0.500,\r\n2027-01-01T10:01:01.000Z,61.000,'+on\r\n"
    );
    store.delete_log(1).unwrap();
    assert!(store.logs().unwrap().is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn watchlists_and_learned_reply_ids_are_kept() {
    let dir = temp("store");
    let db = dir.join("user.sqlite");
    let mut store = Store::open(&db).unwrap();
    let item = |uid: &str| WatchItem {
        uid: uid.into(),
        name: "N".into(),
        identifier: "0C".into(),
        widget: "graph".into(),
        low: None,
        high: Some(90.0),
    };
    let id = store.save_watchlist(None, "Battery", Some("kia-ev6"), &[item("b"), item("a")]).unwrap();
    store.save_watchlist(Some(id), "Battery 2", Some("kia-ev6"), &[item("c"), item("a")]).unwrap();
    let v = store.vehicle(Some("kia-ev6"), None).unwrap();
    assert_eq!(store.vehicle(Some("kia-ev6"), None).unwrap(), v);
    let (one, two) = ((Bus::Can11, 0x746, None), (Bus::Can11, 0x6F1, Some(0x12)));
    for (m, rx) in [(one, 0x74E), (one, 0x74E), (two, 0x612), (two, 0x613)] {
        store.learn(v, m, rx).unwrap();
    }
    drop(store);
    let store = Store::open(&db).unwrap();
    let lists = store.watchlists().unwrap();
    assert_eq!((lists.len(), &*lists[0].name), (1, "Battery 2"));
    assert_eq!(lists[0].items, [item("c"), item("a")]);
    // Two modules answered the second request ID, so neither is assumed.
    assert_eq!(store.learned(v).unwrap(), HashMap::from([(one, 0x74E)]));
    store.delete_watchlist(id).unwrap();
    assert!(store.watchlists().unwrap().is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

/// J1939 is listened to. Until that is built, such a signal says so and nothing is sent for it.
#[test]
fn a_signal_that_is_listened_to_is_never_asked() {
    let c = common::open();
    let mut heavy = signals(&c, 1, |_| true).remove(0);
    assert_ne!(heavy.source, SignalSource::J1939);
    heavy.source = SignalSource::J1939;
    let mut s = session(demo().car);
    s.set_signals(vec![heavy]);
    s.step(s.now() + S).unwrap();
    let b = s.take_batch();
    assert!(b.samples.is_empty());
    assert_eq!(b.states[0].state, ChannelState::Unavailable);
    assert_eq!(c.info().unwrap().heavy_duty, 0);
}

/// In real time and on its own thread, as in the app.
#[test]
fn the_worker_streams_at_most_fifteen_batches_per_second() {
    let c = common::open();
    let chosen = signals(&c, 40, |_| true);
    let mut engine = Engine::new(Box::new(Simulator::live(demo().car)), EngineConfig::default());
    let pids = discover(&mut engine).unwrap();
    let batches = Arc::new(Mutex::new(Vec::new()));
    let sink = batches.clone();
    let worker =
        Worker::start(LiveSession::new(engine, pids, HashMap::new()), move |_, b| sink.lock().unwrap().push(b));
    assert_eq!(worker.call(move |s| s.set_signals(chosen).len()).unwrap(), 40);
    // A busy computer sleeps longer than asked, so this waits for the samples and checks the rate against the real time.
    let started = Instant::now();
    let samples = |b: &[LiveBatch]| b.iter().map(|b| b.samples.len()).sum::<usize>();
    while started.elapsed() < S * 2 || samples(&batches.lock().unwrap()) <= 40 {
        assert!(started.elapsed() < S * 30, "only {} samples", samples(&batches.lock().unwrap()));
        std::thread::sleep(S / 20);
    }
    drop(worker);
    let most = started.elapsed().as_secs_f64() * 15.0 + 2.0;
    let b = batches.lock().unwrap();
    assert!(b.len() >= 8 && b.len() as f64 <= most, "{} batches, at most {most}", b.len());
}

/// Polling waits for a scan, and goes on after it.
#[test]
fn a_scan_takes_its_turn_between_live_values() {
    let c = common::open();
    let demo = demo();
    let known = c.modules(Some(&demo.vehicle), Some(demo.year), false).unwrap();
    let mut s = session(demo.car);
    let pool = signals(&c, 20, |s| s.summary.send_id == "7E0");
    let signal = pool.into_iter().find(|x| answers(&mut s, x)).unwrap();
    let mut updates = 0;
    let r = s.scan(known, &AtomicBool::new(false), |_| updates += 1);
    assert!(r.modules.len() >= 3 && updates > r.modules.len());
    assert!(s.take_batch().samples.is_empty(), "nothing old is sent as new");
    // The next value comes when the signal's own interval is over.
    let until = s.now() + Duration::from_secs_f64(signal.summary.poll_interval_s) + S;
    while s.now() < until {
        s.step(until).unwrap();
    }
    assert!(s.take_batch().samples.iter().any(|x| x.q == Quality::Ok));
}

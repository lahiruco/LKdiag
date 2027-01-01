use super::{Result, connect, time};
use crate::{
    decode::Quality,
    live::{ChannelStatus, LiveSignal, Sample},
};
use rusqlite::Connection;
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

const COMMIT_EVERY: Duration = Duration::from_millis(500);

/// What a log says about itself.
#[derive(Debug, Clone)]
pub struct LogStart {
    pub vehicle: Option<i64>,
    pub catalogue_version: String,
    pub adapter: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct LogStatus {
    /// Samples that are safely in the database.
    pub saved: u64,
    pub error: Option<String>,
}

enum Message {
    Channel { ch: u32, row: Box<ChannelRow> },
    ReplyId { ch: u32, id: String },
    Sample(Sample),
}

struct ChannelRow {
    uid: String,
    name: String,
    module: Option<String>,
    send_id: String,
    reply_id: Option<String>,
    service: String,
    identifier: String,
    unit: Option<String>,
    status: String,
    definition: String,
}

/// Writes one log on its own thread. Sending a sample never waits for the disk.
pub struct LogWriter {
    pub session_id: i64,
    started: Duration,
    /// Reply ID last written per channel.
    channels: HashMap<u32, Option<String>>,
    out: Option<Sender<Message>>,
    status: Arc<Mutex<LogStatus>>,
    thread: Option<JoinHandle<()>>,
}

impl LogWriter {
    pub fn start(path: &Path, about: &LogStart) -> Result<Self> {
        let db = connect(path)?;
        db.execute(
            "INSERT INTO log_session(user_vehicle_id, catalogue_version, adapter, started_at) VALUES(?1,?2,?3,?4)",
            (about.vehicle, &about.catalogue_version, &about.adapter, time::now_iso()),
        )?;
        let session_id = db.last_insert_rowid();
        let (out, inbox) = channel();
        let status = Arc::new(Mutex::new(LogStatus::default()));
        let shared = status.clone();
        let thread = std::thread::spawn(move || {
            if let Err(e) = write(db, session_id, &inbox, &shared) {
                tracing::error!("log stopped: {e}");
                shared.lock().unwrap_or_else(PoisonError::into_inner).error = Some(e.to_string());
            }
        });
        Ok(Self {
            session_id,
            started: Duration::ZERO,
            channels: HashMap::new(),
            out: Some(out),
            status,
            thread: Some(thread),
        })
    }

    /// Sample times count from here.
    pub(crate) fn start_at(&mut self, now: Duration) {
        self.started = now;
    }

    pub(crate) fn add_channel(&mut self, s: &LiveSignal, status: &ChannelStatus) {
        if self.channels.contains_key(&status.ch) {
            return;
        }
        let m = &s.summary;
        // The bus and module really used. They can differ from the catalogue for standard values.
        let reply_id = status.reply_id.clone().or_else(|| m.reply_id.clone());
        let definition = serde_json::json!({
            "signal": m,
            "definition": s.detail,
            "decoding": s.request.definition.spec,
            "testerAddress": s.request.to.tester,
            "forceFlowControl": s.request.to.force_flow_control,
        });
        let row = ChannelRow {
            uid: m.uid.clone(),
            name: m.name.clone(),
            module: m.module.clone(),
            send_id: m.send_id.clone(),
            reply_id: reply_id.clone(),
            service: m.service.clone(),
            identifier: m.identifier.clone(),
            unit: m.unit.clone(),
            status: serde_json::to_value(m.status).ok().and_then(|v| Some(v.as_str()?.to_owned())).unwrap_or_default(),
            definition: definition.to_string(),
        };
        self.channels.insert(status.ch, reply_id);
        self.send(Message::Channel { ch: status.ch, row: Box::new(row) });
    }

    pub(crate) fn push(&mut self, sample: &Sample, status: &ChannelStatus) {
        if let (Some(known), Some(id)) = (self.channels.get_mut(&sample.ch), &status.reply_id)
            && known.as_ref() != Some(id)
        {
            *known = Some(id.clone());
            self.send(Message::ReplyId { ch: sample.ch, id: id.clone() });
        }
        let t_ms = sample.t_ms.saturating_sub(self.started.as_millis() as u64);
        self.send(Message::Sample(Sample { t_ms, ..sample.clone() }));
    }

    fn send(&self, m: Message) {
        // Fails only after a write error, which `status` reports.
        if let Some(out) = &self.out {
            let _ = out.send(m);
        }
    }

    pub fn status(&self) -> LogStatus {
        self.status.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Writes what is left and closes the log.
    pub fn finish(mut self) -> LogStatus {
        self.close();
        self.status()
    }

    fn close(&mut self) {
        self.out = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for LogWriter {
    fn drop(&mut self) {
        self.close();
    }
}

fn quality_text(q: Quality) -> &'static str {
    match q {
        Quality::Ok => "ok",
        Quality::NoData => "no_data",
        Quality::Timeout => "timeout",
        Quality::Refused => "refused",
        Quality::ShortReply => "short_reply",
    }
}

fn write(mut db: Connection, session: i64, inbox: &Receiver<Message>, status: &Mutex<LogStatus>) -> Result<()> {
    // Database ID and time of the last sample, per channel.
    let mut rows: HashMap<u32, (i64, i64)> = HashMap::new();
    let mut open = true;
    while open {
        // Sleeps until there is something to write, then collects for half a second.
        let Ok(first) = inbox.recv() else { break };
        let t = db.transaction()?;
        let mut saved = 0;
        {
            let mut insert = t.prepare_cached(
                "INSERT INTO log_sample(channel_id, t_ms, value, label, quality, raw) VALUES(?1,?2,?3,?4,?5,?6)",
            )?;
            let until = Instant::now() + COMMIT_EVERY;
            let mut next = Some(first);
            while let Some(m) = next.take() {
                match m {
                    Message::Channel { ch, row: r } => {
                        t.execute(
                            "INSERT INTO log_channel(session_id, signal_uid, name, module, send_id, reply_id, service,
                                                     identifier, unit, status, definition_json)
                             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                            (
                                session,
                                r.uid,
                                r.name,
                                r.module,
                                r.send_id,
                                r.reply_id,
                                r.service,
                                r.identifier,
                                r.unit,
                                r.status,
                                r.definition,
                            ),
                        )?;
                        rows.insert(ch, (t.last_insert_rowid(), -1));
                    }
                    Message::ReplyId { ch, id } => {
                        if let Some((row, _)) = rows.get(&ch) {
                            t.execute("UPDATE log_channel SET reply_id=?2 WHERE id=?1", (row, id))?;
                        }
                    }
                    Message::Sample(s) => {
                        if let Some((row, last)) = rows.get_mut(&s.ch) {
                            // Time is part of the key. Two samples in one millisecond must both be kept.
                            *last = (s.t_ms as i64).max(*last + 1);
                            let raw = s.raw.map(|r| r.to_string());
                            insert.execute((*row, *last, s.v, s.label, quality_text(s.q), raw))?;
                            saved += 1;
                        }
                    }
                }
                match inbox.recv_timeout(until.saturating_duration_since(Instant::now())) {
                    Ok(m) => next = Some(m),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => open = false,
                }
            }
        }
        t.commit()?;
        status.lock().unwrap_or_else(PoisonError::into_inner).saved += saved;
    }
    db.execute("UPDATE log_session SET ended_at=?2 WHERE id=?1", (session, time::now_iso()))?;
    Ok(())
}

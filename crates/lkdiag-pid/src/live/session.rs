use super::{
    ChannelState, ChannelStatus, HISTORY, LiveBatch, LiveStats, Pace, Sample, SignalSource,
    scheduler::{RequestKey, Scheduler},
};
use crate::{
    catalogue::{Catalogue, CatalogueError, KnownModule, ListRole, SignalDetail, SignalRequest, SignalSummary},
    decode::{self, Quality},
    engine::{
        Address, AnswerKind, Completed, Engine, ModuleKey, Outcome, ReadRequest, SessionPolicy, TransportError,
        Unavailable, discovery::StandardPids, health::Health, nrc,
    },
    scan::{self, ScanReport, ScanUpdate},
    store::LogWriter,
};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::atomic::AtomicBool,
    time::Duration,
};

/// 10 minutes at the fastest pace.
const HISTORY_SAMPLES: usize = 6000;

/// A signal with everything needed to read, show and log it.
#[derive(Debug, Clone)]
pub struct LiveSignal {
    pub summary: SignalSummary,
    pub detail: SignalDetail,
    pub request: SignalRequest,
    pub source: SignalSource,
}

impl LiveSignal {
    pub fn load(catalogue: &Catalogue, summary: SignalSummary) -> Result<Self, CatalogueError> {
        if summary.blocked.is_some() {
            return Err(CatalogueError::NoTransport);
        }
        let request = catalogue.request(&summary.uid)?;
        let source = SignalSource::of(&summary.transport, request.service).ok_or(CatalogueError::NoTransport)?;
        Ok(Self { detail: catalogue.get_signal(&summary.uid)?, request, source, summary })
    }
}

pub(crate) struct Channel {
    pub signal: LiveSignal,
    pub status: ChannelStatus,
    ring: VecDeque<Sample>,
}

/// Everything that runs on one connection. Not a thread: `step` does a little work and returns.
pub struct LiveSession {
    engine: Engine,
    pids: Option<StandardPids>,
    scheduler: Scheduler,
    /// Channels keep their number while the connection is open, also when removed and added again.
    numbers: HashMap<String, u32>,
    channels: BTreeMap<u32, Channel>,
    /// Reply IDs seen for requests without one in the catalogue.
    learned: HashMap<ModuleKey, u32>,
    fresh_replies: Vec<(ModuleKey, u32)>,
    pending: Vec<Sample>,
    changed: Vec<u32>,
    finished: VecDeque<Duration>,
    log: Option<LogWriter>,
}

impl LiveSession {
    pub fn new(engine: Engine, pids: Option<StandardPids>, learned: HashMap<ModuleKey, u32>) -> Self {
        Self {
            engine,
            pids,
            scheduler: Scheduler::default(),
            numbers: HashMap::new(),
            channels: BTreeMap::new(),
            learned,
            fresh_replies: Vec::new(),
            pending: Vec::new(),
            changed: Vec::new(),
            finished: VecDeque::new(),
            log: None,
        }
    }

    pub fn engine(&mut self) -> &mut Engine {
        &mut self.engine
    }

    pub fn now(&self) -> Duration {
        self.engine.now()
    }

    /// Chooses what is polled. Returns the channel number of every signal, in the same order.
    pub fn set_signals(&mut self, signals: Vec<LiveSignal>) -> Vec<u32> {
        let mut old = std::mem::take(&mut self.channels);
        let mut wanted = Vec::new();
        let mut numbers = Vec::new();
        for signal in signals {
            let next = self.numbers.len() as u32;
            let ch = *self.numbers.entry(signal.summary.uid.clone()).or_insert(next);
            numbers.push(ch);
            if self.channels.contains_key(&ch) {
                continue;
            }
            let mut channel = old.remove(&ch).unwrap_or_else(|| Channel {
                signal,
                status: ChannelStatus { ch, state: ChannelState::Waiting, detail: None, reply_id: None },
                ring: VecDeque::new(),
            });
            match self.key(&channel.signal) {
                Ok(key) => {
                    if channel.signal.summary.list == ListRole::Standard {
                        // Where it is really asked, which depends on the car.
                        channel.signal.summary.send_id = key.to.bus.id_text(key.to.tx);
                        channel.signal.summary.reply_id = key.to.rx.map(|rx| key.to.bus.id_text(rx));
                    }
                    let every = Duration::from_secs_f64(channel.signal.summary.poll_interval_s.clamp(0.1, 86_400.0));
                    wanted.push((key, ch, every));
                }
                Err((state, detail)) => {
                    channel.status.state = state;
                    channel.status.detail = Some(detail.into());
                }
            }
            self.changed.push(ch);
            self.channels.insert(ch, channel);
        }
        self.scheduler.set(wanted);
        for s in &mut self.scheduler.slots {
            if s.key.to.rx.is_none()
                && s.to.rx.is_none()
                && let Some(rx) = self.learned.get(&s.key.to.module())
            {
                s.to = answering_module(&s.key.to, *rx);
            }
        }
        if let Some(log) = &mut self.log {
            self.channels.values().for_each(|c| log.add_channel(&c.signal, &c.status));
        }
        numbers
    }

    /// The request for a signal, or why there is none.
    fn key(&self, s: &LiveSignal) -> Result<RequestKey, (ChannelState, &'static str)> {
        if !s.source.is_asked() {
            return Err((ChannelState::Unavailable, "LKdiag cannot listen to heavy vehicles yet."));
        }
        let r = &s.request;
        let request = ReadRequest::read(r.service, &r.identifier)
            .map_err(|_| (ChannelState::Unavailable, "LKdiag does not send this kind of request."))?;
        let mut to = r.to.clone();
        // The car says itself which standard values it has, and which module has them.
        if let (ListRole::Standard, Some(pids), [pid]) = (s.summary.list, &self.pids, &r.identifier[..]) {
            let Some((rx, _)) = pids.modules.iter().find(|(_, list)| list.contains(pid)) else {
                return Err((ChannelState::NotSupported, "This car does not report this standard value."));
            };
            to = answering_module(&Address::functional(pids.bus), *rx);
        }
        Ok(RequestKey { to, request, session: r.session.filter(|s| *s != 1) })
    }

    /// Signals on a visible chart or gauge. They go first.
    pub fn set_focus(&mut self, channels: &[u32]) {
        for s in &mut self.scheduler.slots {
            s.focus = s.channels.iter().any(|c| channels.contains(c));
        }
    }

    pub fn set_pace(&mut self, pace: Pace) {
        if self.scheduler.pace == pace {
            return;
        }
        self.scheduler.pace = pace;
        // A long wait that was set at the old pace must not hold back the new one.
        let now = self.now();
        self.scheduler.slots.iter_mut().for_each(|s| s.health.wake(now));
    }

    /// Changes which diagnostic sessions are allowed, and tries again what was missing one.
    pub fn allow_sessions(&mut self, policy: SessionPolicy) -> Result<(), TransportError> {
        *self.engine.sessions() = policy;
        self.engine.close_sessions()?;
        for s in &mut self.scheduler.slots {
            if s.health.health() == Health::Unavailable {
                s.health = Default::default();
            }
        }
        Ok(())
    }

    /// Sends what is due and waits for one result, at most until `until`.
    pub fn step(&mut self, until: Duration) -> Result<(), TransportError> {
        while let Some(i) = self.scheduler.due(self.engine.now(), |a| self.engine.can_submit(a)) {
            let s = &self.scheduler.slots[i];
            let (to, request, session) = (s.to.clone(), s.key.request.clone(), s.key.session);
            let now = self.engine.now();
            let id = self.engine.submit(to, request, session)?;
            self.scheduler.sent(i, id, now);
        }
        // Wake for the next request, unless it waits for its module or the adapter anyway.
        let now = self.engine.now();
        let wake = self.scheduler.next_due().filter(|t| *t > now).map_or(until, |t| t.min(until));
        if let Some(c) = self.engine.poll(wake)? {
            self.on_result(c);
        }
        Ok(())
    }

    fn on_result(&mut self, c: Completed) {
        self.finished.push_back(c.finished_at);
        let Some(i) = self.scheduler.slots.iter().position(|s| s.in_flight == Some(c.id)) else { return };
        let stretch = self.scheduler.stretch(self.engine.transport().capabilities().max_in_flight);
        self.scheduler.finished(i, &c.outcome, c.finished_at, stretch);
        // Several modules may answer a request without a reply ID. The one with data and the lowest ID is used,
        // and from then on asked directly.
        let answer = match &c.outcome {
            Outcome::Answered(a) => a.iter().min_by_key(|a| (matches!(a.kind, AnswerKind::Refused(_)), a.from)),
            _ => None,
        };
        let slot = &mut self.scheduler.slots[i];
        if let Some(a) = answer.filter(|a| slot.key.to.rx.is_none() && matches!(a.kind, AnswerKind::Data(_))) {
            slot.to = answering_module(&slot.key.to, a.from);
            // Another broadcast request may be answered by another module, so that is not remembered.
            let module = slot.key.to.module();
            if !slot.key.to.is_functional() && self.learned.insert(module, a.from) != Some(a.from) {
                self.fresh_replies.push((module, a.from));
            }
        } else if slot.health.health() == Health::NoReply {
            slot.to = slot.key.to.clone();
        }
        let (state, detail) = state(slot.health.health(), &c.outcome, slot.key.session);
        let (quality, data) = match (&c.outcome, answer.map(|a| &a.kind)) {
            (_, Some(AnswerKind::Data(d))) => (Quality::Ok, Some(d)),
            (_, Some(AnswerKind::Refused(_))) => (Quality::Refused, None),
            (Outcome::Incomplete, _) => (Quality::ShortReply, None),
            (Outcome::Unavailable(Unavailable::SessionRefused { .. }), _) => (Quality::Refused, None),
            (Outcome::Unavailable(_), _) => (Quality::NoData, None),
            _ => (Quality::Timeout, None),
        };
        let reply_id = answer.map(|a| c.to.bus.id_text(a.from));
        let asked = !matches!(c.outcome, Outcome::Unavailable(_));
        let t_ms = c.finished_at.as_millis() as u64;
        for ch in slot.channels.clone() {
            let Some(channel) = self.channels.get_mut(&ch) else { continue };
            let d = &channel.signal.request.definition;
            let empty = Sample { ch, t_ms, v: None, raw: None, label: None, in_range: true, q: quality };
            let sample = match data.map(|bytes| decode::read(&d.spec, &d.labels, bytes)) {
                Some(Ok(r)) => {
                    Sample { v: r.value, raw: r.raw, label: r.label, in_range: r.in_range, q: r.quality, ..empty }
                }
                Some(Err(_)) => Sample { q: Quality::NoData, ..empty },
                None => empty,
            };
            let status = ChannelStatus {
                ch,
                state,
                detail: detail.clone(),
                reply_id: reply_id.clone().or_else(|| channel.status.reply_id.clone()),
            };
            if channel.status != status {
                channel.status = status;
                self.changed.push(ch);
            }
            if asked {
                if let Some(log) = &mut self.log {
                    log.push(&sample, &channel.status);
                }
                let oldest = t_ms.saturating_sub(HISTORY.as_millis() as u64);
                while channel.ring.len() >= HISTORY_SAMPLES || channel.ring.front().is_some_and(|s| s.t_ms < oldest) {
                    channel.ring.pop_front();
                }
                channel.ring.push_back(sample.clone());
                self.pending.push(sample);
            }
        }
    }

    /// Looks for modules and reads their fault codes. Polling waits until it is done.
    pub fn scan(
        &mut self,
        known: Vec<KnownModule>,
        stop: &AtomicBool,
        on_update: impl FnMut(ScanUpdate),
    ) -> ScanReport {
        // Nothing keeps them open during the scan.
        if let Err(e) = self.engine.close_sessions() {
            tracing::warn!("{e}");
        }
        let targets = scan::targets(known, self.pids.as_ref(), &self.learned);
        let (report, found) = scan::run(&mut self.engine, &targets, self.pids.as_ref(), stop, on_update);
        for (module, rx) in found {
            if self.learned.insert(module, rx) != Some(rx) {
                self.fresh_replies.push((module, rx));
            }
        }
        report
    }

    /// Everything since the last call.
    pub fn take_batch(&mut self) -> LiveBatch {
        let now = self.now();
        let window = Duration::from_secs(3);
        while self.finished.front().is_some_and(|t| *t + window < now) {
            self.finished.pop_front();
        }
        self.changed.sort_unstable();
        self.changed.dedup();
        let states = self.changed.drain(..).filter_map(|c| Some(self.channels.get(&c)?.status.clone())).collect();
        let stats = self.engine.stats();
        let rates = self.scheduler.slots.iter().flat_map(|s| {
            let hz = Scheduler::rate(s, now);
            s.channels.iter().map(move |c| (*c, hz))
        });
        LiveBatch {
            t_ms: now.as_millis() as u64,
            samples: std::mem::take(&mut self.pending),
            states,
            stats: LiveStats {
                requests_per_second: self.finished.len() as f64 / window.min(now.max(BATCH_MIN)).as_secs_f64(),
                timeouts: stats.timeouts,
                lost_replies: stats.lost_messages,
                channel_hz: rates.collect(),
                stretch: self.scheduler.stretch(self.engine.transport().capabilities().max_in_flight),
            },
            ended: None,
        }
    }

    /// The samples still in memory, oldest first.
    pub fn history(&self, ch: u32) -> Vec<Sample> {
        self.channels.get(&ch).map(|c| c.ring.iter().cloned().collect()).unwrap_or_default()
    }

    /// Reply IDs found since the last call, to be remembered for this vehicle.
    pub fn take_learned(&mut self) -> Vec<(ModuleKey, u32)> {
        std::mem::take(&mut self.fresh_replies)
    }

    /// Starts writing every new sample to `log`.
    pub fn start_log(&mut self, mut log: LogWriter) {
        log.start_at(self.now());
        self.channels.values().for_each(|c| log.add_channel(&c.signal, &c.status));
        self.log = Some(log);
    }

    pub fn log(&self) -> Option<&LogWriter> {
        self.log.as_ref()
    }

    pub fn stop_log(&mut self) -> Option<LogWriter> {
        self.log.take()
    }
}

const BATCH_MIN: Duration = Duration::from_millis(100);

/// The same request, sent to the one module that answered it.
fn answering_module(to: &Address, rx: u32) -> Address {
    let tx = to.flow_control_id(rx).unwrap_or(to.tx);
    Address { tx, rx: Some(rx), ..to.clone() }
}

fn state(health: Health, outcome: &Outcome, session: Option<u8>) -> (ChannelState, Option<String>) {
    match (health, outcome) {
        (_, Outcome::BusError(text)) => (ChannelState::NoReply, Some(text.clone())),
        (Health::Ok, Outcome::Timeout) => (ChannelState::Waiting, None),
        (Health::Ok, Outcome::Incomplete) => (ChannelState::Live, Some("Part of a reply was lost.".into())),
        (Health::Ok, _) => (ChannelState::Live, None),
        (Health::NoReply, _) => {
            (ChannelState::NoReply, Some("The module does not answer. LKdiag tries again every 10 seconds.".into()))
        }
        (Health::Refused(n), _) => (ChannelState::Refused, Some(nrc::text(n))),
        (Health::NotSupported(n), _) => (ChannelState::NotSupported, Some(nrc::text(n))),
        (Health::Locked, _) => (ChannelState::Locked, Some(nrc::text(0x33))),
        (Health::Unavailable, Outcome::Unavailable(Unavailable::Adapter(what))) => {
            (ChannelState::Unavailable, Some(format!("This adapter does not support {what}.")))
        }
        (Health::Unavailable, _) => {
            let text = match session {
                Some(0x03) => "This value needs an extended diagnostic session. Allow it to read the value.",
                _ => "This value needs a manufacturer session. It can be allowed under Advanced for this vehicle.",
            };
            (ChannelState::NeedsSession, Some(text.into()))
        }
    }
}

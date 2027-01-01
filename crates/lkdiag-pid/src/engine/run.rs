use super::{
    Address, Answer, AnswerKind, Event, OutFrame, ReadRequest, SessionPolicy, Transport, TransportError,
    address::ModuleKey,
    exchange::{Exchange, PENDING_LIMIT},
};
use std::{collections::HashMap, collections::VecDeque, time::Duration};

const KEEP_ALIVE: Duration = Duration::from_secs(2);
/// An ELM-type adapter listens this long after a request that asks for no reply.
const NO_REPLY_WAIT: Duration = Duration::from_millis(40);
const ADAPTER_SLACK: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Default)]
pub struct EngineConfig {
    /// Overrides the adapter's own first-reply timeout.
    pub first_reply_timeout: Option<Duration>,
    pub sessions: SessionPolicy,
}

/// Why a request was not sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unavailable {
    /// The user has not allowed this diagnostic session.
    SessionNotAllowed(u8),
    /// The module refused to change session.
    SessionRefused { session: u8, nrc: Option<u8> },
    /// The adapter cannot do this. The text names what is missing.
    Adapter(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// At least one module answered. Answers from different modules stay separate.
    Answered(Vec<Answer>),
    /// A reply started but a frame went missing.
    Incomplete,
    Timeout,
    Unavailable(Unavailable),
    /// The adapter reported a bus problem for this request.
    BusError(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completed {
    pub id: u64,
    pub to: Address,
    pub request: ReadRequest,
    pub outcome: Outcome,
    pub finished_at: Duration,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub sent: u64,
    pub timeouts: u64,
    /// Long replies that were dropped because a frame was missing.
    pub lost_messages: u64,
}

struct OpenSession {
    session: u8,
    to: Address,
    last_used: Duration,
}

/// Runs requests over one connection. At most one request per module, and as many modules as the adapter allows.
pub struct Engine {
    transport: Box<dyn Transport>,
    config: EngineConfig,
    next_id: u64,
    in_flight: Vec<Exchange>,
    finished: VecDeque<Completed>,
    sessions: HashMap<ModuleKey, OpenSession>,
    stats: Stats,
}

impl Engine {
    pub fn new(transport: Box<dyn Transport>, config: EngineConfig) -> Self {
        Self {
            transport,
            config,
            next_id: 1,
            in_flight: Vec::new(),
            finished: VecDeque::new(),
            sessions: HashMap::new(),
            stats: Stats::default(),
        }
    }

    pub fn now(&self) -> Duration {
        self.transport.now()
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    pub fn transport(&mut self) -> &mut dyn Transport {
        &mut *self.transport
    }

    pub fn sessions(&mut self) -> &mut SessionPolicy {
        &mut self.config.sessions
    }

    pub fn can_submit(&self, to: &Address) -> bool {
        self.in_flight.len() < self.transport.capabilities().max_in_flight.max(1)
            && self.in_flight.iter().all(|x| x.to.module() != to.module())
    }

    /// Sends a request now. Its result comes from [`poll`](Self::poll) under the returned number.
    /// Call only when [`can_submit`](Self::can_submit) is true; otherwise this waits for a free place.
    pub fn submit(&mut self, to: Address, request: ReadRequest, session: Option<u8>) -> Result<u64, TransportError> {
        while !self.can_submit(&to) {
            self.pump(Duration::MAX)?;
        }
        let id = self.next_id;
        self.next_id += 1;
        if let Some(why) = self.cannot_reach(&to) {
            self.finish(id, to, request, Outcome::Unavailable(Unavailable::Adapter(why)));
            return Ok(id);
        }
        if let Some(s) = session.filter(|s| *s != 0x01)
            && let Err(why) = self.enter_session(&to, s)?
        {
            self.finish(id, to, request, Outcome::Unavailable(why));
            return Ok(id);
        }
        self.start(id, to, request)?;
        Ok(id)
    }

    /// The next finished request, or `None` when `until` has passed.
    pub fn poll(&mut self, until: Duration) -> Result<Option<Completed>, TransportError> {
        loop {
            if let Some(c) = self.finished.pop_front() {
                return Ok(Some(c));
            }
            self.keep_sessions_alive()?;
            if self.now() >= until {
                return Ok(None);
            }
            self.pump(until)?;
        }
    }

    /// One request, start to finish.
    pub fn exchange(
        &mut self,
        to: Address,
        request: ReadRequest,
        session: Option<u8>,
    ) -> Result<Outcome, TransportError> {
        let id = self.submit(to, request, session)?;
        self.wait_for(id)
    }

    /// Returns every module to its default session. Also runs when the engine is dropped.
    pub fn close_sessions(&mut self) -> Result<(), TransportError> {
        let open: Vec<Address> = self.sessions.values().map(|s| s.to.clone()).collect();
        open.iter().try_for_each(|to| self.leave_session(to))
    }

    /// Returns one module to its default session, if it is in another one.
    pub fn leave_session(&mut self, to: &Address) -> Result<(), TransportError> {
        if self.sessions.remove(&to.module()).is_some() {
            let back = ReadRequest::new(&[0x10, 0x01], &SessionPolicy::default()).expect("always allowed");
            self.exchange(to.clone(), back, None)?;
        }
        Ok(())
    }

    fn wait_for(&mut self, id: u64) -> Result<Outcome, TransportError> {
        loop {
            if let Some(i) = self.finished.iter().position(|c| c.id == id) {
                return Ok(self.finished.remove(i).expect("found above").outcome);
            }
            self.pump(Duration::MAX)?;
        }
    }

    fn cannot_reach(&self, to: &Address) -> Option<&'static str> {
        let c = self.transport.capabilities();
        if to.bus == super::Bus::Can29 && !c.can29 {
            Some("29-bit CAN")
        } else if to.ext.is_some() && !c.ext_addr {
            Some("extended addresses")
        } else if to.force_flow_control && c.auto_flow_control && !c.manual_flow_control {
            Some("manual flow control")
        } else {
            None
        }
    }

    fn enter_session(&mut self, to: &Address, session: u8) -> Result<Result<(), Unavailable>, TransportError> {
        if self.sessions.get(&to.module()).is_some_and(|s| s.session == session) {
            return Ok(Ok(()));
        }
        let Ok(request) = ReadRequest::new(&[0x10, session], &self.config.sessions) else {
            return Ok(Err(Unavailable::SessionNotAllowed(session)));
        };
        // Recorded before the answer: even if the reply is lost, the module is asked to return to its default.
        let last_used = self.now();
        self.sessions.insert(to.module(), OpenSession { session, to: to.clone(), last_used });
        let outcome = self.exchange(to.clone(), request, None)?;
        let nrc = match &outcome {
            Outcome::Answered(a) if a.iter().any(|a| matches!(a.kind, AnswerKind::Data(_))) => return Ok(Ok(())),
            Outcome::Answered(a) => a.iter().find_map(|a| match a.kind {
                AnswerKind::Refused(n) => Some(n),
                AnswerKind::Data(_) => None,
            }),
            _ => None,
        };
        self.leave_session(to)?;
        Ok(Err(Unavailable::SessionRefused { session, nrc }))
    }

    fn keep_sessions_alive(&mut self) -> Result<(), TransportError> {
        let now = self.now();
        let due: Vec<Address> =
            self.sessions.values().filter(|s| now >= s.last_used + KEEP_ALIVE).map(|s| s.to.clone()).collect();
        for to in due {
            if !self.can_submit(&to) {
                continue; // sent on the next round, when the module is free
            }
            // 80 asks for no reply, so there is nothing to wait for unless the adapter is busy until its prompt.
            let hello = ReadRequest::new(&[0x3E, 0x80], &SessionPolicy::default()).expect("always allowed");
            let id = self.next_id;
            self.next_id += 1;
            if self.transport.capabilities().elm_at {
                let before = self.stats.timeouts;
                self.start(id, to.clone(), hello)?;
                self.wait_for(id)?;
                self.stats.timeouts = before; // silence is the expected result
            } else if let Some(f) = OutFrame::request(&to, &hello) {
                self.transport.send(&f, &to, Duration::ZERO)?;
            }
            if let Some(s) = self.sessions.get_mut(&to.module()) {
                s.last_used = now;
            }
        }
        Ok(())
    }

    fn start(&mut self, id: u64, to: Address, request: ReadRequest) -> Result<(), TransportError> {
        let Some(frame) = OutFrame::request(&to, &request) else {
            self.finish(id, to, request, Outcome::Unavailable(Unavailable::Adapter("requests of this length")));
            return Ok(());
        };
        let timeout = if request.payload() == [0x3E, 0x80] {
            NO_REPLY_WAIT
        } else {
            self.config.first_reply_timeout.unwrap_or(self.transport.capabilities().first_reply_timeout)
        };
        let sent = self.transport.send(&frame, &to, timeout);
        self.stats.sent += 1;
        match sent {
            Err(e) if e.is_fatal() => return Err(e),
            Err(e) => self.finish(id, to, request, Outcome::BusError(e.to_string())),
            Ok(()) => {
                // An ELM-type adapter keeps the time itself and says when it is done. Ours is only a safety net.
                let limit = if self.transport.capabilities().elm_at { timeout * 2 + ADAPTER_SLACK } else { timeout };
                let now = self.now();
                self.in_flight.push(Exchange::new(id, to, request, now, limit));
            }
        }
        Ok(())
    }

    /// Handles one event, then collects what has finished.
    fn pump(&mut self, until: Duration) -> Result<(), TransportError> {
        let keep_alive = self.sessions.values().map(|s| s.last_used + KEEP_ALIVE);
        let wake = self.in_flight.iter().map(|x| x.deadline).chain(keep_alive).fold(until, Duration::min);
        match self.transport.recv(wake.max(self.now())) {
            Ok(Event::Frame { at, bus, id, data }) => {
                let auto = self.transport.capabilities().auto_flow_control;
                let mut reply = None;
                for x in &mut self.in_flight {
                    if let Some(fc) = x.on_frame(at, bus, id, &data) {
                        reply.get_or_insert((fc, x.to.clone()));
                    }
                }
                if let (Some((fc, to)), false) = (reply, auto) {
                    self.transport.send(&fc, &to, Duration::ZERO)?;
                }
            }
            Ok(Event::Done) => self.adapter_done()?,
            Ok(Event::Nothing) => {}
            Err(e) if e.is_fatal() => return Err(e),
            Err(e) => {
                // What has already arrived in full is still good.
                let (good, failed) =
                    std::mem::take(&mut self.in_flight).into_iter().partition(|x| !x.answers.is_empty());
                self.in_flight = good;
                self.in_flight.iter_mut().for_each(|x| x.adapter_done = true);
                let failed: Vec<Exchange> = failed;
                for x in failed {
                    self.finish(x.id, x.to, x.request, Outcome::BusError(e.to_string()));
                }
            }
        }
        self.collect();
        Ok(())
    }

    /// ELM-type adapters stop listening at their own timeout. If a module asked for more time, ask it again:
    /// these are reads, so repeating one changes nothing.
    fn adapter_done(&mut self) -> Result<(), TransportError> {
        let now = self.now();
        for x in &mut self.in_flight {
            if x.pending && x.answers.is_empty() && now < x.sent_at + PENDING_LIMIT {
                if let Some(f) = OutFrame::request(&x.to, &x.request) {
                    self.transport.send(&f, &x.to, PENDING_LIMIT)?;
                }
            } else {
                x.adapter_done = true;
            }
        }
        Ok(())
    }

    fn collect(&mut self) {
        let now = self.now();
        let (done, open) = std::mem::take(&mut self.in_flight).into_iter().partition(|x| x.is_finished(now));
        self.in_flight = open;
        let done: Vec<Exchange> = done;
        for x in done {
            self.stats.lost_messages += u64::from(x.lost);
            let outcome = if !x.answers.is_empty() {
                if let Some(s) = self.sessions.get_mut(&x.to.module()) {
                    s.last_used = now;
                }
                Outcome::Answered(x.answers)
            } else if x.lost > 0 {
                Outcome::Incomplete
            } else {
                self.stats.timeouts += 1;
                Outcome::Timeout
            };
            self.finish(x.id, x.to, x.request, outcome);
        }
    }

    fn finish(&mut self, id: u64, to: Address, request: ReadRequest, outcome: Outcome) {
        let finished_at = self.now();
        self.finished.push_back(Completed { id, to, request, outcome, finished_at });
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // Best effort: if the connection is gone, the modules fall back on their own.
        let _ = self.close_sessions();
    }
}

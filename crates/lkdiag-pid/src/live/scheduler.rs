//! Which request is next. Works on distinct requests: one reply serves all its signals.
use super::Pace;
use crate::engine::{Address, Outcome, ReadRequest, health::RequestHealth};
use std::{collections::VecDeque, time::Duration};

/// Nothing is asked more often than this.
const SHORTEST: Duration = Duration::from_millis(100);
/// Share of the time that may be spent waiting for replies, so that new requests still find a place.
const FULL: f64 = 0.9;
const RATE_SAMPLES: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct RequestKey {
    pub to: Address,
    pub request: ReadRequest,
    pub session: Option<u8>,
}

pub(super) struct Slot {
    pub key: RequestKey,
    /// Where it is really sent. Differs from the key once the answering module is known.
    pub to: Address,
    pub channels: Vec<u32>,
    wanted: Duration,
    /// The interval in use, after pace and stretch.
    interval: Duration,
    pub focus: bool,
    pub health: RequestHealth,
    pub in_flight: Option<u64>,
    sent_at: Duration,
    /// Running average of how long one request keeps the adapter busy.
    cost: Option<Duration>,
    answered: VecDeque<Duration>,
}

#[derive(Default)]
pub(super) struct Scheduler {
    pub slots: Vec<Slot>,
    pub pace: Pace,
}

impl Scheduler {
    /// Replaces what is polled. Requests that stay keep their state.
    pub fn set(&mut self, wanted: Vec<(RequestKey, u32, Duration)>) {
        let mut old = std::mem::take(&mut self.slots);
        for (key, ch, interval) in wanted {
            if let Some(s) = self.slots.iter_mut().find(|s| s.key == key) {
                s.channels.push(ch);
                s.wanted = s.wanted.min(interval);
                continue;
            }
            let mut slot = match old.iter().position(|s| s.key == key) {
                Some(i) => old.swap_remove(i),
                None => Slot {
                    to: key.to.clone(),
                    key,
                    channels: Vec::new(),
                    wanted: interval,
                    interval,
                    focus: false,
                    health: RequestHealth::default(),
                    in_flight: None,
                    sent_at: Duration::ZERO,
                    cost: None,
                    answered: VecDeque::new(),
                },
            };
            slot.channels = vec![ch];
            slot.wanted = interval;
            self.slots.push(slot);
        }
    }

    fn base(&self, s: &Slot) -> Duration {
        s.wanted.mul_f64(self.pace.factor()).max(SHORTEST)
    }

    /// How much longer all intervals must be so that the adapter can keep up. At least 1.
    pub fn stretch(&self, max_in_flight: usize) -> f64 {
        let mut total = 0.0;
        let mut modules: Vec<(&Address, f64)> = Vec::new();
        for s in &self.slots {
            let (Some(cost), Some(_)) = (s.cost, s.health.next_at()) else { continue };
            let every = self.base(s).max(s.health.pause());
            let load = cost.as_secs_f64() / every.as_secs_f64();
            total += load;
            match modules.iter_mut().find(|(a, _)| a.module() == s.to.module()) {
                Some((_, l)) => *l += load,
                None => modules.push((&s.to, load)),
            }
        }
        let busiest = modules.iter().map(|m| m.1).fold(total / max_in_flight.max(1) as f64, f64::max);
        (busiest / FULL).max(1.0)
    }

    /// The request to send now: signals on screen first, then the one that has waited longest.
    pub fn due(&self, now: Duration, can_submit: impl Fn(&Address) -> bool) -> Option<usize> {
        let ready = self.slots.iter().enumerate().filter_map(|(i, s)| {
            let at = s.health.next_at().filter(|t| *t <= now && s.in_flight.is_none())?;
            can_submit(&s.to).then_some((!s.focus, at, i))
        });
        ready.min().map(|(.., i)| i)
    }

    /// When the next request that is not running is due.
    pub fn next_due(&self) -> Option<Duration> {
        self.slots.iter().filter(|s| s.in_flight.is_none()).filter_map(|s| s.health.next_at()).min()
    }

    pub fn sent(&mut self, i: usize, id: u64, now: Duration) {
        self.slots[i].in_flight = Some(id);
        self.slots[i].sent_at = now;
    }

    pub fn finished(&mut self, i: usize, outcome: &Outcome, at: Duration, stretch: f64) {
        let interval = self.base(&self.slots[i]).mul_f64(stretch);
        let s = &mut self.slots[i];
        s.in_flight = None;
        s.interval = interval;
        let took = at.saturating_sub(s.sent_at);
        s.cost = Some(s.cost.map_or(took, |c| (c * 7 + took) / 8));
        // Counted from when it was sent, so the wait for the reply does not lengthen the interval.
        s.health.record(outcome, s.sent_at, interval);
        if matches!(outcome, Outcome::Answered(_)) {
            s.answered.push_back(at);
            if s.answered.len() > RATE_SAMPLES {
                s.answered.pop_front();
            }
        }
    }

    /// Measured updates per second. 0 when updates have stopped.
    pub fn rate(s: &Slot, now: Duration) -> f64 {
        let (Some(first), Some(last)) = (s.answered.front(), s.answered.back()) else { return 0.0 };
        let gaps = s.answered.len() - 1;
        if gaps == 0 || last == first {
            return 0.0;
        }
        let gap = (*last - *first).as_secs_f64() / gaps as f64;
        let silent = now.saturating_sub(*last);
        // The first answers after a change can come close together, so the wanted interval counts too.
        if silent > (s.interval * 2).max(Duration::from_secs_f64(3.0 * gap)) { 0.0 } else { 1.0 / gap }
    }
}

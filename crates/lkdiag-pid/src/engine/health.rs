//! Decides when a request may be asked again, so dead values do not slow the others.
use super::{
    AnswerKind, Outcome, Unavailable,
    nrc::{self, Meaning},
};
use std::time::Duration;

const RETRY: Duration = Duration::from_secs(10);
const TIMEOUTS_IN_A_ROW: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Health {
    #[default]
    Ok,
    /// Three timeouts in a row. Asked again every 10 s.
    NoReply,
    /// Refused for a reason that may pass. Asked again every 10 s.
    Refused(u8),
    /// The car does not have this value. Not asked again on this connection.
    NotSupported(u8),
    /// Security access needed. Not asked again on this connection.
    Locked,
    /// This adapter or the chosen settings cannot reach it. Not asked again until something changes.
    Unavailable,
}

#[derive(Debug, Clone, Default)]
pub struct RequestHealth {
    health: Health,
    timeouts: u8,
    not_before: Duration,
}

impl RequestHealth {
    pub fn health(&self) -> Health {
        self.health
    }

    /// The earliest time to ask again. `None`: do not ask again.
    pub fn next_at(&self) -> Option<Duration> {
        match self.health {
            Health::NotSupported(_) | Health::Locked | Health::Unavailable => None,
            _ => Some(self.not_before),
        }
    }

    /// The pause that the current state adds between two requests.
    pub fn pause(&self) -> Duration {
        match self.health {
            Health::NoReply | Health::Refused(_) => RETRY,
            _ => Duration::ZERO,
        }
    }

    /// Lets a healthy request go ahead now.
    pub fn wake(&mut self, now: Duration) {
        if self.health == Health::Ok {
            self.not_before = self.not_before.min(now);
        }
    }

    /// `interval` is the normal time between two requests.
    pub fn record(&mut self, outcome: &Outcome, now: Duration, interval: Duration) {
        if !matches!(outcome, Outcome::Timeout | Outcome::BusError(_)) {
            self.timeouts = 0;
        }
        let mut wait = interval;
        self.health = match outcome {
            Outcome::Answered(a) => match a.iter().find_map(|a| match a.kind {
                AnswerKind::Refused(n) => Some(n),
                AnswerKind::Data(_) => None,
            }) {
                // One module that has the value is enough.
                Some(n) if !a.iter().any(|a| matches!(a.kind, AnswerKind::Data(_))) => match nrc::meaning(n) {
                    Meaning::NotSupported => Health::NotSupported(n),
                    Meaning::Locked => Health::Locked,
                    Meaning::Pending | Meaning::Conditions => {
                        wait = RETRY;
                        Health::Refused(n)
                    }
                },
                _ => Health::Ok,
            },
            Outcome::Incomplete => Health::Ok,
            Outcome::Timeout | Outcome::BusError(_) => {
                self.timeouts = self.timeouts.saturating_add(1);
                if self.timeouts >= TIMEOUTS_IN_A_ROW {
                    wait = RETRY;
                    Health::NoReply
                } else {
                    self.health
                }
            }
            Outcome::Unavailable(Unavailable::SessionRefused { nrc, .. }) => {
                wait = RETRY;
                Health::Refused(nrc.unwrap_or(0x7F))
            }
            Outcome::Unavailable(_) => Health::Unavailable,
        };
        self.not_before = now + wait.max(interval);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Answer;

    const S: Duration = Duration::from_secs(1);

    fn answered(kinds: &[AnswerKind]) -> Outcome {
        Outcome::Answered(kinds.iter().map(|k| Answer { from: 0x7E8, at: Duration::ZERO, kind: k.clone() }).collect())
    }

    #[test]
    fn three_timeouts_back_off_and_one_answer_recovers() {
        let mut h = RequestHealth::default();
        for t in 1..=2 {
            h.record(&Outcome::Timeout, S * t, S);
            assert_eq!((h.health(), h.next_at()), (Health::Ok, Some(S * (t + 1))));
        }
        h.record(&Outcome::Timeout, S * 3, S);
        assert_eq!((h.health(), h.next_at()), (Health::NoReply, Some(S * 13)));
        h.record(&Outcome::Timeout, S * 13, S);
        assert_eq!(h.next_at(), Some(S * 23));
        h.record(&answered(&[AnswerKind::Data(vec![1])]), S * 23, S);
        assert_eq!((h.health(), h.next_at()), (Health::Ok, Some(S * 24)));
    }

    #[test]
    fn refusals() {
        let after = |kinds: &[AnswerKind]| {
            let mut h = RequestHealth::default();
            h.record(&answered(kinds), S, S);
            (h.health(), h.next_at())
        };
        for n in [0x11, 0x12, 0x31] {
            assert_eq!(after(&[AnswerKind::Refused(n)]), (Health::NotSupported(n), None));
        }
        assert_eq!(after(&[AnswerKind::Refused(0x33)]), (Health::Locked, None));
        for n in [0x22, 0x7F] {
            assert_eq!(after(&[AnswerKind::Refused(n)]), (Health::Refused(n), Some(S * 11)));
        }
        let mixed = [AnswerKind::Refused(0x31), AnswerKind::Data(vec![1])];
        assert_eq!(after(&mixed), (Health::Ok, Some(S * 2)));
    }
}

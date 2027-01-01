//! Polls the signals a user has chosen and hands out samples.
mod scheduler;
mod session;
mod worker;

pub use session::{LiveSession, LiveSignal};
pub use worker::{Worker, WorkerGone};

use crate::decode::Quality;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Duration};
use ts_rs::TS;

/// How long samples stay in memory for the charts.
pub const HISTORY: Duration = Duration::from_secs(600);
/// At most 15 batches per second.
pub const BATCH_EVERY: Duration = Duration::from_millis(67);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum Pace {
    Fast,
    #[default]
    Normal,
    Slow,
}

impl Pace {
    fn factor(self) -> f64 {
        match self {
            Self::Fast => 0.5,
            Self::Normal => 1.0,
            Self::Slow => 4.0,
        }
    }
}

/// How a signal reaches LKdiag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalSource {
    /// The standard services 01, 02 and 09.
    Obd,
    /// Service 22.
    Uds,
    /// Service 21, or any service on a K-line.
    Kwp,
    /// Sent by the vehicle on its own, so LKdiag listens instead of asking.
    J1939,
}

impl SignalSource {
    /// `None` for a service that LKdiag does not read.
    pub fn of(transport: &str, service: u8) -> Option<Self> {
        match (transport, service) {
            ("j1939", _) => Some(Self::J1939),
            ("kwp2000", _) | (_, 0x21) => Some(Self::Kwp),
            (_, 0x01 | 0x02 | 0x09) => Some(Self::Obd),
            (_, 0x22) => Some(Self::Uds),
            _ => None,
        }
    }

    /// Only asked signals take part in the polling schedule.
    pub fn is_asked(self) -> bool {
        self != Self::J1939
    }
}

/// One reply, or one request without a usable reply. Never a repeated old value.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, optional_fields)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    pub ch: u32,
    /// Milliseconds since the connection was opened, by a clock that never jumps.
    #[ts(type = "number")]
    pub t_ms: u64,
    #[ts(optional = false)]
    pub v: Option<f64>,
    #[ts(type = "number | null", optional = false)]
    pub raw: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub in_range: bool,
    pub q: Quality,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum ChannelState {
    /// Nothing asked yet.
    Waiting,
    Live,
    NoReply,
    /// Refused for now. Asked again every 10 s.
    Refused,
    NotSupported,
    Locked,
    /// Needs a diagnostic session that the user has not allowed.
    NeedsSession,
    /// The adapter or LKdiag cannot read it.
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ChannelStatus {
    pub ch: u32,
    pub state: ChannelState,
    /// One sentence for the user, when there is something to say.
    pub detail: Option<String>,
    /// The module that answers, as a CAN ID.
    pub reply_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct LiveStats {
    pub requests_per_second: f64,
    #[ts(type = "number")]
    pub timeouts: u64,
    #[ts(type = "number")]
    pub lost_replies: u64,
    /// Measured updates per second of every channel.
    pub channel_hz: BTreeMap<u32, f64>,
    /// 1 when the adapter keeps up. 3 means every value is read three times less often than wanted.
    pub stretch: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct LiveBatch {
    #[ts(type = "number")]
    pub t_ms: u64,
    pub samples: Vec<Sample>,
    /// Only channels whose state has changed.
    pub states: Vec<ChannelStatus>,
    pub stats: LiveStats,
    /// Set in the last batch, when the connection is gone.
    pub ended: Option<String>,
}

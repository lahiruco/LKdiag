//! Turns reply bytes into values. Pure functions, no I/O.
mod bits;
mod year_filter;

pub use bits::{DecodeError, DecodeSpec, Decoded, clamp, decode};
pub use year_filter::YearFilter;

use serde::Serialize;
use std::collections::BTreeMap;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Ok,
    NoData,
    Timeout,
    Refused,
    ShortReply,
}

/// What the raw number means in words.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Labels {
    /// A plain number.
    #[default]
    None,
    /// A unit such as yes/no: words for raw 0 and raw 1 only.
    Pair(String, String),
    /// An enum from the catalogue.
    Map(BTreeMap<i64, String>),
}

impl Labels {
    pub fn text(&self, raw: i64) -> Option<String> {
        match (self, raw) {
            (Labels::None, _) => None,
            (Labels::Pair(zero, _), 0) => Some(zero.clone()),
            (Labels::Pair(_, one), 1) => Some(one.clone()),
            (Labels::Map(m), r) if m.contains_key(&r) => m.get(&r).cloned(),
            (Labels::Pair(..) | Labels::Map(_), r) => Some(format!("Unknown (raw {r})")),
        }
    }
}

/// One decoded value, ready to show. `value` is never clamped.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    #[ts(type = "number | null")]
    pub raw: Option<i64>,
    pub value: Option<f64>,
    pub label: Option<String>,
    pub in_range: bool,
    pub quality: Quality,
}

pub fn read(spec: &DecodeSpec, labels: &Labels, data: &[u8]) -> Result<Reading, DecodeError> {
    Ok(match decode(spec, data) {
        Ok(Decoded::Value { raw, value, in_range }) => {
            Reading { raw: Some(raw), value: Some(value), label: labels.text(raw), in_range, quality: Quality::Ok }
        }
        Ok(Decoded::NoData { raw }) => {
            Reading { raw: Some(raw), value: None, label: None, in_range: true, quality: Quality::NoData }
        }
        Err(DecodeError::ShortReply { .. }) => {
            Reading { raw: None, value: None, label: None, in_range: true, quality: Quality::ShortReply }
        }
        Err(e @ DecodeError::BadSpec) => return Err(e),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        let onoff = Labels::Pair("off".into(), "on".into());
        assert_eq!(onoff.text(1).as_deref(), Some("on"));
        assert_eq!(onoff.text(7).as_deref(), Some("Unknown (raw 7)"));
        let gear = Labels::Map([(3, "D".to_string())].into());
        assert_eq!(gear.text(3).as_deref(), Some("D"));
        assert_eq!(gear.text(0).as_deref(), Some("Unknown (raw 0)"));
        assert_eq!(Labels::None.text(1), None);
    }

    #[test]
    fn short_reply_is_not_zero() {
        let s = DecodeSpec { bit_length: 16, ..DecodeSpec::default() };
        let r = read(&s, &Labels::None, &[1]).unwrap();
        assert_eq!((r.value, r.quality), (None, Quality::ShortReply));
    }
}

//! Reference decoder for the LKdiag PID catalogue.
//! Pure functions, no I/O, no dependencies. Port it into the LKdiag backend or use it as a crate.
use std::collections::BTreeMap;

/// How to turn bits of a reply into a value. Mirrors the `signal` table.
#[derive(Debug, Clone, PartialEq)]
pub struct DecodeSpec {
    pub bit_offset: usize,
    pub bit_length: usize,
    pub signed: bool,
    pub little_endian: bool,
    pub mul: f64,
    pub div: f64,
    pub add: f64,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub null_min: Option<f64>,
    pub null_max: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decoded {
    /// `in_range` is false when the value lies outside the declared range. Show the value, and mark it.
    Value { raw: i64, value: f64, in_range: bool },
    /// The car answered, but with its "not available" pattern.
    NoData { raw: i64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// The reply has fewer data bytes than the definition needs.
    ShortReply { need_bytes: usize, have_bytes: usize },
    BadSpec,
}

/// Decode one signal. `data` holds the bytes AFTER the service and identifier echo.
/// Bit 0 is the most significant bit of data[0].
pub fn decode(spec: &DecodeSpec, data: &[u8]) -> Result<Decoded, DecodeError> {
    let (start, len) = (spec.bit_offset, spec.bit_length);
    if len == 0 || len > 63 || spec.div == 0.0 {
        return Err(DecodeError::BadSpec);
    }
    let end = start + len;
    if end > data.len() * 8 {
        return Err(DecodeError::ShortReply { need_bytes: end.div_ceil(8), have_bytes: data.len() });
    }
    // Little-endian values: reverse only the bytes that hold the value, then read as usual.
    let mut buf = data.to_vec();
    if spec.little_endian && len > 8 {
        let first = start / 8;
        let last = (first + len.div_ceil(8)).min(buf.len());
        buf[first..last].reverse();
    }
    let mut bits: u64 = 0;
    for i in start..end {
        bits = (bits << 1) | u64::from((buf[i / 8] >> (7 - i % 8)) & 1);
    }
    let raw = if spec.signed && (bits >> (len - 1)) & 1 == 1 {
        bits as i64 - (1i64 << len)
    } else {
        bits as i64
    };
    let value = raw as f64 * spec.mul / spec.div + spec.add;
    let tiny = f64::EPSILON;
    // The source compares "no data" limits after clamping to the declared range.
    let clamped = clamp(value, spec.min, spec.max);
    if spec.null_min.is_some_and(|n| clamped <= n + tiny) || spec.null_max.is_some_and(|n| clamped >= n - tiny) {
        return Ok(Decoded::NoData { raw });
    }
    Ok(Decoded::Value { raw, value, in_range: (clamped - value).abs() <= 1e-9 * value.abs().max(1.0) })
}

pub fn clamp(v: f64, min: Option<f64>, max: Option<f64>) -> f64 {
    match (min, max) {
        (Some(lo), Some(hi)) if hi > lo => v.max(lo).min(hi),
        _ => v,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// Data bytes after the echo, and the CAN ID that answered.
    Positive { from: u32, data: Vec<u8> },
    /// Negative response 7F <service> <nrc>. 0x78 means "wait, still working".
    Negative { from: u32, nrc: u8 },
}

/// Reassemble ISO-TP frames and pick the replies to one request.
/// `frames` are (CAN ID, up to 8 data bytes) in arrival order. `ext` is true when the first data byte is an address.
pub fn replies(frames: &[(u32, Vec<u8>)], ext: bool, service: u8, identifier: &[u8]) -> Vec<Reply> {
    struct Partial { need: usize, got: Vec<u8>, next_seq: u8 }
    let mut open: BTreeMap<u32, Partial> = BTreeMap::new();
    let mut messages: Vec<(u32, Vec<u8>)> = Vec::new();
    for (id, bytes) in frames {
        let b = if ext { bytes.get(1..).unwrap_or(&[]) } else { &bytes[..] };
        let Some(&pci) = b.first() else { continue };
        match pci >> 4 {
            0 => {
                let n = usize::from(pci & 0x0F);
                if n > 0 && b.len() > n { messages.push((*id, b[1..=n].to_vec())); }
            }
            1 if b.len() >= 2 => {
                let need = (usize::from(pci & 0x0F) << 8) | usize::from(b[1]);
                open.insert(*id, Partial { need, got: b[2..].to_vec(), next_seq: 1 });
            }
            2 => {
                let mut done = false;
                if let Some(p) = open.get_mut(id) {
                    if pci & 0x0F == p.next_seq {
                        p.got.extend_from_slice(&b[1..]);
                        p.next_seq = (p.next_seq + 1) & 0x0F;
                        done = p.got.len() >= p.need;
                    } else {
                        open.remove(id); // lost frame: drop the message, never guess
                    }
                }
                if done {
                    let mut p = open.remove(id).expect("checked above");
                    p.got.truncate(p.need);
                    messages.push((*id, p.got));
                }
            }
            _ => {}
        }
    }
    let mut echo = vec![service.wrapping_add(0x40)];
    echo.extend_from_slice(identifier);
    messages.into_iter().filter_map(|(from, m)| {
        if m.len() >= 3 && m[0] == 0x7F && m[1] == service { return Some(Reply::Negative { from, nrc: m[2] }); }
        m.strip_prefix(&echo[..]).map(|d| Reply::Positive { from, data: d.to_vec() })
    }).collect()
}

/// Model-year filter with the same meaning as the source: from < to is a closed range,
/// from >= to means "up to `to`, or from `from` on", and `years` adds single years.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct YearFilter { pub from: Option<i32>, pub to: Option<i32>, pub years: Vec<i32> }

impl YearFilter {
    pub fn matches(&self, year: i32) -> bool {
        let span = match (self.from, self.to) {
            (Some(f), Some(t)) if f < t => (f..=t).contains(&year),
            (Some(f), Some(t)) if f == t => year == f,
            (Some(f), Some(t)) => year >= f || year <= t,
            (Some(f), None) => year >= f,
            (None, Some(t)) => year <= t,
            (None, None) => false,
        };
        span || self.years.contains(&year)
    }
}

/// Only requests that read data may leave the app through the PID engine.
pub fn is_read_only(payload: &[u8]) -> bool {
    matches!(payload, [0x01 | 0x02 | 0x09 | 0x21, _, ..] | [0x22, _, _, ..] | [0x3E, 0x00 | 0x80] | [0x10, 0x01 | 0x03])
}

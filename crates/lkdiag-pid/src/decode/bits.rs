//! Port of the pack's reference decoder (data/lkdiag-pid-pack/reference/src/lib.rs).

/// How to turn bits of a reply into a value. Mirrors the `signal` table.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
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

impl Default for DecodeSpec {
    fn default() -> Self {
        Self {
            bit_offset: 0,
            bit_length: 8,
            signed: false,
            little_endian: false,
            mul: 1.0,
            div: 1.0,
            add: 0.0,
            min: None,
            max: None,
            null_min: None,
            null_max: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decoded {
    /// `in_range` is false when the value lies outside the declared range. Show the value, and mark it.
    Value { raw: i64, value: f64, in_range: bool },
    /// The car answered, but with its "not available" pattern.
    NoData { raw: i64 },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    #[error("the reply has {have_bytes} data bytes, but this value needs {need_bytes}")]
    ShortReply { need_bytes: usize, have_bytes: usize },
    #[error("this definition cannot be decoded")]
    BadSpec,
}

/// Decode one signal. `data` holds the bytes AFTER the service and identifier echo.
/// Bit 0 is the most significant bit of `data[0]`.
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
    let bits = (start..end).fold(0u64, |acc, i| (acc << 1) | u64::from((buf[i / 8] >> (7 - i % 8)) & 1));
    let raw = if spec.signed && (bits >> (len - 1)) & 1 == 1 { bits as i64 - (1i64 << len) } else { bits as i64 };
    let value = raw as f64 * spec.mul / spec.div + spec.add;
    // The source compares "no data" limits after clamping to the declared range.
    let clamped = clamp(value, spec.min, spec.max);
    let tiny = f64::EPSILON;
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

//! Turns fault code replies into codes. Pure functions. LKdiag has no texts for codes, so it gives none.
use super::{CodeState, FaultCode};
use crate::engine::FAULT_STATUS;

/// The five characters that SAE J2012 makes of two bytes, for example P0301.
fn sae(high: u8, low: u8) -> String {
    let system = ['P', 'C', 'B', 'U'][usize::from(high >> 6)];
    format!("{system}{}{:X}{low:02X}", high >> 4 & 3, high & 0x0F)
}

/// Does this DTC format identifier (ISO 14229-1, service 19 01) stand for SAE J2012 codes?
fn is_sae(format: Option<u8>) -> bool {
    matches!(format, Some(0x00 | 0x04))
}

/// Service 19 02: the status bits the module uses, then three bytes of code and one of status each.
/// `None` when the length does not fit, because then every later code would be wrong.
pub(super) fn uds(data: &[u8]) -> Option<Vec<([u8; 3], u8)>> {
    let (&used, records) = data.split_first()?;
    let (list, rest) = records.as_chunks::<4>();
    let code = |r: &[u8; 4]| ([r[0], r[1], r[2]], r[3] & used);
    rest.is_empty().then(|| list.iter().map(code).filter(|c| c.0 != [0; 3]).collect())
}

/// `format` is what the module said about its codes, if it did.
pub(super) fn uds_code(([high, middle, low], status): ([u8; 3], u8), format: Option<u8>) -> FaultCode {
    let raw = format!("{high:02X}{middle:02X}{low:02X}");
    let text = format!("{}-{low:02X}", sae(high, middle));
    let states = [
        (0x01, CodeState::Active),
        (0x08, CodeState::Confirmed),
        (0x04, CodeState::Pending),
        (0x80, CodeState::WarningLight),
    ];
    FaultCode {
        code: text,
        certain: is_sae(format),
        raw,
        states: states.iter().filter(|s| status & s.0 != 0).map(|s| s.1).collect(),
        status: Some(format!("{status:02X}")),
    }
}

/// Service 18 (KWP2000): the number of codes, then two bytes of code and one of status each.
pub(super) fn kwp(data: &[u8]) -> Option<Vec<FaultCode>> {
    let (&count, records) = data.split_first()?;
    let (list, rest) = records.as_chunks::<3>();
    (rest.is_empty() && list.len() == usize::from(count)).then(|| {
        let some = list.iter().filter(|r| r[..2] != [0, 0]);
        some.map(|r| FaultCode {
            code: sae(r[0], r[1]),
            // KWP2000 does not say how the maker numbers its codes, and its status bits differ between makers.
            certain: false,
            raw: format!("{:02X}{:02X}", r[0], r[1]),
            states: vec![CodeState::Stored],
            status: Some(format!("{:02X}", r[2])),
        })
        .collect()
    })
}

/// Services 03, 07 and 0A on CAN: the number of codes, then two bytes each.
pub(super) fn obd(data: &[u8], state: CodeState) -> Option<Vec<FaultCode>> {
    let (&count, records) = data.split_first()?;
    let (list, _) = records.as_chunks::<2>();
    let list = list.get(..usize::from(count))?;
    let some = list.iter().filter(|r| **r != [0, 0]);
    Some(
        some.map(|r| FaultCode {
            code: sae(r[0], r[1]),
            certain: true,
            raw: format!("{:02X}{:02X}", r[0], r[1]),
            states: vec![state],
            status: None,
        })
        .collect(),
    )
}

/// Text that a module gives about itself. `None` unless all of it is readable.
pub(super) fn text(data: &[u8]) -> Option<String> {
    let padding = |b: &u8| matches!(b, 0x00 | 0x20 | 0xFF | 0xAA | 0x55);
    let end = data.iter().rposition(|b| !padding(b))? + 1;
    let start = data.iter().position(|b| !padding(b))?;
    let t = &data[start..end];
    (t.len() >= 2 && t.iter().all(|b| (0x20..0x7F).contains(b))).then(|| String::from_utf8_lossy(t).into_owned())
}

const _: () = assert!(FAULT_STATUS == 0x01 | 0x04 | 0x08, "the states above name every bit that is asked for");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_follow_sae_j2012() {
        for (bytes, text) in
            [([0x03, 0x01], "P0301"), ([0x41, 0x23], "C0123"), ([0x9A, 0xBC], "B1ABC"), ([0xC1, 0x00], "U0100")]
        {
            assert_eq!(sae(bytes[0], bytes[1]), text);
        }
    }

    #[test]
    fn service_19() {
        let list = uds(&[0x7F, 0x03, 0x01, 0x1C, 0xAF, 0xC1, 0x00, 0x87, 0x04, 0, 0, 0, 0]).unwrap();
        assert_eq!(list.len(), 2, "an empty record is padding");
        let c = uds_code(list[0], Some(0x04));
        assert_eq!((c.code.as_str(), c.raw.as_str(), c.certain), ("P0301-1C", "03011C", true));
        // AF also has the warning light bit, which this module says it does not use.
        assert_eq!(c.states, [CodeState::Active, CodeState::Confirmed, CodeState::Pending]);
        assert_eq!(uds_code(list[1], Some(0x01)).states, [CodeState::Pending]);
        assert!(!uds_code(list[1], Some(0x01)).certain && !uds_code(list[1], None).certain);
        assert_eq!(uds(&[0xFF]), Some(vec![]));
        assert_eq!(uds(&[0xFF, 1, 2, 3]), None);
        assert_eq!(uds(&[]), None);
    }

    #[test]
    fn older_services() {
        let c = kwp(&[2, 0x03, 0x01, 0x60, 0x15, 0x00, 0x20]).unwrap();
        assert_eq!((c[0].code.as_str(), c[1].code.as_str(), c[1].status.as_deref()), ("P0301", "P1500", Some("20")));
        assert_eq!(kwp(&[2, 0x03, 0x01, 0x60]), None);
        assert_eq!(obd(&[1, 0x01, 0x71, 0, 0], CodeState::Stored).unwrap()[0].code, "P0171");
        assert_eq!(obd(&[0], CodeState::Stored), Some(vec![]));
        assert_eq!(obd(&[3, 0x01, 0x71], CodeState::Stored), None);
    }

    #[test]
    fn only_readable_text_is_shown() {
        assert_eq!(text(b"ML3T-14B476-AB\0\0\0").as_deref(), Some("ML3T-14B476-AB"));
        assert_eq!(text(b"  ABS 9 ").as_deref(), Some("ABS 9"));
        assert_eq!(text(&[0x12, 0x41, 0x42]), None);
        assert_eq!(text(&[0xFF; 8]), None);
        assert_eq!(text(&[]), None);
    }
}

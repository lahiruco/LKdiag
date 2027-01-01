//! The read-only gate. A [`Transport`](super::Transport) accepts only an [`OutFrame`], and the only ways to make
//! one are a [`ReadRequest`], which has passed [`is_allowed`], and ISO-TP flow control.
use super::{Address, Bus};
use std::collections::BTreeSet;

/// Manufacturer sessions. Off until the user enables them for a vehicle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ManufacturerSession {
    C0,
    X92,
}

impl ManufacturerSession {
    pub fn byte(self) -> u8 {
        match self {
            Self::C0 => 0xC0,
            Self::X92 => 0x92,
        }
    }
}

/// Which diagnostic sessions the user has allowed on this connection. Nothing by default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionPolicy {
    pub extended: bool,
    pub manufacturer: BTreeSet<ManufacturerSession>,
}

impl SessionPolicy {
    pub fn allows(&self, session: u8) -> bool {
        match session {
            0x01 => true,
            0x03 => self.extended,
            s => self.manufacturer.iter().any(|m| m.byte() == s),
        }
    }
}

/// Which fault codes service 19 is asked for: failing now (01), pending (04) or confirmed (08). Codes that only say
/// "not tested yet" stay out.
pub const FAULT_STATUS: u8 = 0x0D;

/// May this payload (service byte first) leave the app? Lengths are exact, so nothing can ride along.
pub fn is_allowed(payload: &[u8], policy: &SessionPolicy) -> bool {
    match payload {
        [0x01, pids @ ..] => (1..=6).contains(&pids.len()),
        [0x02, _, _] | [0x09 | 0x21, _] => true,
        [0x22, dids @ ..] => matches!(dids.len(), 2 | 4 | 6),
        // Fault codes, for the system scan. These read the fault memory; clearing it is 04 and 14, which stay blocked.
        [0x03 | 0x07 | 0x0A] => true,
        [0x19, 0x01 | 0x02, FAULT_STATUS] => true,
        [0x18, 0x02, 0xFF, 0x00] => true,
        [0x3E, 0x00 | 0x80] => true,
        [0x10, session] => policy.allows(*session),
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("LKdiag only reads. This request was blocked: {0:02X?}")]
pub struct NotAllowed(pub Vec<u8>);

/// A request that has passed the gate. Immutable.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReadRequest {
    payload: Vec<u8>,
}

impl ReadRequest {
    pub fn new(payload: &[u8], policy: &SessionPolicy) -> Result<Self, NotAllowed> {
        if is_allowed(payload, policy) {
            Ok(Self { payload: payload.to_vec() })
        } else {
            Err(NotAllowed(payload.to_vec()))
        }
    }

    /// A data request: service 01, 21 or 22 with its identifier.
    pub fn read(service: u8, identifier: &[u8]) -> Result<Self, NotAllowed> {
        Self::new(&[&[service], identifier].concat(), &SessionPolicy::default())
    }

    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// What a positive reply starts with: service + 0x40, then the identifier.
    pub fn echo(&self) -> Vec<u8> {
        let mut e = self.payload.clone();
        match e[0] {
            0x19 => e.truncate(2), // the status mask is not repeated
            0x18 => e.truncate(1), // the number of codes follows at once
            _ => {}
        }
        e[0] = e[0].wrapping_add(0x40);
        e
    }
}

/// Requests are padded to eight bytes with this.
const PAD: u8 = 0x55;

/// One CAN frame that may be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutFrame {
    bus: Bus,
    id: u32,
    ext: Option<u8>,
    bytes: [u8; 8],
}

impl OutFrame {
    /// `None` when the request does not fit one frame. Nothing LKdiag reads needs more.
    pub(super) fn request(to: &Address, r: &ReadRequest) -> Option<Self> {
        let pci = u8::try_from(r.payload.len()).ok()?;
        Self::build(to, to.tx, &[&[pci], &r.payload[..]].concat())
    }

    pub(super) fn flow_control(to: &Address, responder: u32) -> Option<Self> {
        Self::build(to, to.flow_control_id(responder)?, &[0x30, 0x00, 0x00])
    }

    fn build(to: &Address, id: u32, content: &[u8]) -> Option<Self> {
        let mut bytes = [PAD; 8];
        let start = usize::from(to.ext.is_some());
        if let Some(e) = to.ext {
            bytes[0] = e;
        }
        bytes.get_mut(start..start + content.len())?.copy_from_slice(content);
        Some(Self { bus: to.bus, id, ext: to.ext, bytes })
    }

    pub fn bus(&self) -> Bus {
        self.bus
    }
    pub fn id(&self) -> u32 {
        self.id
    }
    /// All eight bytes, as they appear on the bus.
    pub fn bytes(&self) -> &[u8; 8] {
        &self.bytes
    }
    /// The bytes after the extended address, for adapters that add that byte themselves.
    pub fn bytes_after_ext(&self) -> &[u8] {
        &self.bytes[usize::from(self.ext.is_some())..]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn everything() -> SessionPolicy {
        SessionPolicy { extended: true, manufacturer: [ManufacturerSession::C0, ManufacturerSession::X92].into() }
    }

    /// Written separately from `is_allowed`, straight from the rules in the prompt.
    fn is_a_read(p: &[u8]) -> bool {
        let Some((&service, rest)) = p.split_first() else { return false };
        match service {
            0x01 | 0x02 | 0x09 | 0x21 | 0x22 => !rest.is_empty(),
            0x03 | 0x07 | 0x0A => rest.is_empty(),
            0x19 => rest == [0x01, 0x0D] || rest == [0x02, 0x0D],
            0x18 => rest == [0x02, 0xFF, 0x00],
            0x3E => rest == [0x00] || rest == [0x80],
            0x10 => [[0x01], [0x03], [0xC0], [0x92]].iter().any(|s| rest == s),
            _ => false,
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(200_000))]
        #[test]
        fn nothing_but_reads_passes(p in prop_oneof![
            prop::collection::vec(any::<u8>(), 0..10),
            (prop::sample::select(vec![0x01u8, 0x02, 0x03, 0x07, 0x09, 0x0A, 0x10, 0x18, 0x19, 0x21, 0x22, 0x3E]), prop::collection::vec(any::<u8>(), 0..9))
                .prop_map(|(s, mut v)| { v.insert(0, s); v }),
        ]) {
            if let Ok(r) = ReadRequest::new(&p, &everything()) {
                prop_assert!(is_a_read(r.payload()), "{p:02X?}");
                let f = OutFrame::request(&Address::new(Bus::Can11, 0x7E0, None), &r).unwrap();
                prop_assert_eq!(&f.bytes()[1..=p.len()], &p[..]);
            }
            if let Ok(r) = ReadRequest::new(&p, &SessionPolicy::default()) {
                prop_assert!(r.payload()[0] != 0x10 || r.payload() == [0x10, 0x01]);
            }
        }
    }

    #[test]
    fn every_forbidden_service_is_blocked() {
        let forbidden = [0x04u8, 0x11, 0x14, 0x27, 0x28, 0x2E, 0x2F, 0x31, 0x34, 0x35, 0x36, 0x37, 0x85];
        for s in forbidden {
            for len in 0..7 {
                let p = [&[s][..], &vec![0xFF; len]].concat();
                assert!(ReadRequest::new(&p, &everything()).is_err(), "{p:02X?}");
            }
        }
        for s in (0..=0xFFu8).filter(|s| ![0x01, 0x03, 0xC0, 0x92].contains(s)) {
            assert!(ReadRequest::new(&[0x10, s], &everything()).is_err(), "session {s:02X}");
        }
        for s in [0x03, 0xC0, 0x92] {
            assert!(ReadRequest::new(&[0x10, s], &SessionPolicy::default()).is_err(), "needs consent");
        }
    }

    #[test]
    fn fault_codes_are_read_in_exactly_these_ways() {
        let none = SessionPolicy::default();
        let echo = |p: &[u8]| ReadRequest::new(p, &none).unwrap().echo();
        assert_eq!(echo(&[0x03]), [0x43]);
        assert_eq!(echo(&[0x19, 0x02, 0x0D]), [0x59, 0x02]);
        assert_eq!(echo(&[0x18, 0x02, 0xFF, 0x00]), [0x58]);
        let blocked: [&[u8]; 6] =
            [&[0x19, 0x02], &[0x19, 0x02, 0xFF], &[0x19, 0x06, 1, 2, 3, 4], &[0x18, 0, 0xFF, 0], &[0x03, 1], &[0x04]];
        for p in blocked {
            assert!(ReadRequest::new(p, &everything()).is_err(), "{p:02X?}");
        }
    }

    #[test]
    fn frames() {
        let r = ReadRequest::read(0x22, &[0x2A, 0x0C]).unwrap();
        let mut bmw = Address::new(Bus::Can11, 0x6F1, Some(0x612));
        bmw.ext = Some(0x12);
        let f = OutFrame::request(&bmw, &r).unwrap();
        assert_eq!(f.bytes(), &[0x12, 0x03, 0x22, 0x2A, 0x0C, 0x55, 0x55, 0x55]);
        assert_eq!(f.bytes_after_ext(), &[0x03, 0x22, 0x2A, 0x0C, 0x55, 0x55, 0x55]);
        let fc = OutFrame::flow_control(&bmw, 0x612).unwrap();
        assert_eq!((fc.id(), fc.bytes()), (0x6F1, &[0x12, 0x30, 0, 0, 0x55, 0x55, 0x55, 0x55]));
        let long = ReadRequest::new(&[0x22, 1, 2, 3, 4, 5, 6], &SessionPolicy::default()).unwrap();
        assert!(OutFrame::request(&bmw, &long).is_none(), "eight bytes do not fit behind an extended address");
    }
}

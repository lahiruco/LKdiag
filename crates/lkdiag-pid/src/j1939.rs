//! J1939 message IDs, for heavy duty later. Nothing here sends or listens yet. See `docs/heavy-duty.md`.

/// The parts of a 29-bit J1939 ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct J1939Id {
    /// 0 is the most urgent, 7 the least.
    pub priority: u8,
    /// Parameter group number: what the message carries.
    pub pgn: u32,
    /// The receiver, for groups that are sent to one address. FF means all. `None`: the group is always sent to all.
    pub destination: Option<u8>,
    pub source: u8,
}

impl J1939Id {
    /// `None` if `id` has more than 29 bits, or if its two page bits are set, which ISO 15765-3 uses for other messages.
    pub fn parse(id: u32) -> Option<Self> {
        if id >> 29 != 0 || id >> 24 & 3 == 3 {
            return None;
        }
        let [_, format, specific, source] = id.to_be_bytes();
        let group = id >> 8 & 0x3_FFFF;
        // Below F0 the third byte is an address and does not belong to the group number.
        let (pgn, destination) = if format < 0xF0 { (group & 0x3_FF00, Some(specific)) } else { (group, None) };
        Some(Self { priority: (id >> 26) as u8, pgn, destination, source })
    }

    /// The opposite of `parse`. `None` if a part does not fit.
    pub fn id(&self) -> Option<u32> {
        let id = u32::from(self.priority) << 26
            | self.pgn << 8
            | u32::from(self.destination.unwrap_or(0)) << 8
            | u32::from(self.source);
        (self.priority < 8 && self.pgn < 1 << 18 && Self::parse(id) == Some(*self)).then_some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_group_for_everyone() {
        let id = J1939Id::parse(0x0CF0_0400).unwrap();
        assert_eq!(id, J1939Id { priority: 3, pgn: 61444, destination: None, source: 0 });
    }

    #[test]
    fn a_group_for_one_address() {
        let id = J1939Id::parse(0x18EA_FFF9).unwrap();
        assert_eq!(id, J1939Id { priority: 6, pgn: 59904, destination: Some(0xFF), source: 0xF9 });
    }

    #[test]
    fn the_data_page_belongs_to_the_group() {
        assert_eq!(J1939Id::parse(0x19F0_0400).unwrap().pgn, 0x1_F004);
        assert_eq!(J1939Id::parse(0x19EA_0B00).unwrap().pgn, 0x1_EA00);
    }

    #[test]
    fn what_is_not_j1939() {
        assert_eq!(J1939Id::parse(0x2000_0000), None);
        assert_eq!(J1939Id::parse(0x1BF0_0400), None);
        // A group number for one address never has a low byte.
        assert_eq!(J1939Id { priority: 6, pgn: 59905, destination: Some(1), source: 0 }.id(), None);
        assert_eq!(J1939Id { priority: 8, pgn: 61444, destination: None, source: 0 }.id(), None);
    }

    proptest! {
        #[test]
        fn every_id_survives_both_ways(id in 0u32..1 << 29) {
            if let Some(parts) = J1939Id::parse(id) {
                prop_assert_eq!(parts.id(), Some(id));
            } else {
                prop_assert_eq!(id >> 24 & 3, 3);
            }
        }
    }
}

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Bus {
    Can11,
    Can29,
}

/// How to reach one module, or all of them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Address {
    pub bus: Bus,
    pub tx: u32,
    /// `None`: the source gives no reply ID. Any module that echoes the request counts.
    pub rx: Option<u32>,
    /// First data byte of every frame to the module (for example BMW).
    pub ext: Option<u8>,
    /// First data byte of every frame from the module. F1 unless the source says otherwise.
    pub tester: Option<u8>,
    pub force_flow_control: bool,
}

impl Address {
    pub fn new(bus: Bus, tx: u32, rx: Option<u32>) -> Self {
        Self { bus, tx, rx, ext: None, tester: None, force_flow_control: false }
    }

    /// The broadcast address for standard OBD-II requests.
    pub fn functional(bus: Bus) -> Self {
        match bus {
            Bus::Can11 => Self::new(bus, 0x7DF, None),
            Bus::Can29 => Self::new(bus, 0x18DB_33F1, None),
        }
    }

    pub fn is_functional(&self) -> bool {
        match self.bus {
            Bus::Can11 => self.tx == 0x7DF,
            Bus::Can29 => (self.tx >> 16) & 0xFF == 0xDB,
        }
    }

    pub fn tester_byte(&self) -> u8 {
        self.tester.unwrap_or(0xF1)
    }

    /// May a frame with this ID be a reply to this address?
    pub fn accepts(&self, bus: Bus, id: u32) -> bool {
        if bus != self.bus {
            return false;
        }
        match (self.rx, self.is_functional(), bus) {
            (Some(rx), _, _) => id == rx,
            (None, true, Bus::Can11) => (0x7E8..=0x7EF).contains(&id),
            (None, true, Bus::Can29) => (id >> 8) & 0xFFFF == 0xDAF1,
            (None, false, _) => id != self.tx,
        }
    }

    /// Where flow control for `responder` goes. A broadcast request has no single receiver,
    /// so the ID is worked out from the module that answered. `None` when that is not possible.
    pub fn flow_control_id(&self, responder: u32) -> Option<u32> {
        if !self.is_functional() {
            return Some(self.tx);
        }
        match self.bus {
            Bus::Can11 => (0x7E8..=0x7EF).contains(&responder).then(|| responder - 8),
            Bus::Can29 => {
                let (priority, format, to, from) =
                    (responder & 0xFF00_0000, (responder >> 16) & 0xFF, (responder >> 8) & 0xFF, responder & 0xFF);
                (format == 0xDA).then_some(priority | 0x00DA_0000 | (from << 8) | to)
            }
        }
    }

    /// The module, whatever reply ID is expected.
    pub fn module(&self) -> ModuleKey {
        (self.bus, self.tx, self.ext)
    }
}

/// Bus, request ID and extended address.
pub type ModuleKey = (Bus, u32, Option<u8>);

impl Bus {
    /// An ID as the catalogue writes it.
    pub fn id_text(self, id: u32) -> String {
        match self {
            Self::Can11 => format!("{id:03X}"),
            Self::Can29 => format!("{id:08X}"),
        }
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.bus {
            Bus::Can11 => write!(f, "{:03X}", self.tx)?,
            Bus::Can29 => write!(f, "{:08X}", self.tx)?,
        }
        self.ext.map_or(Ok(()), |e| write!(f, "/{e:02X}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flow_control_goes_to_the_module_that_answered() {
        assert_eq!(Address::functional(Bus::Can11).flow_control_id(0x7E8), Some(0x7E0));
        assert_eq!(Address::functional(Bus::Can11).flow_control_id(0x7EF), Some(0x7E7));
        assert_eq!(Address::functional(Bus::Can11).flow_control_id(0x6A0), None);
        assert_eq!(Address::functional(Bus::Can29).flow_control_id(0x18DA_F110), Some(0x18DA_10F1));
        assert_eq!(Address::new(Bus::Can11, 0x7A2, Some(0x7AA)).flow_control_id(0x7AA), Some(0x7A2));
        assert_eq!(Address::new(Bus::Can29, 0x17FC_0076, None).flow_control_id(0x17FE_0076), Some(0x17FC_0076));
    }

    #[test]
    fn broadcast_replies_come_from_known_ranges() {
        let a = Address::functional(Bus::Can11);
        assert!(a.accepts(Bus::Can11, 0x7E8) && !a.accepts(Bus::Can11, 0x7F0) && !a.accepts(Bus::Can29, 0x7E8));
        let b = Address::functional(Bus::Can29);
        assert!(b.accepts(Bus::Can29, 0x18DA_F110) && !b.accepts(Bus::Can29, 0x18DA_10F1));
    }
}

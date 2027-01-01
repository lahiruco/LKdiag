//! Negative response codes (ISO 14229-1).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Meaning {
    /// 78: still working. Keep waiting.
    Pending,
    /// The module does not have this value. Stop asking on this connection.
    NotSupported,
    /// Security access needed. LKdiag never tries to unlock.
    Locked,
    /// Anything that may change, such as engine state or session.
    Conditions,
}

pub fn meaning(nrc: u8) -> Meaning {
    match nrc {
        0x78 => Meaning::Pending,
        0x11 | 0x12 | 0x31 => Meaning::NotSupported,
        0x33 => Meaning::Locked,
        _ => Meaning::Conditions,
    }
}

/// One plain sentence for the user.
pub fn text(nrc: u8) -> String {
    match nrc {
        0x11 | 0x12 | 0x31 => "This module does not support the value.".into(),
        0x21 => "The module is busy.".into(),
        0x22 => "The conditions are not right. Try with the engine running, or with the car stopped.".into(),
        0x33 => "Locked by the manufacturer.".into(),
        0x7E | 0x7F => "The module does not give this value in the current diagnostic session.".into(),
        n => format!("The module refused the request (code {n:02X})."),
    }
}

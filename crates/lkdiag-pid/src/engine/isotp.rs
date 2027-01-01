//! Reassembles ISO-TP (ISO 15765-2) frames, per CAN ID.
use std::collections::BTreeMap;

struct Partial {
    need: usize,
    got: Vec<u8>,
    next_seq: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Not ISO-TP, or not part of an open message.
    Ignored,
    /// A long message has started. The sender waits for flow control.
    First,
    /// More to come.
    More,
    Message(Vec<u8>),
    /// A frame is missing. The whole message was dropped: never pad or guess.
    Lost,
}

/// Messages from different IDs never mix, even when their frames alternate.
#[derive(Default)]
pub struct Assembler {
    open: BTreeMap<u32, Partial>,
}

impl Assembler {
    /// `bytes` start at the PCI byte. `wanted` sees the start of a message and decides whether to follow it.
    pub fn feed(&mut self, id: u32, bytes: &[u8], wanted: impl Fn(&[u8]) -> bool) -> Step {
        let Some(&pci) = bytes.first() else { return Step::Ignored };
        match pci >> 4 {
            0 => {
                let n = usize::from(pci & 0x0F);
                match bytes.get(1..=n) {
                    Some(m) if n > 0 && wanted(m) => Step::Message(m.to_vec()),
                    _ => Step::Ignored,
                }
            }
            1 if bytes.len() >= 2 => {
                let need = (usize::from(pci & 0x0F) << 8) | usize::from(bytes[1]);
                let got = &bytes[2..];
                if need <= got.len() || !wanted(got) {
                    return Step::Ignored;
                }
                self.open.insert(id, Partial { need, got: got.to_vec(), next_seq: 1 });
                Step::First
            }
            2 => {
                let Some(mut p) = self.open.remove(&id) else { return Step::Ignored };
                if pci & 0x0F != p.next_seq {
                    return Step::Lost;
                }
                p.got.extend_from_slice(&bytes[1..]);
                p.next_seq = (p.next_seq + 1) & 0x0F;
                if p.got.len() < p.need {
                    self.open.insert(id, p);
                    return Step::More;
                }
                p.got.truncate(p.need);
                Step::Message(p.got)
            }
            _ => Step::Ignored,
        }
    }

    pub fn is_open(&self) -> bool {
        !self.open.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// Data bytes after the service and identifier echo, and the CAN ID that answered.
    Positive {
        from: u32,
        data: Vec<u8>,
    },
    Negative {
        from: u32,
        nrc: u8,
    },
}

/// The replies to one request in a finished recording. `frames` are (CAN ID, data bytes) in arrival order.
/// `ext` is true when the first data byte is a module address.
pub fn replies(frames: &[(u32, Vec<u8>)], ext: bool, service: u8, identifier: &[u8]) -> Vec<Reply> {
    let mut assembler = Assembler::default();
    let echo = [&[service.wrapping_add(0x40)], identifier].concat();
    let mut out = Vec::new();
    for (from, bytes) in frames {
        let b = bytes.get(usize::from(ext)..).unwrap_or(&[]);
        if let Step::Message(m) = assembler.feed(*from, b, |_| true) {
            if m.len() >= 3 && m[0] == 0x7F && m[1] == service {
                out.push(Reply::Negative { from: *from, nrc: m[2] });
            } else if let Some(d) = m.strip_prefix(&echo[..]) {
                out.push(Reply::Positive { from: *from, data: d.to_vec() });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_frame_drops_the_message() {
        let mut a = Assembler::default();
        assert_eq!(a.feed(1, &[0x10, 0x10, 0x62, 0x10, 0x01, 1, 2, 3], |_| true), Step::First);
        assert_eq!(a.feed(1, &[0x22, 4, 5, 6, 7, 8, 9, 10], |_| true), Step::Lost);
        assert_eq!(a.feed(1, &[0x23, 4, 5, 6, 7, 8, 9, 10], |_| true), Step::Ignored);
        assert!(!a.is_open());
    }

    #[test]
    fn two_modules_answering_at_once_do_not_mix() {
        let f = vec![
            (0x7E8, vec![0x10, 0x08, 0x62, 0x10, 0x01, 1, 2, 3]),
            (0x7E9, vec![0x10, 0x08, 0x62, 0x10, 0x01, 11, 12, 13]),
            (0x7E9, vec![0x21, 14, 15, 0, 0, 0, 0, 0]),
            (0x7E8, vec![0x21, 4, 5, 0, 0, 0, 0, 0]),
        ];
        assert_eq!(
            replies(&f, false, 0x22, &[0x10, 0x01]),
            [
                Reply::Positive { from: 0x7E9, data: vec![11, 12, 13, 14, 15] },
                Reply::Positive { from: 0x7E8, data: vec![1, 2, 3, 4, 5] }
            ]
        );
    }

    #[test]
    fn sequence_numbers_wrap() {
        let mut a = Assembler::default();
        a.feed(1, &[0x10, 0x96, 0, 1, 2, 3, 4, 5], |_| true);
        let mut last = Step::Ignored;
        for i in 1..=21u8 {
            last = a.feed(1, &[&[0x20 | (i & 0x0F)][..], &[i; 7]].concat(), |_| true);
        }
        assert!(matches!(last, Step::Message(m) if m.len() == 150 && m[149] == 21));
    }
}

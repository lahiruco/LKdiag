//! Reassembles ISO-TP (ISO 15765-2) frames and picks the replies to one request.
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// Data bytes after the service and identifier echo, and the CAN ID that answered.
    Positive { from: u32, data: Vec<u8> },
    /// Negative response `7F <service> <nrc>`. 0x78 means "wait, still working".
    Negative { from: u32, nrc: u8 },
}

struct Partial {
    need: usize,
    got: Vec<u8>,
    next_seq: u8,
}

/// `frames` are (CAN ID, up to 8 data bytes) in arrival order.
/// `ext` is true when the first data byte is a module address.
/// Messages are reassembled per CAN ID. A lost frame drops its whole message.
pub fn replies(frames: &[(u32, Vec<u8>)], ext: bool, service: u8, identifier: &[u8]) -> Vec<Reply> {
    let mut open: BTreeMap<u32, Partial> = BTreeMap::new();
    let mut messages: Vec<(u32, Vec<u8>)> = Vec::new();
    for (id, bytes) in frames {
        let b = if ext { bytes.get(1..).unwrap_or(&[]) } else { &bytes[..] };
        let Some(&pci) = b.first() else { continue };
        match pci >> 4 {
            0 => {
                let n = usize::from(pci & 0x0F);
                if n > 0 && b.len() > n {
                    messages.push((*id, b[1..=n].to_vec()));
                }
            }
            1 if b.len() >= 2 => {
                let need = (usize::from(pci & 0x0F) << 8) | usize::from(b[1]);
                open.insert(*id, Partial { need, got: b[2..].to_vec(), next_seq: 1 });
            }
            2 => {
                let Some(mut p) = open.remove(id) else { continue };
                if pci & 0x0F != p.next_seq {
                    continue; // lost frame: the message stays removed, never guess
                }
                p.got.extend_from_slice(&b[1..]);
                p.next_seq = (p.next_seq + 1) & 0x0F;
                if p.got.len() >= p.need {
                    p.got.truncate(p.need);
                    messages.push((*id, p.got));
                } else {
                    open.insert(*id, p);
                }
            }
            _ => {}
        }
    }
    let mut echo = vec![service.wrapping_add(0x40)];
    echo.extend_from_slice(identifier);
    messages
        .into_iter()
        .filter_map(|(from, m)| {
            if m.len() >= 3 && m[0] == 0x7F && m[1] == service {
                return Some(Reply::Negative { from, nrc: m[2] });
            }
            m.strip_prefix(&echo[..]).map(|d| Reply::Positive { from, data: d.to_vec() })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negative_then_positive() {
        let f = vec![
            (0x7E8, vec![0x03, 0x7F, 0x22, 0x78, 0, 0, 0, 0]),
            (0x7E8, vec![0x04, 0x62, 0x2A, 0x0C, 0x64, 0, 0, 0]),
        ];
        assert_eq!(
            replies(&f, false, 0x22, &[0x2A, 0x0C]),
            [Reply::Negative { from: 0x7E8, nrc: 0x78 }, Reply::Positive { from: 0x7E8, data: vec![0x64] }]
        );
    }

    #[test]
    fn a_lost_frame_drops_the_message() {
        let f = vec![(0x7E8, vec![0x10, 0x0A, 0x62, 0x10, 0x01, 1, 2, 3]), (0x7E8, vec![0x22, 4, 5, 6, 7, 8, 9, 10])];
        assert!(replies(&f, false, 0x22, &[0x10, 0x01]).is_empty());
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
}

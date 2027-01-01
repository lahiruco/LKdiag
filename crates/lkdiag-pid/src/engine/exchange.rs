//! One request and the replies to it. A state machine without I/O.
use super::{
    Address, Bus, OutFrame, ReadRequest,
    isotp::{Assembler, Step},
};
use std::time::Duration;

/// "Still working" (7F xx 78) may stretch a request to this, counted from when it was sent.
pub(super) const PENDING_LIMIT: Duration = Duration::from_secs(5);
/// The longest gap between two frames of one message (N_Cr in ISO 15765-2).
const FRAME_GAP: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The CAN ID that answered.
    pub from: u32,
    pub at: Duration,
    pub kind: AnswerKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnswerKind {
    /// Data bytes after the service and identifier echo.
    Data(Vec<u8>),
    Refused(u8),
}

pub(super) struct Exchange {
    pub id: u64,
    pub to: Address,
    pub request: ReadRequest,
    pub sent_at: Duration,
    pub deadline: Duration,
    pub answers: Vec<Answer>,
    pub lost: u32,
    /// The module asked for more time and has not answered yet.
    pub pending: bool,
    pub adapter_done: bool,
    assembler: Assembler,
    echo: Vec<u8>,
}

impl Exchange {
    pub fn new(id: u64, to: Address, request: ReadRequest, sent_at: Duration, timeout: Duration) -> Self {
        let echo = request.echo();
        Self {
            id,
            to,
            request,
            sent_at,
            deadline: sent_at + timeout,
            answers: Vec::new(),
            lost: 0,
            pending: false,
            adapter_done: false,
            assembler: Assembler::default(),
            echo,
        }
    }

    /// Returns the flow control frame to send, if this frame asks for one.
    pub fn on_frame(&mut self, at: Duration, bus: Bus, id: u32, data: &[u8]) -> Option<OutFrame> {
        if !self.to.accepts(bus, id) {
            return None;
        }
        let bytes = match self.to.ext {
            None => data,
            Some(_) => {
                let (&first, rest) = data.split_first()?;
                // With a known reply ID the ID is proof enough. Without one, the tester byte must match too.
                if self.to.rx.is_none() && first != self.to.tester_byte() {
                    return None;
                }
                rest
            }
        };
        let (echo, service) = (&self.echo, self.request.payload()[0]);
        let ours = |m: &[u8]| m.starts_with(echo) || (m.len() >= 3 && m[0] == 0x7F && m[1] == service);
        match self.assembler.feed(id, bytes, ours) {
            Step::Ignored => None,
            Step::First => {
                self.deadline = self.deadline.max(at + FRAME_GAP);
                OutFrame::flow_control(&self.to, id)
            }
            Step::More => {
                self.deadline = self.deadline.max(at + FRAME_GAP);
                None
            }
            Step::Lost => {
                self.lost += 1;
                None
            }
            Step::Message(m) => {
                let kind = match m.strip_prefix(&self.echo[..]) {
                    Some(d) => AnswerKind::Data(d.to_vec()),
                    None if m[2] == 0x78 => {
                        self.pending = true;
                        self.deadline = self.sent_at + PENDING_LIMIT;
                        return None;
                    }
                    None => AnswerKind::Refused(m[2]),
                };
                self.pending = false;
                self.answers.push(Answer { from: id, at, kind });
                None
            }
        }
    }

    pub fn is_finished(&self, now: Duration) -> bool {
        // Without a reply ID, several modules may answer, so wait for all of them.
        let one_is_enough = self.to.rx.is_some() && (!self.answers.is_empty() || self.lost > 0);
        one_is_enough || self.adapter_done || now >= self.deadline
    }
}

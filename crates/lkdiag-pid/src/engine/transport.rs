use super::{Address, Bus, OutFrame};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capabilities {
    /// Sends and receives single CAN frames.
    pub raw_can: bool,
    /// Driven by ELM327-style AT commands.
    pub elm_at: bool,
    pub can29: bool,
    /// Can use an extended address (first data byte).
    pub ext_addr: bool,
    /// Flow control can be sent to an ID that we choose.
    pub manual_flow_control: bool,
    /// The adapter answers first frames itself. The engine must not.
    pub auto_flow_control: bool,
    pub bitrates: Vec<u32>,
    /// How many requests may wait for a reply at once.
    pub max_in_flight: usize,
    pub first_reply_timeout: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Frame {
        at: Duration,
        bus: Bus,
        id: u32,
        data: Vec<u8>,
    },
    /// The adapter has finished with the last request. No more frames will come. ELM-type adapters only.
    Done,
    /// Nothing arrived before the deadline.
    Nothing,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransportError {
    #[error("The connection to the adapter was lost: {0}")]
    Lost(String),
    #[error("The adapter rejected \"{0}\".")]
    Rejected(String),
    #[error("The adapter reports a problem on the vehicle bus: {0}")]
    Bus(String),
}

impl TransportError {
    /// Can the same connection be used again?
    pub fn is_fatal(&self) -> bool {
        matches!(self, Self::Lost(_))
    }
}

/// An open connection to a vehicle. Opening is up to each adapter; dropping it closes the connection.
pub trait Transport: Send {
    fn name(&self) -> String;
    fn capabilities(&self) -> &Capabilities;
    /// Time since the connection was opened. Monotonic. All deadlines use this clock.
    fn now(&self) -> Duration;
    fn set_bitrate(&mut self, bits_per_second: u32) -> Result<(), TransportError>;
    /// `to` and `wait` let adapters set up headers, filters and timeouts.
    fn send(&mut self, frame: &OutFrame, to: &Address, wait: Duration) -> Result<(), TransportError>;
    fn recv(&mut self, until: Duration) -> Result<Event, TransportError>;
    /// Battery voltage at the diagnostic socket, if the adapter can measure it.
    fn voltage(&mut self) -> Result<Option<f64>, TransportError> {
        Ok(None)
    }
}

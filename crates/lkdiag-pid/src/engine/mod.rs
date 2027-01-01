//! Sends read requests through a [`Transport`] and matches the replies.
//! Knows nothing about vehicles or the UI.
pub mod address;
pub mod allowlist;
pub mod discovery;
mod exchange;
pub mod health;
pub mod isotp;
pub mod nrc;
mod run;
pub mod transport;

pub use address::{Address, Bus, ModuleKey};
pub use allowlist::{FAULT_STATUS, ManufacturerSession, NotAllowed, OutFrame, ReadRequest, SessionPolicy};
pub use exchange::{Answer, AnswerKind};
pub use run::{Completed, Engine, EngineConfig, Outcome, Stats, Unavailable};
pub use transport::{Capabilities, Event, Transport, TransportError};

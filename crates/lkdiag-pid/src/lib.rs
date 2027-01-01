//! LKdiag's PID engine. The parts stay independent:
//! - `catalogue`: read-only queries on the PID database. Knows nothing about adapters.
//! - `decode`: pure functions that turn reply bytes into values. No I/O.
//! - `engine`: sends read requests and matches replies. Knows nothing about vehicles or the UI.
//! - `sim`: a simulated car behind the same `Transport` trait as real adapters.
pub mod catalogue;
pub mod decode;
pub mod engine;
pub mod sim;

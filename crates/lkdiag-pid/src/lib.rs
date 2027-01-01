//! LKdiag's PID engine. The parts stay independent:
//! - `catalogue`: read-only queries on the PID database. Knows nothing about adapters.
//! - `decode`: pure functions that turn reply bytes into values. No I/O.
//! - `engine`: reply reassembly and matching. Knows nothing about vehicles or the UI.
pub mod catalogue;
pub mod decode;
pub mod engine;

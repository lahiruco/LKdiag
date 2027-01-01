//! Adapters that the request engine can use. Each one implements [`lkdiag_pid::engine::Transport`].
pub mod elm;
mod port;

pub use port::{Port, PortInfo, list_ports, open_serial};

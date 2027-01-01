//! Checks an ELM327 or STN adapter, without the app:
//!
//!     cargo run --release -p lkdiag-adapters --example check_adapter            lists the ports
//!     cargo run --release -p lkdiag-adapters --example check_adapter -- PORT    tries one
//!
//! It asks the car only which standard PIDs it supports, and for engine speed.
use lkdiag_adapters::{elm, list_ports};
use lkdiag_pid::engine::{Address, Engine, EngineConfig, ReadRequest, discovery::discover};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Some(port) = std::env::args().nth(1) else {
        for p in list_ports()? {
            println!("{}  {}", p.path, p.product.unwrap_or_default());
        }
        return Ok(());
    };
    let mut engine = Engine::new(Box::new(elm::open(&port, None)?), EngineConfig::default());
    println!("adapter: {}\n{:?}", engine.transport().name(), engine.transport().capabilities());
    println!("battery: {:?} V", engine.transport().voltage()?);
    let Some(pids) = discover(&mut engine)? else {
        println!("No module answered. Is the ignition on?");
        return Ok(());
    };
    println!("bus: {:?} at {:?} bit/s", pids.bus, pids.bitrate);
    for (module, list) in &pids.modules {
        println!("{module:X}: {} standard PIDs", list.len());
    }
    let rpm = ReadRequest::read(0x01, &[0x0C])?;
    println!("010C: {:02X?}", engine.exchange(Address::functional(pids.bus), rpm, None)?);
    println!("{:?}", engine.stats());
    Ok(())
}

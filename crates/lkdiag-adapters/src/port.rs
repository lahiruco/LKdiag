use std::{
    io::{self, Read, Write},
    time::Duration,
};

/// The bytes going to and from an adapter.
pub trait Port: Send {
    fn write(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// Reads what is there, waiting at most `wait`. Empty when nothing came.
    fn read(&mut self, wait: Duration) -> io::Result<Vec<u8>>;
}

struct Serial(Box<dyn serialport::SerialPort>);

impl Port for Serial {
    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.write_all(bytes)?;
        self.0.flush()
    }

    fn read(&mut self, wait: Duration) -> io::Result<Vec<u8>> {
        self.0.set_timeout(wait.max(Duration::from_millis(1)))?;
        let mut buffer = [0; 1024];
        match self.0.read(&mut buffer) {
            Ok(0) => Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => Ok(buffer[..n].to_vec()),
            Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortInfo {
    pub path: String,
    /// What the USB device calls itself. Bluetooth ports have only a path.
    pub product: Option<String>,
}

/// Serial ports an adapter may be on. On macOS each port has two names; only the one for outgoing connections is listed.
pub fn list_ports() -> Result<Vec<PortInfo>, serialport::Error> {
    let ports = serialport::available_ports()?;
    Ok(ports
        .into_iter()
        .filter(|p| !p.port_name.starts_with("/dev/tty.") && !p.port_name.contains("Bluetooth-Incoming-Port"))
        .map(|p| PortInfo {
            path: p.port_name,
            product: match p.port_type {
                serialport::SerialPortType::UsbPort(u) => u.product,
                _ => None,
            },
        })
        .collect())
}

pub fn open_serial(path: &str, baud: u32) -> Result<Box<dyn Port>, serialport::Error> {
    let port = serialport::new(path, baud).timeout(Duration::from_millis(100)).open()?;
    Ok(Box::new(Serial(port)))
}

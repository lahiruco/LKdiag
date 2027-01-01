//! ELM327 and STN (OBDLink) adapters, and the many copies of the ELM327.
//!
//! LKdiag builds every CAN frame itself (`ATCAF0`). Only flow control is left to the adapter, because the next frame
//! of a long reply may be due before a flow control frame could cross a Bluetooth link.
use crate::Port;
use lkdiag_pid::engine::{Address, Bus, Capabilities, Event, OutFrame, Transport, TransportError};
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

/// Speeds to try: the ELM327 default, then OBDLink, then other common ones. Bluetooth ports ignore the speed.
pub const BAUD_RATES: [u32; 5] = [38_400, 115_200, 9_600, 230_400, 500_000];

const RESET_WAIT: Duration = Duration::from_secs(3);
const COMMAND_WAIT: Duration = Duration::from_secs(1);
/// `AT ST` counts in 4 ms steps up to FF.
const LONGEST_WAIT: Duration = Duration::from_millis(1020);

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("No ELM327 or STN adapter answered on this port.")]
    NoAdapter,
    #[error("The adapter does not know the command {0}, which LKdiag needs.")]
    TooOld(String),
    #[error(transparent)]
    Port(#[from] serialport::Error),
    #[error(transparent)]
    Transport(#[from] TransportError),
}

/// Opens a serial port and finds its speed when `baud` is not given.
pub fn open(path: &str, baud: Option<u32>) -> Result<Elm, OpenError> {
    let rates = baud.map_or(BAUD_RATES.to_vec(), |b| vec![b]);
    for rate in rates {
        let mut port = crate::open_serial(path, rate)?;
        if answers(&mut *port)? {
            tracing::info!(path, rate, "adapter found");
            return Elm::start(port);
        }
    }
    Err(OpenError::NoAdapter)
}

/// At the wrong speed the prompt does not come back readable.
fn answers(port: &mut dyn Port) -> Result<bool, TransportError> {
    // The first return ends whatever an earlier program left unfinished.
    for text in ["\r", "ATI\r"] {
        port.write(text.as_bytes()).map_err(lost)?;
        let mut seen = Vec::new();
        let until = Instant::now() + Duration::from_millis(600);
        while !seen.contains(&b'>') && Instant::now() < until {
            seen.extend(port.read(Duration::from_millis(100)).map_err(lost)?);
        }
        if text != "\r" {
            return Ok(seen.contains(&b'>') && String::from_utf8_lossy(&seen).to_uppercase().contains("ELM"));
        }
    }
    Ok(false)
}

fn lost(e: std::io::Error) -> TransportError {
    TransportError::Lost(e.to_string())
}

pub struct Elm {
    port: Box<dyn Port>,
    opened: Instant,
    name: String,
    capabilities: Capabilities,
    bitrate: u32,
    buffer: Vec<u8>,
    /// Last value sent per setting, so that only changes are sent.
    settings: HashMap<&'static str, String>,
    /// A request is running: no prompt has come since.
    busy: bool,
    bus: Bus,
    problem: Option<String>,
    events: VecDeque<Event>,
}

impl Elm {
    /// Resets the adapter and finds out what it can do.
    pub fn start(port: Box<dyn Port>) -> Result<Self, OpenError> {
        let mut elm = Self {
            port,
            opened: Instant::now(),
            name: String::new(),
            capabilities: Capabilities {
                raw_can: false,
                elm_at: true,
                can29: true,
                ext_addr: true,
                manual_flow_control: true,
                auto_flow_control: true,
                bitrates: vec![500_000, 250_000],
                max_in_flight: 1,
                first_reply_timeout: Duration::from_millis(500),
            },
            bitrate: 500_000,
            buffer: Vec::new(),
            settings: HashMap::new(),
            busy: false,
            bus: Bus::Can11,
            problem: None,
            events: VecDeque::new(),
        };
        elm.command("ATZ", RESET_WAIT)?;
        elm.initialise()?;
        Ok(elm)
    }

    fn initialise(&mut self) -> Result<(), OpenError> {
        self.settings.clear();
        // Echo, line feeds and spaces off; IDs on; frames as they are; timeouts that adapt; nothing saved.
        for c in ["ATE0", "ATL0", "ATS0", "ATH1", "ATCAF0", "ATAT1", "ATM0", "ATSP6", "ATCFC1"] {
            if !self.accepts(c)? {
                // Saving the protocol is only a convenience, so an adapter without the switch is fine.
                if c == "ATM0" {
                    continue;
                }
                return Err(OpenError::TooOld(c.into()));
            }
        }
        // Copies often claim a version whose commands they lack, so each one is tried.
        for c in ["ATCF7E8", "ATCM7F8", "ATSH7E0", "ATST7D"] {
            if !self.accepts(c)? {
                return Err(OpenError::TooOld(c.into()));
            }
        }
        self.capabilities.can29 = self.accepts("ATCP18")?;
        self.capabilities.manual_flow_control =
            self.accepts("ATFCSH7E0")? && self.accepts("ATFCSD300000")? && self.accepts("ATFCSM1")?;
        // Extended addresses need our own flow control too.
        self.capabilities.ext_addr =
            self.capabilities.manual_flow_control && self.accepts("ATTAF1")? && self.accepts("ATCEA")?;
        let stn = self.command("STI", COMMAND_WAIT)?;
        let elm = self.command("ATI", COMMAND_WAIT)?;
        self.name = [stn, elm]
            .into_iter()
            .map(|lines| lines.join(" "))
            .find(|n| !n.is_empty() && !n.contains('?'))
            .unwrap_or_else(|| "ELM327-type adapter".into());
        Ok(())
    }

    fn accepts(&mut self, command: &str) -> Result<bool, TransportError> {
        Ok(self.command(command, COMMAND_WAIT)?.iter().any(|l| l == "OK"))
    }

    /// Sends a setting if it differs from the last one. `what` names the setting, without its value.
    fn set(&mut self, what: &'static str, value: &str) -> Result<(), TransportError> {
        if self.settings.get(what).is_some_and(|v| v == value) {
            return Ok(());
        }
        self.settings.remove(what);
        let command = format!("{what}{value}");
        if !self.accepts(&command)? {
            return Err(TransportError::Rejected(command));
        }
        self.settings.insert(what, value.into());
        Ok(())
    }

    /// Runs an adapter command and returns its answer lines.
    fn command(&mut self, text: &str, wait: Duration) -> Result<Vec<String>, TransportError> {
        self.wait_until_idle()?;
        self.write(text)?;
        let until = self.now() + wait;
        let mut lines = Vec::new();
        loop {
            match self.next_piece(until)? {
                Some(Piece::Line(l)) if l == text => {} // echo, until ATE0 is done
                Some(Piece::Line(l)) => lines.push(l),
                Some(Piece::Prompt) => return Ok(lines),
                None => return Err(TransportError::Lost(format!("no answer to {text}"))),
            }
        }
    }

    fn write(&mut self, text: &str) -> Result<(), TransportError> {
        tracing::trace!(text, "to adapter");
        self.port.write(format!("{text}\r").as_bytes()).map_err(lost)
    }

    /// The next whole line or prompt, or `None` after `until`.
    fn next_piece(&mut self, until: Duration) -> Result<Option<Piece>, TransportError> {
        loop {
            // Some adapters send zero bytes that mean nothing.
            self.buffer.retain(|b| *b != 0);
            while let Some(i) = self.buffer.iter().position(|b| matches!(b, b'\r' | b'\n' | b'>')) {
                let line: Vec<u8> = self.buffer.drain(..=i).collect();
                let text = String::from_utf8_lossy(&line[..i]).trim().to_uppercase();
                if line[i] == b'>' {
                    if !text.is_empty() {
                        self.buffer.insert(0, b'>');
                        return Ok(Some(Piece::Line(text)));
                    }
                    return Ok(Some(Piece::Prompt));
                }
                if !text.is_empty() {
                    return Ok(Some(Piece::Line(text)));
                }
            }
            let now = self.now();
            if now >= until {
                return Ok(None);
            }
            let bytes = self.port.read((until - now).min(Duration::from_millis(100))).map_err(lost)?;
            self.buffer.extend(bytes);
        }
    }

    /// The adapter listens a little longer than we need. A command sent meanwhile would only stop it and be lost.
    fn wait_until_idle(&mut self) -> Result<(), TransportError> {
        if !self.busy {
            return Ok(());
        }
        let until = self.now() + LONGEST_WAIT;
        loop {
            match self.next_piece(until)? {
                Some(Piece::Prompt) => break,
                Some(Piece::Line(_)) => {}
                None => {
                    // Bus traffic can keep it listening for ever. Any character stops it.
                    self.port.write(b"\r").map_err(lost)?;
                    let until = self.now() + COMMAND_WAIT;
                    while match self.next_piece(until)? {
                        Some(Piece::Prompt) => false,
                        Some(Piece::Line(_)) => true,
                        None => return Err(TransportError::Lost("the adapter stopped answering".into())),
                    } {}
                    break;
                }
            }
        }
        self.busy = false;
        self.problem = None;
        self.events.clear();
        Ok(())
    }

    fn set_up(&mut self, frame: &OutFrame, to: &Address, wait: Duration) -> Result<(), TransportError> {
        let protocol = match (frame.bus(), self.bitrate) {
            (Bus::Can11, 500_000) => "6",
            (Bus::Can29, 500_000) => "7",
            (Bus::Can11, _) => "8",
            (Bus::Can29, _) => "9",
        };
        if self.settings.get("ATSP").is_none_or(|p| p != protocol) {
            self.settings.clear(); // IDs and filters belong to a protocol
            self.set("ATSP", protocol)?;
        }
        let id = |id: u32| match frame.bus() {
            Bus::Can11 => format!("{id:03X}"),
            Bus::Can29 => format!("{id:08X}"),
        };
        match frame.bus() {
            Bus::Can11 => self.set("ATSH", &id(frame.id()))?,
            Bus::Can29 => {
                self.set("ATCP", &format!("{:02X}", frame.id() >> 24))?;
                self.set("ATSH", &format!("{:06X}", frame.id() & 0xFF_FFFF))?;
            }
        }
        // Which replies to let through.
        let (filter, mask) = match (to.rx, to.is_functional(), to.bus) {
            (Some(rx), _, Bus::Can11) => (rx, 0x7FF),
            (Some(rx), _, Bus::Can29) => (rx, 0x1FFF_FFFF),
            (None, true, Bus::Can11) => (0x7E8, 0x7F8),
            (None, true, Bus::Can29) => (0x18DA_F100, 0x1FFF_FF00),
            (None, false, _) => (0, 0),
        };
        self.set("ATCF", &id(filter))?;
        self.set("ATCM", &id(mask))?;
        if self.capabilities.ext_addr {
            if to.ext.is_some() {
                self.set("ATTA", &format!("{:02X}", to.tester_byte()))?;
            }
            self.set("ATCEA", &to.ext.map_or(String::new(), |e| format!("{e:02X}")))?;
        }
        if self.capabilities.manual_flow_control {
            if to.is_functional() {
                // Each module needs flow control at its own address. The adapter knows the standard pairs.
                self.set("ATFCSM", "0")?;
            } else {
                // The adapter does not add the extended address here, so it is part of the data.
                let ext = to.ext.map_or(String::new(), |e| format!("{e:02X}"));
                self.set("ATFCSH", &id(to.tx))?;
                self.set("ATFCSD", &format!("{ext}300000"))?;
                self.set("ATFCSM", "1")?;
            }
        }
        let steps = wait.min(LONGEST_WAIT).as_millis().div_ceil(4).max(1);
        self.set("ATST", &format!("{steps:02X}"))
    }

    fn on_line(&mut self, line: &str) {
        let id_len = if self.bus == Bus::Can11 { 3 } else { 8 };
        if let Some((id, data)) = parse_frame(line, id_len) {
            let at = self.now();
            return self.events.push_back(Event::Frame { at, bus: self.bus, id, data });
        }
        let quiet = ["NO DATA", "SEARCHING...", "OK"].contains(&line);
        if !quiet {
            tracing::debug!(line, "adapter message");
            // A frame with "<RX ERROR" or "<DATA ERROR" is left out. The reply then counts as incomplete.
            if !line.contains('<') {
                self.problem.get_or_insert_with(|| line.to_owned());
            }
        }
    }
}

enum Piece {
    Line(String),
    Prompt,
}

/// An ID and one to eight data bytes, nothing else.
fn parse_frame(line: &str, id_len: usize) -> Option<(u32, Vec<u8>)> {
    let text: String = line.chars().filter(|c| *c != ' ').collect();
    if !text.bytes().all(|b| b.is_ascii_hexdigit()) || text.len() <= id_len {
        return None;
    }
    let (id, data) = text.split_at(id_len);
    if data.len() % 2 != 0 || data.len() > 16 {
        return None;
    }
    let data = (0..data.len()).step_by(2).map(|i| u8::from_str_radix(&data[i..i + 2], 16)).collect::<Result<_, _>>();
    Some((u32::from_str_radix(id, 16).ok()?, data.ok()?))
}

impl Transport for Elm {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn now(&self) -> Duration {
        self.opened.elapsed()
    }

    fn set_bitrate(&mut self, bits_per_second: u32) -> Result<(), TransportError> {
        if !self.capabilities.bitrates.contains(&bits_per_second) {
            return Err(TransportError::Rejected(format!("{bits_per_second} bit/s")));
        }
        if self.bitrate != bits_per_second {
            self.bitrate = bits_per_second;
            self.settings.clear();
        }
        Ok(())
    }

    fn send(&mut self, frame: &OutFrame, to: &Address, wait: Duration) -> Result<(), TransportError> {
        self.wait_until_idle()?;
        self.set_up(frame, to, wait)?;
        self.bus = frame.bus();
        self.events.clear();
        self.problem = None;
        // With an extended address set, the adapter adds that byte itself.
        let hex: String = frame.bytes_after_ext().iter().map(|b| format!("{b:02X}")).collect();
        self.write(&hex)?;
        self.busy = true;
        Ok(())
    }

    fn recv(&mut self, until: Duration) -> Result<Event, TransportError> {
        loop {
            if let Some(e) = self.events.pop_front() {
                return Ok(e);
            }
            if !self.busy {
                std::thread::sleep(until.saturating_sub(self.now()).min(Duration::from_millis(50)));
                return Ok(Event::Nothing);
            }
            match self.next_piece(until)? {
                None => return Ok(Event::Nothing),
                Some(Piece::Line(l)) => {
                    self.on_line(&l);
                    if l.starts_with("ELM327") {
                        // It restarted, for example because its supply dropped while the engine was cranking.
                        self.busy = false;
                        self.wait_for_restart()?;
                        return Err(TransportError::Bus("the adapter restarted".into()));
                    }
                }
                Some(Piece::Prompt) => {
                    self.busy = false;
                    return match self.problem.take() {
                        Some(p) => Err(TransportError::Bus(p)),
                        None => Ok(Event::Done),
                    };
                }
            }
        }
    }

    fn voltage(&mut self) -> Result<Option<f64>, TransportError> {
        let lines = self.command("ATRV", COMMAND_WAIT)?;
        Ok(lines.iter().find_map(|l| l.strip_suffix('V')?.trim().parse().ok()))
    }
}

impl Elm {
    fn wait_for_restart(&mut self) -> Result<(), TransportError> {
        let until = self.now() + COMMAND_WAIT;
        while let Some(p) = self.next_piece(until)? {
            if matches!(p, Piece::Prompt) {
                break;
            }
        }
        self.initialise().map_err(|e| TransportError::Lost(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_frames_are_read() {
        assert_eq!(parse_frame("7E8037F2231", 3), Some((0x7E8, vec![3, 0x7F, 0x22, 0x31])));
        assert_eq!(parse_frame("7E8 03 7F 22 31", 3), Some((0x7E8, vec![3, 0x7F, 0x22, 0x31])));
        assert_eq!(parse_frame("18DAF11003410C1A", 8), Some((0x18DA_F110, vec![3, 0x41, 0x0C, 0x1A])));
        for bad in ["7E8037F223", "7E8", "NO DATA", "CAN ERROR", "7E803<RX ERROR", "7E8102233445566778899"] {
            assert_eq!(parse_frame(bad, 3), None, "{bad}");
        }
    }
}

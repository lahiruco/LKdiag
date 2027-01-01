//! Runs the engine through the ELM327 driver against a stand-in adapter that follows the ELM327 data sheet.
//! The stand-in and the driver share no code. It does not replace a test with a real adapter.
use lkdiag_adapters::{Port, elm::Elm};
use lkdiag_pid::{
    catalogue::{KnownModule, ListRole},
    engine::{
        Address, Answer, AnswerKind, Bus, Engine, EngineConfig, Outcome, ReadRequest, TransportError, Unavailable,
        discovery::discover,
    },
    scan::{self, FaultMemory, ScanEnd},
    sim::{Fault, Frame, VirtualCar},
};
use std::{
    collections::HashMap,
    io,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::Duration,
};

#[derive(Default)]
struct Chip {
    car: VirtualCar,
    /// An early copy that lacks these commands.
    lacks: &'static [&'static str],
    /// Text printed instead of the next reply.
    trouble: Vec<&'static str>,
    log: Vec<String>,
    time: Duration,
    echo: bool,
    protocol: u8,
    header: u32,
    priority: u32,
    filter: u32,
    mask: u32,
    ext: Option<u8>,
    tester: u8,
    fc: (u8, u32, Vec<u8>),
    timeout: Duration,
    unplugged: bool,
    /// The only protocol the car speaks. Others give CAN ERROR.
    speaks: Option<u8>,
}

#[derive(Clone)]
struct Wire {
    chip: Arc<Mutex<Chip>>,
    input: Vec<u8>,
    output: Vec<u8>,
}

fn bytes(hex: &str) -> Option<Vec<u8>> {
    hex.len().is_multiple_of(2).then_some(())?;
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok()).collect()
}

impl Chip {
    fn line(&mut self, text: &str) -> String {
        self.log.push(text.into());
        let echo = if self.echo { format!("{text}\r") } else { String::new() };
        let answer = if text.starts_with("AT") || text.starts_with("ST") {
            self.at(text).unwrap_or_else(|| "?\r".into())
        } else {
            self.request(text).unwrap_or_else(|| "?\r".into())
        };
        format!("{echo}{answer}\r>")
    }

    fn at(&mut self, text: &str) -> Option<String> {
        if self.lacks.iter().any(|l| text.starts_with(l)) {
            return None;
        }
        let num = |s: &str| u32::from_str_radix(s, 16).ok();
        let ok = Some("OK\r".to_owned());
        let rest = |p: &str| text.strip_prefix(p).map(str::to_owned);
        if text == "ATZ" {
            (self.echo, self.tester, self.priority) = (true, 0xF1, 0x18);
            return Some("\r\rELM327 v1.5\r".into());
        } else if text == "ATI" {
            return Some("ELM327 v1.5\r".into());
        } else if text == "ATRV" {
            return Some("12.6V\r".into());
        } else if let Some(r) = rest("ATE") {
            self.echo = r == "1";
        } else if let Some(r) = rest("ATSP") {
            self.protocol = num(&r)? as u8;
        } else if let Some(r) = rest("ATFCSH") {
            self.fc.1 = num(&r)?;
        } else if let Some(r) = rest("ATFCSD") {
            self.fc.2 = bytes(&r)?;
        } else if let Some(r) = rest("ATFCSM") {
            self.fc.0 = num(&r)? as u8;
            if self.fc.0 == 1 && (self.fc.1 == 0 || self.fc.2.is_empty()) {
                return None;
            }
        } else if let Some(r) = rest("ATSH") {
            self.header = num(&r)?;
        } else if let Some(r) = rest("ATCP") {
            self.priority = num(&r)?;
        } else if let Some(r) = rest("ATCEA") {
            self.ext = if r.is_empty() { None } else { Some(num(&r)? as u8) };
        } else if let Some(r) = rest("ATTA") {
            self.tester = num(&r)? as u8;
        } else if let Some(r) = rest("ATCF").filter(|r| r.len() >= 3) {
            self.filter = num(&r)?;
        } else if let Some(r) = rest("ATCM") {
            self.mask = num(&r)?;
        } else if let Some(r) = rest("ATST") {
            self.timeout = Duration::from_millis(4) * num(&r)?;
        } else if !["ATL0", "ATS0", "ATH1", "ATCAF0", "ATAT1", "ATM0", "ATCFC1"].contains(&text) {
            return None;
        }
        ok
    }

    fn request(&mut self, text: &str) -> Option<String> {
        let data = bytes(text)?;
        if let Some(t) = self.trouble.pop() {
            return Some(format!("{t}\r"));
        }
        if self.speaks.is_some_and(|p| p != self.protocol) {
            return Some("CAN ERROR\r".into());
        }
        let (bus, id) = match self.protocol {
            6 | 8 => (Bus::Can11, self.header),
            _ => (Bus::Can29, self.priority << 24 | self.header),
        };
        let data = [&self.ext.into_iter().collect::<Vec<u8>>()[..], &data].concat();
        assert_eq!(data.len(), 8);
        self.car.on_frame(self.time, bus, id, &data);
        let mut out = String::new();
        let mut until = self.time + self.timeout;
        while let Some(at) = self.car.next_frame_at().filter(|t| *t <= until) {
            self.time = at;
            let (_, _, (from, mut d)) = self.car.take_frame().unwrap();
            if from & self.mask != self.filter & self.mask || self.ext.is_some() && d[0] != self.tester {
                continue;
            }
            until = at + self.timeout;
            d.truncate(8);
            let hex: String = d.iter().map(|b| format!("{b:02X}")).collect();
            out += &if bus == Bus::Can11 { format!("{from:03X}{hex}\r") } else { format!("{from:08X}{hex}\r") };
            if d[usize::from(self.ext.is_some())] >> 4 == 1 {
                let (fc, body) = match self.fc.0 {
                    1 => (self.fc.1, self.fc.2.clone()),
                    // Only the standard address pairs are known to the chip.
                    _ if bus == Bus::Can11 && (0x7E8..0x7F0).contains(&from) => (from - 8, vec![0x30, 0, 0]),
                    _ if from >> 8 == 0x18DAF1 => (0x18DA_00F1 | (from & 0xFF) << 8, vec![0x30, 0, 0]),
                    _ => continue,
                };
                self.car.on_frame(at, bus, fc, &body);
            }
        }
        self.time = until;
        Some(if out.is_empty() { "NO DATA\r".into() } else { out })
    }
}

impl Port for Wire {
    fn write(&mut self, b: &[u8]) -> io::Result<()> {
        if self.chip.lock().unwrap().unplugged {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.input.extend(b);
        while let Some(i) = self.input.iter().position(|b| *b == b'\r') {
            let line = String::from_utf8(self.input.drain(..=i).collect()).unwrap();
            self.output.extend(self.chip.lock().unwrap().line(line.trim()).into_bytes());
        }
        Ok(())
    }

    /// In small pieces, as a slow serial line delivers them.
    fn read(&mut self, _: Duration) -> io::Result<Vec<u8>> {
        let n = self.output.len().min(7);
        if n == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(self.output.drain(..n).collect())
    }
}

fn connect(chip: Chip) -> (Engine, Arc<Mutex<Chip>>) {
    let chip = Arc::new(Mutex::new(chip));
    let wire = Wire { chip: chip.clone(), input: Vec::new(), output: Vec::new() };
    let elm = Elm::start(Box::new(wire)).unwrap();
    (Engine::new(Box::new(elm), EngineConfig::default()), chip)
}

fn hex(s: &str) -> Vec<u8> {
    bytes(s).unwrap()
}

fn did(s: &str) -> ReadRequest {
    ReadRequest::read(0x22, &hex(s)).unwrap()
}

fn with(a: &Address, frames: &[(u32, &str)]) -> Chip {
    let mut c = Chip::default();
    c.car.record(a, &hex("222E00"), frames.iter().map(|(i, h)| (*i, hex(h))).collect::<Vec<Frame>>());
    c
}

fn data(o: Outcome) -> Vec<(u32, Vec<u8>)> {
    let Outcome::Answered(a) = o else { panic!("{o:?}") };
    a.into_iter()
        .map(|Answer { from, kind, .. }| match kind {
            AnswerKind::Data(d) => (from, d),
            AnswerKind::Refused(n) => panic!("refused {n:02X}"),
        })
        .collect()
}

const EIGHT: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];

#[test]
fn long_replies_on_every_kind_of_address() {
    let p = |bus, tx, rx| Address::new(bus, tx, rx);
    let bmw = Address { ext: Some(0x12), ..p(Bus::Can11, 0x6F1, Some(0x612)) };
    let toyota = Address { ext: Some(0x2A), tester: Some(0x2A), ..p(Bus::Can11, 0x750, Some(0x758)) };
    let plain = ["100B622E00010203", "2104050607080000"];
    for (a, from, [one, two]) in [
        (p(Bus::Can11, 0x7B3, Some(0x7BB)), 0x7BB, plain),
        (p(Bus::Can11, 0x746, None), 0x74E, plain),
        (p(Bus::Can29, 0x18DA_10F1, Some(0x18DA_F110)), 0x18DA_F110, plain),
        (p(Bus::Can29, 0x17FC_0076, Some(0x17FE_0076)), 0x17FE_0076, plain),
        (bmw, 0x612, ["F1100B622E000102", "F121030405060708"]),
        (toyota, 0x758, ["2A100B622E000102", "2A21030405060708"]),
    ] {
        let (mut e, chip) = connect(with(&a, &[(from, one), (from, two)]));
        assert_eq!(data(e.exchange(a.clone(), did("2E00"), None).unwrap()), [(from, EIGHT.to_vec())], "{a}");
        // The second time no setting is sent again.
        chip.lock().unwrap().log.clear();
        e.exchange(a.clone(), did("2E00"), None).unwrap();
        assert_eq!(chip.lock().unwrap().log.len(), 1, "{a}");
        let chip = chip.lock().unwrap();
        let fc: Vec<_> = chip.car.received.iter().filter(|r| r.2.contains(&0x30)).collect();
        assert!(fc.len() == 2 && fc.iter().all(|f| f.1 == a.tx), "{a}");
    }
}

#[test]
fn modules_with_different_addresses_take_turns() {
    let a = Address::new(Bus::Can11, 0x7B3, Some(0x7BB));
    let b = Address { ext: Some(0x12), ..Address::new(Bus::Can11, 0x6F1, Some(0x612)) };
    let mut chip = with(&a, &[(0x7BB, "04622E0007")]);
    chip.car.record(&b, &hex("222E00"), vec![(0x612, hex("F104622E0009"))]);
    let (mut e, _) = connect(chip);
    for _ in 0..3 {
        assert_eq!(data(e.exchange(a.clone(), did("2E00"), None).unwrap()), [(0x7BB, vec![7])]);
        assert_eq!(data(e.exchange(b.clone(), did("2E00"), None).unwrap()), [(0x612, vec![9])]);
    }
}

#[test]
fn broadcast_with_two_long_replies() {
    for (bus, one, two) in [(Bus::Can11, 0x7E8, 0x7EA), (Bus::Can29, 0x18DA_F110, 0x18DA_F118)] {
        let a = Address::functional(bus);
        let (x, y) = ("100B622E00010203", "2104050607080000");
        let (mut e, _) = connect(with(&a, &[(one, x), (two, x), (one, y), (two, y)]));
        let mut got = data(e.exchange(a, did("2E00"), None).unwrap());
        got.sort();
        assert_eq!(got, [(one, EIGHT.to_vec()), (two, EIGHT.to_vec())]);
    }
}

#[test]
fn a_slow_module_is_asked_again() {
    let a = Address::new(Bus::Can11, 0x7E0, Some(0x7E8));
    let mut chip = with(&a, &[(0x7E8, "04622E0007")]);
    chip.car.fail(&a, &hex("222E00"), [Fault::Busy(1)]);
    let (mut e, _) = connect(chip);
    assert_eq!(data(e.exchange(a, did("2E00"), None).unwrap()), [(0x7E8, vec![7])]);
}

#[test]
fn silence_and_lost_frames() {
    let a = Address::new(Bus::Can11, 0x7B3, Some(0x7BB));
    let mut chip = with(&a, &[(0x7BB, "1014622E00010203"), (0x7BB, "2104050607080910"), (0x7BB, "2211121314151617")]);
    chip.car.fail(&a, &hex("222E00"), [Fault::LoseFrame(1), Fault::LoseFrame(2), Fault::Silence]);
    let (mut e, _) = connect(chip);
    let mut ask = || e.exchange(a.clone(), did("2E00"), None).unwrap();
    assert_eq!(ask(), Outcome::Incomplete);
    assert!(matches!(ask(), Outcome::Timeout | Outcome::Incomplete));
    assert_eq!(ask(), Outcome::Timeout);
    assert_eq!(data(ask())[0].1.len(), 17);
}

#[test]
fn bus_problems_are_named_and_do_not_end_the_connection() {
    let a = Address::new(Bus::Can11, 0x7E0, Some(0x7E8));
    let mut chip = with(&a, &[(0x7E8, "04622E0007")]);
    chip.trouble = vec!["7E804622E0007\rBUFFER FULL", "BUFFER FULL", "CAN ERROR"];
    let (mut e, chip) = connect(chip);
    for name in ["CAN ERROR", "BUFFER FULL"] {
        let o = e.exchange(a.clone(), did("2E00"), None).unwrap();
        assert!(matches!(&o, Outcome::BusError(t) if t.contains(name)), "{o:?}");
    }
    for _ in 0..2 {
        assert_eq!(data(e.exchange(a.clone(), did("2E00"), None).unwrap()), [(0x7E8, vec![7])]);
    }
    chip.lock().unwrap().unplugged = true;
    assert!(matches!(e.exchange(a, did("2E00"), None), Err(TransportError::Lost(_))));
}

#[test]
fn what_a_copy_lacks_is_found_out_and_said() {
    let chip = Chip { lacks: &["ATCEA", "ATCP"], ..Chip::default() };
    let (mut e, _) = connect(chip);
    let bmw = Address { ext: Some(0x12), ..Address::new(Bus::Can11, 0x6F1, Some(0x612)) };
    for a in [bmw, Address::functional(Bus::Can29)] {
        let o = e.exchange(a, did("2E00"), None).unwrap();
        assert!(matches!(o, Outcome::Unavailable(Unavailable::Adapter(_))), "{o:?}");
    }
    assert_eq!(e.transport().voltage().unwrap(), Some(12.6));
    assert_eq!(e.transport().name(), "ELM327 V1.5");
}

#[test]
fn discovery_and_bitrate() {
    let mut chip = Chip { speaks: Some(9), ..Chip::default() };
    let a = Address::new(Bus::Can29, 0x18DA_10F1, Some(0x18DA_F110));
    chip.car.record(&a, &[1, 0x0C], vec![(0x18DA_F110, hex("04410C1AF8"))]);
    chip.car.add_support_masks(Bus::Can29);
    let (mut e, chip) = connect(chip);
    let found = discover(&mut e).unwrap().unwrap();
    assert!(found.bus == Bus::Can29 && found.supports(0x0C));
    assert_eq!(chip.lock().unwrap().protocol, 9);
    assert!(e.transport().set_bitrate(125_000).is_err());
}

/// Nothing but settings on a fixed list and frames from the engine's gate may reach the adapter.
#[test]
fn only_known_commands_are_sent() {
    let a = Address::new(Bus::Can11, 0x7E0, Some(0x7E8));
    let (mut e, chip) = connect(with(&a, &[(0x7E8, "04622E0007")]));
    e.exchange(a, did("2E00"), None).unwrap();
    drop(e);
    for l in &chip.lock().unwrap().log {
        assert!(l.starts_with("AT") || l == "STI" || l == "03222E0055555555", "{l}");
        assert!(!l.starts_with("ATPP") && !l.starts_with("ATMA"), "{l}");
    }
}

/// A scan changes address with every question, and meets modules that are silent.
#[test]
fn a_system_scan_through_the_adapter() {
    let engine = Address::new(Bus::Can11, 0x7E0, Some(0x7E8));
    let quiet = Address::new(Bus::Can11, 0x726, Some(0x72E));
    let bmw = Address { ext: Some(0x12), ..Address::new(Bus::Can11, 0x6F1, Some(0x612)) };
    let mut chip = Chip::default();
    let mut add = |a: &Address, request: &str, frames: &[&str]| {
        let frames = frames.iter().map(|f| (a.rx.unwrap(), hex(f))).collect();
        chip.car.record(a, &hex(request), frames);
    };
    add(&engine, "010C", &["04410C1AF8AAAAAA"]);
    add(&engine, "19020D", &["100B5902FF030100", "2109017100040000"]);
    add(&engine, "19010D", &["065901FF000002AA"]);
    add(&quiet, "19020D", &["035902FFAAAAAAAA"]);
    add(&bmw, "19020D", &["F10F5902FF480A12"]); // not a valid frame, so the module counts as silent here
    chip.car.record(
        &Address::functional(Bus::Can11),
        &[0x03],
        vec![(0x7E8, hex("1008430303010420")), (0x7E9, hex("0443010700AAAAAA")), (0x7E8, hex("210171AAAAAAAAAA"))],
    );
    chip.car.add_support_masks(Bus::Can11);
    let (mut e, chip) = connect(chip);
    let pids = discover(&mut e).unwrap();
    let known = |a: &Address, replies: Vec<u32>| KnownModule {
        to: Address { rx: None, ..a.clone() },
        replies,
        name: None,
        list: ListRole::Model,
    };
    let list = vec![known(&engine, vec![0x7E8]), known(&quiet, vec![]), known(&bmw, vec![0x612])];
    let targets = scan::targets(list, pids.as_ref(), &HashMap::new());
    let mut go = || scan::run(&mut e, &targets, pids.as_ref(), &AtomicBool::new(false), |_| {});
    let (r, learned) = go();
    assert_eq!(r.end, ScanEnd::Complete);
    let found: Vec<_> = r.modules.iter().map(|m| (m.send_id.as_str(), m.memory, m.count)).collect();
    assert_eq!(
        found,
        [
            ("7E0", FaultMemory::Read, 3),
            ("726", FaultMemory::Read, 0),
            ("6F1", FaultMemory::NoReply, 0),
            ("7E1", FaultMemory::NoReply, 1)
        ],
        "{r:?}"
    );
    assert_eq!(learned, [((Bus::Can11, 0x726, None), 0x72E)]);

    chip.lock().unwrap().unplugged = true;
    let (r, _) = go();
    assert_eq!((r.end, r.modules.len()), (ScanEnd::ConnectionLost, 0));
}

#[test]
fn a_car_without_standard_replies_is_asked_at_the_usual_speed() {
    let (mut e, chip) = connect(Chip::default());
    assert_eq!(discover(&mut e).unwrap(), None);
    let a = Address::new(Bus::Can11, 0x6F1, Some(0x612));
    e.exchange(a, did("2E00"), None).unwrap();
    assert_eq!(chip.lock().unwrap().protocol, 6, "11 bit, 500 kbit/s");
}

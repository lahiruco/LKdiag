//! A simulated car. It replays recorded replies, for tests and for the "Demo vehicle". Never a real reading.
use crate::engine::{Address, Bus, Capabilities, Event, OutFrame, Transport, TransportError};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    time::{Duration, Instant},
};

/// Request ID, extended address, and payload without the PCI byte.
type Key = (Bus, u32, Option<u8>, Vec<u8>);
pub type Frame = (u32, Vec<u8>);
type Held = (Bus, u32, Option<u8>, Vec<Frame>);

/// What goes wrong the next time a request comes in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    Silence,
    Refuse(u8),
    /// "Still working" this many times, half a second apart, then the normal reply.
    Busy(u32),
    /// Leaves out the n-th frame of the reply.
    LoseFrame(usize),
}

const REPLY_DELAY: Duration = Duration::from_millis(15);
const FRAME_SPACING: Duration = Duration::from_millis(1);

/// The modules of a car on one bus. Independent of how an adapter reaches them.
#[derive(Default)]
pub struct VirtualCar {
    recordings: HashMap<Key, VecDeque<Vec<Frame>>>,
    /// How long one recorded reply is repeated before the next one is used. Zero: the next one every time.
    pub dwell: Duration,
    faults: HashMap<Key, VecDeque<Fault>>,
    /// Scheduled frames, by time and then by order.
    queue: BTreeMap<(Duration, u64), (Bus, Frame)>,
    /// Frames that wait for flow control, by the ID and extended address it must be sent to.
    held: Vec<Held>,
    order: u64,
    /// Modules that change session, and every session request they got.
    pub sessions: HashMap<(u32, Option<u8>), Vec<u8>>,
    /// Session that a request needs, or the module refuses with 7F.
    pub needs_session: HashMap<Key, u8>,
    /// Every frame that reached the bus.
    pub received: Vec<(Duration, u32, Vec<u8>)>,
    /// Reply IDs of modules that answer session requests, by request ID and extended address.
    session_reply: HashMap<(u32, Option<u8>), u32>,
}

#[derive(Debug, thiserror::Error)]
pub enum DemoError {
    #[error("The demo vehicle file could not be read: {0}")]
    File(#[from] std::io::Error),
    #[error("The demo vehicle file is damaged: {0}")]
    Format(String),
}

#[derive(serde::Deserialize)]
struct DemoFile {
    vehicle: String,
    year: i32,
    replies: Vec<DemoReply>,
}

#[derive(serde::Deserialize)]
struct DemoReply {
    transport: String,
    tx: String,
    rx: Option<String>,
    ext: Option<String>,
    request: String,
    frames: Vec<String>,
}

/// The recorded car behind "Demo vehicle".
pub struct Demo {
    /// Its name in the catalogue, so that the app shows the matching list.
    pub vehicle: String,
    pub year: i32,
    pub car: VirtualCar,
}

impl Demo {
    pub fn open(path: &std::path::Path) -> Result<Self, DemoError> {
        let bad = |t: &str| DemoError::Format(t.to_owned());
        let hex = |t: &str| -> Result<Vec<u8>, DemoError> {
            let digits = t.as_bytes().chunks(2).map(|c| std::str::from_utf8(c).ok());
            digits.map(|d| u8::from_str_radix(d?, 16).ok()).collect::<Option<_>>().ok_or_else(|| bad(t))
        };
        let id = |t: &str| u32::from_str_radix(t, 16).map_err(|_| bad(t));
        let file: DemoFile = serde_json::from_str(&std::fs::read_to_string(path)?).map_err(|e| bad(&e.to_string()))?;
        let mut car = VirtualCar::default();
        for r in &file.replies {
            let (bus, digits) = if r.transport == "can29" { (Bus::Can29, 8) } else { (Bus::Can11, 3) };
            let mut to = Address::new(bus, id(&r.tx)?, r.rx.as_deref().map(id).transpose()?);
            to.ext = r.ext.as_deref().map(hex).transpose()?.and_then(|e| e.first().copied());
            let frames = r.frames.iter().map(|f| {
                let (from, data) = f.split_at_checked(digits).ok_or_else(|| bad(f))?;
                Ok((id(from)?, hex(data)?))
            });
            car.record(&to, &hex(&r.request)?, frames.collect::<Result<_, DemoError>>()?);
        }
        car.add_support_masks(Bus::Can11);
        // The file holds a few separate moments of the car, not a drive. Jumping between them on every request would
        // look like a wild signal, and values in between would be invented.
        car.dwell = Duration::from_secs(15);
        Ok(Self { vehicle: file.vehicle, year: file.year, car })
    }
}

impl VirtualCar {
    /// Adds one recorded reply. Several replies to one request are played in turn, and then again from the start.
    pub fn record(&mut self, to: &Address, payload: &[u8], frames: Vec<Frame>) {
        let frames = without_leftovers(frames, usize::from(to.ext.is_some()), payload);
        if let Some((id, _)) = frames.first() {
            self.session_reply.entry((to.tx, to.ext)).or_insert(*id);
        }
        self.recordings.entry(key(to, payload)).or_default().push_back(frames);
    }

    pub fn fail(&mut self, to: &Address, payload: &[u8], faults: impl IntoIterator<Item = Fault>) {
        self.faults.entry(key(to, payload)).or_default().extend(faults);
    }

    pub fn require_session(&mut self, to: &Address, payload: &[u8], session: u8) {
        self.needs_session.insert(key(to, payload), session);
    }

    /// Answers the support masks (PIDs 00, 20, ...) from the service 01 recordings of this car.
    pub fn add_support_masks(&mut self, bus: Bus) {
        let mut pids: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
        for ((b, _, _, payload), replies) in &self.recordings {
            if let ([0x01, pid], true, Some(frames)) = (&payload[..], *b == bus, replies.front())
                && pid % 0x20 != 0
                && let Some((id, _)) = frames.first()
            {
                pids.entry(*id).or_default().push(*pid);
            }
        }
        for base in (0u8..=0xE0).step_by(0x20) {
            let mut frames = Vec::new();
            for (id, list) in &pids {
                let Some(highest) = list.iter().max().filter(|p| **p > base) else { continue };
                let mut mask = 0u32;
                for p in list.iter().filter(|p| **p > base && **p - base <= 0x20) {
                    mask |= 1 << (0x20 - (p - base));
                }
                if u32::from(*highest) > u32::from(base) + 0x20 {
                    mask |= 1;
                }
                frames.push((*id, [&[0x06, 0x41, base][..], &mask.to_be_bytes(), &[0xAA]].concat()));
            }
            if !frames.is_empty() {
                self.record(&Address::functional(bus), &[0x01, base], frames);
            }
        }
        // A broadcast reaches every module that answers the same PID at its own address.
        let physical: Vec<(Key, VecDeque<Vec<Frame>>)> = self
            .recordings
            .iter()
            .filter(|(k, _)| k.0 == bus && k.3.len() == 2 && k.3[0] == 0x01 && k.3[1] % 0x20 != 0)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (k, replies) in physical {
            self.recordings.entry(key(&Address::functional(bus), &k.3)).or_default().extend(replies);
        }
    }

    /// A frame from the tester arrives on the bus.
    pub fn on_frame(&mut self, now: Duration, bus: Bus, id: u32, data: &[u8]) {
        self.received.push((now, id, data.to_vec()));
        // The same bytes can mean "extended address first" or not. The recordings decide.
        for ext in [None, data.first().copied()] {
            let body = &data[usize::from(ext.is_some())..];
            let Some(&pci) = body.first() else { continue };
            if pci == 0x30 {
                let (go, wait) =
                    std::mem::take(&mut self.held).into_iter().partition(|h| (h.0, h.1, h.2) == (bus, id, ext));
                self.held = wait;
                let go: Vec<Held> = go;
                for (_, _, _, frames) in go {
                    self.schedule(now + FRAME_SPACING, bus, frames);
                }
            } else if let Some(payload) = body.get(1..=usize::from(pci)).filter(|p| !p.is_empty() && pci < 8) {
                self.on_request(now, (bus, id, ext, payload.to_vec()));
            }
        }
    }

    fn on_request(&mut self, now: Duration, key: Key) {
        let (bus, id, ext, payload) = &key;
        let (bus, module) = (*bus, (*id, *ext));
        let at = now + REPLY_DELAY;
        if let ([0x10, session], Some(&from)) = (&payload[..], self.session_reply.get(&module)) {
            self.sessions.entry(module).or_default().push(*session);
            let frame = single(from, *ext, &[0x50, *session, 0x00, 0x32, 0x01, 0xF4]);
            return self.schedule(at, bus, vec![frame]);
        }
        // Tester present. A module with a recording did answer, so it is there.
        if let ([0x3E, 0x00], Some(&from), false) =
            (&payload[..], self.session_reply.get(&module), self.recordings.contains_key(&key))
        {
            return self.schedule(at, bus, vec![single(from, *ext, &[0x7E, 0x00])]);
        }
        let Some(replies) = self.recordings.get(&key) else { return };
        let turn = if self.dwell.is_zero() { 0 } else { (now.as_millis() / self.dwell.as_millis()) as usize };
        let Some(mut frames) = replies.get(turn % replies.len().max(1)).cloned() else { return };
        let from = frames.first().map_or(0, |f| f.0);
        let refuse = |nrc| single(from, *ext, &[0x7F, payload[0], nrc]);
        if let Some(need) = self.needs_session.get(&key)
            && self.sessions.get(&module).and_then(|s| s.last()) != Some(need)
        {
            return self.schedule(at, bus, vec![refuse(0x7F)]);
        }
        let mut delay = Duration::ZERO;
        match self.faults.get_mut(&key).and_then(VecDeque::pop_front) {
            None => {}
            Some(Fault::Silence) => return,
            Some(Fault::Refuse(nrc)) => return self.schedule(at, bus, vec![refuse(nrc)]),
            Some(Fault::Busy(times)) => {
                for i in 0..times {
                    self.schedule(at + Duration::from_millis(500) * i, bus, vec![refuse(0x78)]);
                }
                delay = Duration::from_millis(500) * times;
            }
            Some(Fault::LoseFrame(n)) if n < frames.len() => {
                frames.remove(n);
            }
            Some(Fault::LoseFrame(_)) => {}
        }
        let skip = usize::from(ext.is_some());
        let kind = |f: &Frame| f.1.get(skip).map(|b| b >> 4);
        // Each module sends its first frame, and the rest only after flow control at its own address.
        let (now_, later): (Vec<Frame>, Vec<Frame>) = frames.into_iter().partition(|f| kind(f) != Some(2));
        for f in now_.iter().filter(|f| kind(f) == Some(1)) {
            let to = Address { ext: *ext, ..Address::new(bus, *id, None) };
            let rest: Vec<Frame> = later.iter().filter(|l| l.0 == f.0).cloned().collect();
            if let Some(fc) = to.flow_control_id(f.0) {
                self.held.retain(|h| (h.0, h.1, h.2) != (bus, fc, *ext) || h.3.first().is_some_and(|r| r.0 != f.0));
                self.held.push((bus, fc, *ext, rest));
            }
        }
        self.schedule(at + delay, bus, now_);
        if let (true, Some(r)) = (self.dwell.is_zero(), self.recordings.get_mut(&key)) {
            r.rotate_left(1);
        }
    }

    fn schedule(&mut self, at: Duration, bus: Bus, frames: Vec<Frame>) {
        for (i, f) in (0u32..).zip(frames) {
            self.order += 1;
            self.queue.insert((at + FRAME_SPACING * i, self.order), (bus, f));
        }
    }

    pub fn next_frame_at(&self) -> Option<Duration> {
        self.queue.keys().next().map(|k| k.0)
    }

    pub fn take_frame(&mut self) -> Option<(Duration, Bus, Frame)> {
        self.queue.pop_first().map(|((at, _), (bus, f))| (at, bus, f))
    }
}

/// Some recordings also hold frames of an earlier request to the same module. Drops a long message that does not
/// echo `payload`, when the same module also sent one that does.
fn without_leftovers(frames: Vec<Frame>, skip: usize, payload: &[u8]) -> Vec<Frame> {
    let echoes = |f: &Frame| {
        let first = f.1.get(skip..).filter(|b| b.len() > 2 && b[0] >> 4 == 1);
        first.map(|b| {
            b[2] == payload[0].wrapping_add(0x40) && payload[1..].iter().eq(b[3..].iter().take(payload.len() - 1))
        })
    };
    let answered: Vec<u32> = frames.iter().filter(|f| echoes(f) == Some(true)).map(|f| f.0).collect();
    // Parts that come before the first long message belong to an earlier one.
    let mut dropping = answered.clone();
    frames
        .into_iter()
        .filter(|f| {
            match echoes(f) {
                Some(false) if answered.contains(&f.0) => dropping.push(f.0),
                Some(_) => dropping.retain(|id| *id != f.0),
                None => {}
            }
            let is_part = f.1.get(skip).is_some_and(|b| matches!(b >> 4, 1 | 2));
            !(is_part && dropping.contains(&f.0))
        })
        .collect()
}

fn key(to: &Address, payload: &[u8]) -> Key {
    (to.bus, to.tx, to.ext, payload.to_vec())
}

fn single(id: u32, ext: Option<u8>, payload: &[u8]) -> Frame {
    let mut d: Vec<u8> = ext.map(|_| 0xF1).into_iter().collect();
    d.push(payload.len() as u8);
    d.extend_from_slice(payload);
    d.resize(8, 0xAA);
    (id, d)
}

enum Clock {
    /// Jumps to the next event, so tests run faster than real time.
    Virtual(Duration),
    Real(Instant),
}

/// Reaches a [`VirtualCar`] like a raw CAN adapter.
pub struct Simulator {
    pub car: std::sync::Arc<std::sync::Mutex<VirtualCar>>,
    clock: Clock,
    capabilities: Capabilities,
}

impl Simulator {
    /// Time stands still until something happens. For tests.
    pub fn instant(car: VirtualCar) -> Self {
        Self::new(car, Clock::Virtual(Duration::ZERO))
    }

    /// Real time, for the demo vehicle.
    pub fn live(car: VirtualCar) -> Self {
        Self::new(car, Clock::Real(Instant::now()))
    }

    fn new(car: VirtualCar, clock: Clock) -> Self {
        Self {
            car: std::sync::Arc::new(std::sync::Mutex::new(car)),
            clock,
            capabilities: Capabilities {
                raw_can: true,
                elm_at: false,
                can29: true,
                ext_addr: true,
                manual_flow_control: true,
                auto_flow_control: false,
                bitrates: Vec::new(),
                max_in_flight: 4,
                first_reply_timeout: Duration::from_millis(250),
            },
        }
    }

    pub fn capabilities_mut(&mut self) -> &mut Capabilities {
        &mut self.capabilities
    }

    fn car(&self) -> std::sync::MutexGuard<'_, VirtualCar> {
        self.car.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Transport for Simulator {
    fn name(&self) -> String {
        "Demo vehicle (recorded data)".into()
    }

    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn now(&self) -> Duration {
        match &self.clock {
            Clock::Virtual(t) => *t,
            Clock::Real(start) => start.elapsed(),
        }
    }

    fn set_bitrate(&mut self, _: u32) -> Result<(), TransportError> {
        Ok(())
    }

    fn send(&mut self, frame: &OutFrame, _: &Address, _: Duration) -> Result<(), TransportError> {
        let now = self.now();
        self.car().on_frame(now, frame.bus(), frame.id(), frame.bytes());
        Ok(())
    }

    fn recv(&mut self, until: Duration) -> Result<Event, TransportError> {
        let next = self.car().next_frame_at().filter(|t| *t <= until);
        let wake = next.unwrap_or(until);
        match &mut self.clock {
            Clock::Virtual(t) => *t = wake.max(*t),
            Clock::Real(start) => std::thread::sleep(wake.saturating_sub(start.elapsed())),
        }
        Ok(match next.and_then(|_| self.car().take_frame()) {
            Some((at, bus, (id, data))) => Event::Frame { at, bus, id, data },
            None => Event::Nothing,
        })
    }
}

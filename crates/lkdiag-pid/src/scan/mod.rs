//! The system scan: which modules answer, and which fault codes they hold. Only reads, and clears nothing.
mod codes;
mod report;

pub use report::{About, html};

use crate::{
    catalogue::{KnownModule, ListRole},
    engine::{
        Address, AnswerKind, Bus, Engine, FAULT_STATUS, ModuleKey, Outcome, ReadRequest, TransportError, Unavailable,
        discovery::StandardPids, nrc,
    },
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap},
    sync::atomic::{AtomicBool, Ordering},
};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum CodeState {
    /// The fault is there now.
    Active,
    Confirmed,
    /// Seen, but not often enough to be confirmed.
    Pending,
    /// The code asks for a warning light.
    WarningLight,
    /// In the memory. The module says no more, or not in a way that is the same for all makers.
    Stored,
    /// Stays until the car itself has checked the repair.
    Permanent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct FaultCode {
    /// In SAE notation, for example P0301-00.
    pub code: String,
    /// The module says that its codes follow SAE. Otherwise `raw` is what the maker's documents may list.
    pub certain: bool,
    /// The bytes as the module sent them.
    pub raw: String,
    pub states: Vec<CodeState>,
    /// The status byte, in hex.
    pub status: Option<String>,
}

/// What came of reading a module's own fault memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum FaultMemory {
    Read,
    /// The module wants an extended session first, and the user has not allowed it.
    NeedsSession,
    Locked,
    NotSupported,
    Refused,
    NoReply,
    /// A reply came, but it does not have the form of the standard.
    Unclear,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ScannedModule {
    /// From the catalogue. `None`: the source does not name it.
    pub name: Option<String>,
    /// What the module calls itself (22 F197) and its part number (22 F187), if it says so.
    pub own_name: Option<String>,
    pub part_number: Option<String>,
    pub send_id: String,
    pub reply_id: String,
    pub ext_addr: Option<String>,
    /// Why LKdiag looked here.
    pub list: ListRole,
    pub memory: FaultMemory,
    /// One sentence when there is something to say about the memory.
    pub detail: Option<String>,
    pub codes: Vec<FaultCode>,
    /// Emission-related codes from the standard OBD-II services 03, 07 and 0A.
    pub emission: Vec<FaultCode>,
    /// Different codes in both lists together.
    pub count: u32,
}

impl ScannedModule {
    fn new(to: &Address, from: u32, name: Option<String>, list: ListRole) -> Self {
        Self {
            name,
            own_name: None,
            part_number: None,
            send_id: to.bus.id_text(to.tx),
            reply_id: to.bus.id_text(from),
            ext_addr: to.ext.map(|e| format!("{e:02X}")),
            list,
            memory: FaultMemory::NoReply,
            detail: None,
            codes: Vec::new(),
            emission: Vec::new(),
            count: 0,
        }
    }

    /// The same fault is often in both memories, with the failure type only in the module's own.
    fn count(&mut self) {
        let own = |e: &FaultCode| self.codes.iter().any(|c| c.code.get(..5) == e.code.get(..5));
        self.count = (self.codes.len() + self.emission.iter().filter(|e| !own(e)).count()) as u32;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct SilentModule {
    pub name: Option<String>,
    pub send_id: String,
    pub ext_addr: Option<String>,
    pub list: ListRole,
    /// Set when LKdiag could not ask properly, so that silence says nothing.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum ScanEnd {
    Complete,
    Stopped,
    ConnectionLost,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub end: ScanEnd,
    pub modules: Vec<ScannedModule>,
    pub silent: Vec<SilentModule>,
    /// Did any module answer the standard request for emission-related codes?
    pub emission_read: bool,
    /// Addresses on the list. More than `modules` and `silent` together when the scan ended early.
    pub planned: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ScanUpdate {
    pub done: u32,
    pub total: u32,
    /// The module that is asked next.
    pub next: Option<String>,
    pub found: Option<ScannedModule>,
}

/// One address to try.
#[derive(Debug, Clone, PartialEq)]
pub struct ScanTarget {
    to: Address,
    /// Reply IDs to try. Empty: any module that answers counts.
    replies: Vec<u32>,
    name: Option<String>,
    list: ListRole,
}

impl ScanTarget {
    fn title(&self) -> String {
        let id = self.to.to_string();
        self.name.as_ref().map_or_else(|| id.clone(), |n| format!("{n} ({id})"))
    }
}

/// The modules the lists mention, and the addresses that the OBD-II standard sets aside.
pub fn targets(
    known: Vec<KnownModule>,
    pids: Option<&StandardPids>,
    learned: &HashMap<ModuleKey, u32>,
) -> Vec<ScanTarget> {
    let mut out: Vec<ScanTarget> = Vec::new();
    let mut add = |to: Address, replies: Vec<u32>, name, list| {
        if !out.iter().any(|t| t.to.module() == to.module()) {
            out.push(ScanTarget { to, replies, name, list });
        }
    };
    for k in known {
        let mut replies = k.replies.clone();
        if let (true, Some(rx)) = (replies.is_empty(), learned.get(&k.key())) {
            replies.push(*rx);
        }
        add(k.to, replies, k.name, k.list);
    }
    // Modules that answered a broadcast.
    for (bus, rx) in pids.iter().flat_map(|p| p.modules.keys().map(|rx| (p.bus, *rx))) {
        if let Some(tx) = Address::functional(bus).flow_control_id(rx) {
            add(Address::new(bus, tx, None), vec![rx], None, ListRole::Standard);
        }
    }
    // ISO 15765-4 sets aside 7E0 to 7E7 on 11-bit CAN. Not every module there answers a broadcast.
    if pids.is_none_or(|p| p.bus == Bus::Can11) {
        for tx in 0x7E0..=0x7E7 {
            add(Address::new(Bus::Can11, tx, None), vec![tx + 8], None, ListRole::Standard);
        }
    }
    out
}

/// The answer of one module to one question.
enum Said {
    Data(Vec<u8>),
    Refused(u8),
    Silent(Option<String>),
}

struct Scanner<'a> {
    engine: &'a mut Engine,
}

impl Scanner<'_> {
    /// Asks a module whose reply ID is known. Tries twice, because one frame can get lost.
    fn ask(&mut self, to: &Address, payload: &[u8], session: Option<u8>) -> Result<Said, TransportError> {
        let request = ReadRequest::new(payload, &Default::default()).expect("the scan only reads");
        let mut problem = None;
        for _ in 0..2 {
            match self.engine.exchange(to.clone(), request.clone(), session)? {
                Outcome::Answered(a) => {
                    return Ok(match a.into_iter().next().map(|a| a.kind) {
                        Some(AnswerKind::Data(d)) => Said::Data(d),
                        Some(AnswerKind::Refused(n)) => Said::Refused(n),
                        None => Said::Silent(None),
                    });
                }
                Outcome::Timeout => problem = None,
                Outcome::Incomplete => problem = Some("Part of the reply was lost.".into()),
                Outcome::BusError(e) => problem = Some(e),
                Outcome::Unavailable(Unavailable::SessionRefused { nrc, .. }) => {
                    return Ok(nrc.map_or(Said::Silent(None), Said::Refused));
                }
                Outcome::Unavailable(Unavailable::Adapter(what)) => {
                    return Ok(Said::Silent(Some(format!("This adapter does not support {what}."))));
                }
                Outcome::Unavailable(Unavailable::SessionNotAllowed(_)) => return Ok(Said::Silent(None)),
            }
        }
        Ok(Said::Silent(problem))
    }

    /// Which ID answers at this address. Any reply proves that a module is there, also a refusal.
    fn find(&mut self, t: &ScanTarget) -> Result<Result<u32, Option<String>>, TransportError> {
        // Tester present first. Some older modules ignore it in this form, but not a question about codes.
        let questions: [&[u8]; 2] = [&[0x3E, 0x00], &[0x19, 0x01, FAULT_STATUS]];
        let tries: Vec<Option<u32>> =
            if t.replies.is_empty() { vec![None] } else { t.replies.iter().copied().map(Some).collect() };
        let mut problem = None;
        for rx in tries {
            let to = Address { rx, ..t.to.clone() };
            for question in questions {
                let request = ReadRequest::new(question, &Default::default()).expect("the scan only reads");
                match self.engine.exchange(to.clone(), request, None)? {
                    Outcome::Answered(a) => {
                        if rx.is_some() {
                            return Ok(Ok(a[0].from));
                        }
                        // Without a reply ID, an unrelated frame can look like an answer. Twice is no accident.
                        for a in a {
                            let same = Address { rx: Some(a.from), ..to.clone() };
                            if let Said::Data(_) | Said::Refused(_) = self.ask(&same, question, None)? {
                                return Ok(Ok(a.from));
                            }
                        }
                    }
                    Outcome::Unavailable(Unavailable::Adapter(what)) => {
                        return Ok(Err(Some(format!("This adapter does not support {what}."))));
                    }
                    Outcome::BusError(e) => problem = Some(e),
                    Outcome::Incomplete => problem = Some("Part of the reply was lost.".into()),
                    Outcome::Timeout | Outcome::Unavailable(_) => {}
                }
            }
        }
        Ok(Err(problem))
    }

    fn read_memory(&mut self, to: &Address, m: &mut ScannedModule) -> Result<(), TransportError> {
        const CODES: [u8; 3] = [0x19, 0x02, FAULT_STATUS];
        let mut said = self.ask(to, &CODES, None)?;
        let mut session = None;
        if matches!(said, Said::Refused(0x7E | 0x7F)) && self.engine.sessions().extended {
            session = Some(0x03);
            said = self.ask(to, &CODES, session)?;
        }
        let refused = |m: &mut ScannedModule, n: u8| {
            (m.memory, m.detail) = match (nrc::meaning(n), n) {
                (_, 0x7E | 0x7F) if session.is_none() => (FaultMemory::NeedsSession, None),
                (nrc::Meaning::NotSupported, _) => (FaultMemory::NotSupported, None),
                (nrc::Meaning::Locked, _) => (FaultMemory::Locked, None),
                _ => (FaultMemory::Refused, Some(nrc::text(n))),
            };
        };
        match said {
            Said::Data(d) => match codes::uds(&d) {
                Some(list) => {
                    m.memory = FaultMemory::Read;
                    // Only needed to name codes, so a clean memory is not asked.
                    let about = if list.is_empty() {
                        None
                    } else {
                        Some(self.ask(to, &[0x19, 0x01, FAULT_STATUS], session)?)
                    };
                    let (format, total) = match about {
                        Some(Said::Data(a)) if a.len() == 4 => (Some(a[1]), Some(u16::from_be_bytes([a[2], a[3]]))),
                        _ => (None, None),
                    };
                    if let Some(total) = total.filter(|n| usize::from(*n) != list.len()) {
                        m.detail = Some(format!("The module counts {total} codes, but sent {}.", list.len()));
                    }
                    m.codes = list.into_iter().map(|c| codes::uds_code(c, format)).collect();
                }
                None => m.memory = FaultMemory::Unclear,
            },
            // Modules from before service 19 use the KWP2000 one.
            Said::Refused(0x11 | 0x12) => match self.ask(to, &[0x18, 0x02, 0xFF, 0x00], None)? {
                Said::Data(d) => match codes::kwp(&d) {
                    Some(list) => (m.memory, m.codes) = (FaultMemory::Read, list),
                    None => m.memory = FaultMemory::Unclear,
                },
                Said::Refused(n) => refused(m, n),
                Said::Silent(_) => m.memory = FaultMemory::NotSupported,
            },
            Said::Refused(n) => refused(m, n),
            Said::Silent(problem) => (m.memory, m.detail) = (FaultMemory::NoReply, problem),
        }
        if session.is_some() {
            self.engine.leave_session(to)?;
        }
        Ok(())
    }

    /// Never the vehicle number (F190) or a serial number (F18C).
    fn read_identity(&mut self, to: &Address, m: &mut ScannedModule) -> Result<(), TransportError> {
        for did in [0x97, 0x87] {
            match self.ask(to, &[0x22, 0xF1, did], None)? {
                Said::Data(d) if did == 0x97 => m.own_name = codes::text(&d),
                Said::Data(d) => m.part_number = codes::text(&d),
                Said::Refused(0x11) | Said::Silent(_) => break, // the other one would not do better
                Said::Refused(_) => {}
            }
        }
        Ok(())
    }

    /// Emission-related codes of every module that answers the standard services, by reply ID.
    fn read_emission(&mut self, bus: Bus) -> Result<BTreeMap<u32, Vec<FaultCode>>, TransportError> {
        let mut out: BTreeMap<u32, Vec<FaultCode>> = BTreeMap::new();
        for (service, state) in [(0x03, CodeState::Stored), (0x07, CodeState::Pending), (0x0A, CodeState::Permanent)] {
            let request = ReadRequest::new(&[service], &Default::default()).expect("the scan only reads");
            let Outcome::Answered(answers) = self.engine.exchange(Address::functional(bus), request, None)? else {
                continue;
            };
            for a in answers {
                let AnswerKind::Data(d) = a.kind else { continue };
                let list = out.entry(a.from).or_default();
                for c in codes::obd(&d, state).unwrap_or_default() {
                    match list.iter_mut().find(|k| k.raw == c.raw) {
                        Some(k) => k.states.push(state),
                        None => list.push(c),
                    }
                }
            }
        }
        Ok(out)
    }
}

/// Runs the scan. Also returns the reply IDs it learned for modules that had none in the source.
pub fn run(
    engine: &mut Engine,
    targets: &[ScanTarget],
    pids: Option<&StandardPids>,
    stop: &AtomicBool,
    mut on_update: impl FnMut(ScanUpdate),
) -> (ScanReport, Vec<(ModuleKey, u32)>) {
    let mut report = ScanReport {
        end: ScanEnd::Complete,
        modules: Vec::new(),
        silent: Vec::new(),
        emission_read: false,
        planned: targets.len() as u32,
    };
    let mut emission = BTreeMap::new();
    let mut learned = Vec::new();
    let mut scanner = Scanner { engine };
    let result = (|| {
        if let Some(p) = pids {
            emission = scanner.read_emission(p.bus)?;
            report.emission_read = !emission.is_empty();
        }
        let mut seen: Vec<(Bus, u32, Option<u8>)> = Vec::new();
        for (i, t) in targets.iter().enumerate() {
            if stop.load(Ordering::Relaxed) {
                report.end = ScanEnd::Stopped;
                return Ok(());
            }
            on_update(ScanUpdate { done: i as u32, total: report.planned, next: Some(t.title()), found: None });
            let bus = t.to.bus;
            let from = match scanner.find(t)? {
                Ok(from) => from,
                Err(problem) => {
                    report.silent.push(SilentModule {
                        name: t.name.clone(),
                        send_id: bus.id_text(t.to.tx),
                        ext_addr: t.to.ext.map(|e| format!("{e:02X}")),
                        list: t.list,
                        problem,
                    });
                    continue;
                }
            };
            if t.replies.is_empty() {
                learned.push((t.to.module(), from));
            }
            // Two request IDs can lead to one module.
            if seen.contains(&(bus, from, t.to.ext)) {
                continue;
            }
            seen.push((bus, from, t.to.ext));
            let to = Address { rx: Some(from), ..t.to.clone() };
            let mut m = ScannedModule::new(&to, from, t.name.clone(), t.list);
            if pids.is_some_and(|p| p.bus == bus) {
                m.emission = emission.remove(&from).unwrap_or_default();
            }
            scanner.read_memory(&to, &mut m)?;
            scanner.read_identity(&to, &mut m)?;
            m.count();
            report.modules.push(m.clone());
            on_update(ScanUpdate { done: i as u32 + 1, total: report.planned, next: None, found: Some(m) });
        }
        Ok::<(), TransportError>(())
    })();
    if let Err(e) = result {
        tracing::warn!("scan ended: {e}");
        report.end = ScanEnd::ConnectionLost;
    }
    // Codes that came with a broadcast are never dropped, even if their module did not answer on its own or the scan
    // ended before its turn.
    for (from, codes) in emission.into_iter().filter(|(_, c)| !c.is_empty()) {
        let Some(p) = pids else { break };
        let broadcast = Address::functional(p.bus);
        let to = Address::new(p.bus, broadcast.flow_control_id(from).unwrap_or(broadcast.tx), None);
        report.silent.retain(|s| s.send_id != to.bus.id_text(to.tx) || s.ext_addr.is_some());
        let target = targets.iter().find(|t| t.to.module() == to.module());
        let list = target.map_or(ListRole::Standard, |t| t.list);
        let mut m = ScannedModule::new(&to, from, target.and_then(|t| t.name.clone()), list);
        m.emission = codes;
        m.count();
        report.modules.push(m);
    }
    (report, learned)
}

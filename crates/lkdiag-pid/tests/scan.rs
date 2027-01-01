//! The system scan against simulated cars.
mod common;
use lkdiag_pid::{
    catalogue::{KnownModule, ListRole},
    engine::{Address, Bus, Engine, EngineConfig, ModuleKey, SessionPolicy, discovery::discover},
    scan::{self, CodeState, FaultMemory, ScanEnd, ScanReport, ScanUpdate},
    sim::{Demo, Fault, Frame, Simulator, VirtualCar},
};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

fn hex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
}

fn at(tx: u32, rx: u32) -> Address {
    Address::new(Bus::Can11, tx, Some(rx))
}

/// Cuts a reply into frames, as a module would.
fn reply(rx: u32, ext: bool, payload: &str) -> Vec<Frame> {
    let p = hex(payload);
    let front: Vec<u8> = if ext { vec![0xF1] } else { vec![] };
    let room = 7 - front.len();
    let frame = |pci: &[u8], d: &[u8]| {
        let mut f = [&front[..], pci, d].concat();
        f.resize(8, 0xAA);
        (rx, f)
    };
    if p.len() <= room {
        return vec![frame(&[p.len() as u8], &p)];
    }
    let (first, rest) = p.split_at(room - 1);
    let mut out = vec![frame(&[0x10 | (p.len() >> 8) as u8, p.len() as u8], first)];
    for (i, c) in rest.chunks(room).enumerate() {
        out.push(frame(&[0x20 | (i + 1) as u8 & 0x0F], c));
    }
    out
}

fn add(car: &mut VirtualCar, a: &Address, request: &str, answer: &str) {
    car.record(a, &hex(request), reply(a.rx.unwrap(), a.ext.is_some(), answer));
}

fn known(to: &Address, name: Option<&str>) -> KnownModule {
    KnownModule {
        to: Address { rx: None, ..to.clone() },
        replies: to.rx.into_iter().collect(),
        name: name.map(str::to_owned),
        list: ListRole::Model,
    }
}

struct Done {
    report: ScanReport,
    learned: Vec<(ModuleKey, u32)>,
    updates: Vec<ScanUpdate>,
    car: Arc<Mutex<VirtualCar>>,
}

fn scan(car: VirtualCar, list: Vec<KnownModule>, sessions: SessionPolicy) -> Done {
    let sim = Simulator::instant(car);
    let car = sim.car.clone();
    let mut e = Engine::new(Box::new(sim), EngineConfig { sessions, ..EngineConfig::default() });
    let pids = discover(&mut e).unwrap();
    let targets = scan::targets(list, pids.as_ref(), &HashMap::new());
    let mut updates = Vec::new();
    let (report, learned) = scan::run(&mut e, &targets, pids.as_ref(), &AtomicBool::new(false), |u| updates.push(u));
    Done { report, learned, updates, car }
}

fn module<'a>(d: &'a Done, send_id: &str) -> &'a scan::ScannedModule {
    d.report.modules.iter().find(|m| m.send_id == send_id).unwrap_or_else(|| panic!("{send_id}: {:?}", d.report))
}

/// A car with one module for every case.
fn workshop_car() -> (VirtualCar, Vec<KnownModule>) {
    let mut car = VirtualCar::default();
    let engine = at(0x7E0, 0x7E8);
    let broadcast = Address::functional(Bus::Can11);
    add(&mut car, &engine, "010C", "410C1AF8");
    add(&mut car, &engine, "19020D", "5902FF0301008F01710004");
    add(&mut car, &engine, "19010D", "5901FF000002");
    add(&mut car, &engine, "22F197", "7F2231");
    add(&mut car, &engine, "22F187", "62F187414243313233");
    car.record(&broadcast, &hex("03"), reply(0x7E8, false, "430203010420"));
    car.record(&broadcast, &hex("07"), reply(0x7E8, false, "47010171"));
    // A clean one, with a name of its own.
    let abs = at(0x760, 0x768);
    add(&mut car, &abs, "19020D", "5902FF");
    add(&mut car, &abs, "22F197", "62F197414253");
    // An older one that knows only KWP2000.
    let old = at(0x7A0, 0x7A8);
    add(&mut car, &old, "19020D", "7F1911");
    add(&mut car, &old, "1802FF00", "5801150060");
    // One that wants a session.
    let airbag = at(0x737, 0x73F);
    add(&mut car, &airbag, "19020D", "5902FF9A010008");
    add(&mut car, &airbag, "19010D", "5901FF010001");
    car.require_session(&airbag, &hex("19020D"), 0x03);
    car.require_session(&airbag, &hex("19010D"), 0x03);
    // One behind an extended address.
    let mut bmw = at(0x6F1, 0x612);
    bmw.ext = Some(0x12);
    add(&mut car, &bmw, "19020D", "5902FF480A1229D0040B0C");
    add(&mut car, &bmw, "19010D", "5901FF010002");
    // One without a reply ID in the source.
    let quiet = at(0x726, 0x72E);
    add(&mut car, &quiet, "19020D", "5902FF");
    car.add_support_masks(Bus::Can11);
    let list = vec![
        known(&engine, Some("Engine")),
        known(&abs, None),
        known(&old, None),
        known(&airbag, Some("Airbag")),
        known(&bmw, None),
        known(&Address { rx: None, ..quiet }, None),
        known(&at(0x7C6, 0x7CE), Some("Cluster")),
    ];
    (car, list)
}

#[test]
fn finds_every_module_and_reads_its_codes() {
    let (car, list) = workshop_car();
    let d = scan(car, list, SessionPolicy::default());
    assert_eq!(d.report.end, ScanEnd::Complete);
    assert!(d.report.emission_read);
    // Seven from the list, and 7E1 to 7E7.
    assert_eq!((d.report.planned, d.report.modules.len(), d.report.silent.len()), (14, 6, 8));

    let m = module(&d, "7E0");
    let codes: Vec<_> = m.codes.iter().map(|c| (c.code.as_str(), c.certain)).collect();
    assert_eq!(codes, [("P0301-00", true), ("P0171-00", true)]);
    assert!(m.codes[0].states.contains(&CodeState::Active) && m.codes[1].states == [CodeState::Pending]);
    let emission: Vec<_> = m.emission.iter().map(|c| (c.code.as_str(), c.states[0])).collect();
    assert_eq!(emission, [("P0301", CodeState::Stored), ("P0420", CodeState::Stored), ("P0171", CodeState::Pending)]);
    assert_eq!(m.count, 3, "P0301 and P0171 are in both memories");
    assert_eq!(m.part_number.as_deref(), Some("ABC123"));

    let m = module(&d, "760");
    assert_eq!((m.memory, m.count, m.own_name.as_deref()), (FaultMemory::Read, 0, Some("ABS")));
    let m = module(&d, "7A0");
    assert_eq!((m.memory, m.codes[0].code.as_str(), m.codes[0].certain), (FaultMemory::Read, "P1500", false));
    assert_eq!(module(&d, "737").memory, FaultMemory::NeedsSession);
    let m = module(&d, "6F1");
    assert_eq!((m.ext_addr.as_deref(), m.codes[0].raw.as_str(), m.codes[0].certain), (Some("12"), "480A12", false));
    assert_eq!(module(&d, "726").reply_id, "72E");
    assert_eq!(d.learned, [((Bus::Can11, 0x726, None), 0x72E)]);
    assert!(d.report.silent.iter().any(|s| s.name.as_deref() == Some("Cluster") && s.problem.is_none()));

    let found = d.updates.iter().filter(|u| u.found.is_some()).count();
    assert_eq!(found, 6);
    assert!(d.updates.windows(2).all(|w| w[0].done <= w[1].done));
}

/// Looks at the bus itself, not at what the engine says it sent.
#[test]
fn only_reads_reach_the_car() {
    for sessions in [SessionPolicy::default(), SessionPolicy { extended: true, ..SessionPolicy::default() }] {
        let (car, list) = workshop_car();
        let d = scan(car, list, sessions.clone());
        for (_, id, frame) in &d.car.lock().unwrap().received {
            let f = if *id == 0x6F1 { &frame[1..] } else { &frame[..] };
            if f[0] == 0x30 {
                continue;
            }
            let p = &f[1..=usize::from(f[0])];
            let ok = match p {
                [0x01, _] | [0x03 | 0x07 | 0x0A] | [0x19, 0x01 | 0x02, 0x0D] | [0x18, 0x02, 0xFF, 0x00] => true,
                [0x22, 0xF1, 0x87 | 0x97] | [0x3E, 0x00 | 0x80] => true,
                [0x10, 0x01 | 0x03] => sessions.extended,
                _ => false,
            };
            assert!(ok, "{id:03X} {p:02X?}");
        }
    }
}

#[test]
fn an_allowed_session_is_opened_only_where_needed_and_closed_again() {
    let (car, list) = workshop_car();
    let d = scan(car, list, SessionPolicy { extended: true, ..SessionPolicy::default() });
    let m = module(&d, "737");
    assert_eq!((m.memory, m.codes[0].raw.as_str()), (FaultMemory::Read, "9A0100"));
    let car = d.car.lock().unwrap();
    assert_eq!(car.sessions.len(), 1);
    assert_eq!(car.sessions[&(0x737, None)], [0x03, 0x01]);
}

#[test]
fn a_lost_frame_is_asked_again_and_bad_replies_give_no_codes() {
    let (mut car, list) = workshop_car();
    let engine = at(0x7E0, 0x7E8);
    car.fail(&engine, &hex("19020D"), [Fault::LoseFrame(1)]);
    add(&mut car, &at(0x7C6, 0x7CE), "19020D", "5902FF030100");
    let d = scan(car, list, SessionPolicy::default());
    assert_eq!(module(&d, "7E0").codes.len(), 2);
    let m = module(&d, "7C6");
    assert_eq!((m.memory, m.codes.len()), (FaultMemory::Unclear, 0));
}

#[test]
fn a_module_that_sends_fewer_codes_than_it_counts_is_noted() {
    let mut car = VirtualCar::default();
    let a = at(0x760, 0x768);
    add(&mut car, &a, "19020D", "5902FF03010008");
    add(&mut car, &a, "19010D", "5901FF000003");
    let d = scan(car, vec![known(&a, None)], SessionPolicy::default());
    assert_eq!(module(&d, "760").detail.as_deref(), Some("The module counts 3 codes, but sent 1."));
    assert!(!d.report.emission_read);
}

/// On some cars a module answers the broadcast and nothing else.
#[test]
fn codes_from_a_broadcast_are_never_dropped() {
    let mut car = VirtualCar::default();
    let all = Address::functional(Bus::Can11);
    car.record(&all, &hex("0100"), reply(0x7E9, false, "410080000000"));
    car.record(&all, &hex("03"), reply(0x7E9, false, "43010700"));
    let d = scan(car, vec![], SessionPolicy::default());
    let m = module(&d, "7E1");
    assert_eq!((m.emission[0].code.as_str(), m.memory, m.count), ("P0700", FaultMemory::NoReply, 1));
    assert!(d.report.silent.iter().all(|s| s.send_id != "7E1"));
}

/// Without a reply ID, normal traffic that looks like one answer must not become a module.
#[test]
fn one_chance_frame_is_no_module() {
    let mut car = VirtualCar::default();
    let a = at(0x726, 0x72E);
    car.record(&a, &hex("3E00"), reply(0x123, false, "7E00"));
    car.fail(&a, &hex("3E00"), [Fault::Busy(0), Fault::Silence, Fault::Silence]);
    let d = scan(car, vec![known(&Address { rx: None, ..a }, None)], SessionPolicy::default());
    assert!(d.report.modules.is_empty() && d.learned.is_empty());
}

#[test]
fn stops_when_asked_and_says_so() {
    let (car, list) = workshop_car();
    let mut e = Engine::new(Box::new(Simulator::instant(car)), EngineConfig::default());
    let targets = scan::targets(list, None, &HashMap::new());
    let stop = AtomicBool::new(false);
    let (r, _) = scan::run(&mut e, &targets, None, &stop, |u| stop.store(u.found.is_some(), Ordering::Relaxed));
    assert_eq!((r.end, r.modules.len()), (ScanEnd::Stopped, 1));
    assert!(scan::html(&r, &scan::About::default()).contains("stopped early"));
}

/// The demo car shows which modules answered when it was recorded. Its recording has no codes, and none are made up.
#[test]
fn the_demo_car_has_modules_and_no_codes() {
    let demo = Demo::open(&common::pack("../demo/demo-vehicle.json")).unwrap();
    let c = common::open();
    let list = c.modules(Some(&demo.vehicle), Some(demo.year), false).unwrap();
    let wide = c.modules(Some(&demo.vehicle), Some(demo.year), true).unwrap();
    assert!(wide.len() > list.len() && wide[..list.len()] == list[..]);
    assert!(wide.iter().all(|m| !m.to.is_functional()));
    let m = list.iter().find(|m| m.to.tx == 0x726).unwrap();
    assert_eq!(m.replies, [0x72E], "two entries of one module, one without a reply ID");
    let d = scan(demo.car, list, SessionPolicy::default());
    println!("{} modules, {} silent", d.report.modules.len(), d.report.silent.len());
    assert!(d.report.modules.len() >= 3);
    assert!(d.report.modules.iter().all(|m| m.count == 0 && m.memory == FaultMemory::NoReply));
}

/// Every vehicle gives a list that the engine can use, also the ones without data of their own.
#[test]
fn every_make_has_usable_addresses() {
    let c = common::open();
    for make in c.list_makes().unwrap() {
        let Some(v) = c.list_vehicles(&make.slug).unwrap().into_iter().next() else { continue };
        let all = c.modules(Some(&v.slug), None, true).unwrap();
        let mut keys: Vec<_> = all.iter().map(KnownModule::key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), all.len(), "{}", v.slug);
        assert!(!v.has_shared_list || !all.is_empty(), "{}", v.slug);
    }
}

mod common;
use lkdiag_pid::{
    engine::{
        Address, Answer, AnswerKind, Bus, Engine, EngineConfig, ManufacturerSession, Outcome, ReadRequest,
        SessionPolicy, Unavailable,
        discovery::discover,
        health::{Health, RequestHealth},
    },
    sim::{Fault, Frame, Simulator, VirtualCar},
};
use std::{
    fs,
    sync::{Arc, Mutex},
    time::Duration,
};

const MS: Duration = Duration::from_millis(1);

fn hex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
}

fn frames(list: &[(u32, &str)]) -> Vec<Frame> {
    list.iter().map(|(id, h)| (*id, hex(h))).collect()
}

fn did(s: &str) -> ReadRequest {
    ReadRequest::read(0x22, &hex(s)).unwrap()
}

fn engine(car: VirtualCar) -> (Engine, Arc<Mutex<VirtualCar>>) {
    with_sessions(car, SessionPolicy::default())
}

fn with_sessions(car: VirtualCar, sessions: SessionPolicy) -> (Engine, Arc<Mutex<VirtualCar>>) {
    let sim = Simulator::instant(car);
    let car = sim.car.clone();
    (Engine::new(Box::new(sim), EngineConfig { sessions, ..EngineConfig::default() }), car)
}

fn data(o: &Outcome) -> Vec<(u32, Vec<u8>)> {
    match o {
        Outcome::Answered(a) => a
            .iter()
            .map(|Answer { from, kind, .. }| match kind {
                AnswerKind::Data(d) => (*from, d.clone()),
                AnswerKind::Refused(n) => panic!("refused {n:02X}"),
            })
            .collect(),
        o => panic!("{o:?}"),
    }
}

fn refused(o: &Outcome) -> u8 {
    match o {
        Outcome::Answered(a) => match a[..] {
            [Answer { kind: AnswerKind::Refused(n), .. }] => n,
            _ => panic!("{a:?}"),
        },
        o => panic!("{o:?}"),
    }
}

fn sent(car: &Arc<Mutex<VirtualCar>>) -> Vec<(u32, Vec<u8>)> {
    car.lock().unwrap().received.iter().map(|(_, id, d)| (*id, d.clone())).collect()
}

const LONG: [&str; 3] = ["100B622E00010203", "2104050607080000", ""];

fn long_reply(id: u32) -> Vec<Frame> {
    frames(&[(id, LONG[0]), (id, LONG[1])])
}

#[test]
fn multi_frame() {
    let a = Address::new(Bus::Can11, 0x7B3, Some(0x7BB));
    let mut car = VirtualCar::default();
    car.record(&a, &hex("222E00"), long_reply(0x7BB));
    let (mut e, car) = engine(car);
    let o = e.exchange(a, did("2E00"), None).unwrap();
    assert_eq!(data(&o), [(0x7BB, vec![1, 2, 3, 4, 5, 6, 7, 8])]);
    assert_eq!(sent(&car), [(0x7B3, hex("03222E0055555555")), (0x7B3, hex("3000005555555555"))]);
}

#[test]
fn extended_address() {
    let mut a = Address::new(Bus::Can11, 0x6F1, Some(0x612));
    a.ext = Some(0x12);
    let mut car = VirtualCar::default();
    car.record(&a, &hex("222E00"), frames(&[(0x612, "F1100A622E000102"), (0x612, "F121030405060700")]));
    let (mut e, car) = engine(car);
    let o = e.exchange(a.clone(), did("2E00"), None).unwrap();
    assert_eq!(data(&o), [(0x612, vec![1, 2, 3, 4, 5, 6, 7])]);
    assert_eq!(sent(&car), [(0x6F1, hex("1203222E00555555")), (0x6F1, hex("1230000055555555"))]);
    // Another module on the same request ID is a different module.
    a.ext = Some(0x13);
    assert_eq!(e.exchange(a, did("2E00"), None).unwrap(), Outcome::Timeout);
}

#[test]
fn can_29_bit() {
    let a = Address::new(Bus::Can29, 0x18DA_10F1, Some(0x18DA_F110));
    let mut car = VirtualCar::default();
    car.record(&a, &hex("222E00"), long_reply(0x18DA_F110));
    let (mut e, _) = engine(car);
    assert_eq!(data(&e.exchange(a, did("2E00"), None).unwrap())[0].1, [1, 2, 3, 4, 5, 6, 7, 8]);
}

#[test]
fn two_modules_answer_a_broadcast() {
    for (bus, one, two, fc) in
        [(Bus::Can11, 0x7E8, 0x7EA, [0x7E0, 0x7E2]), (Bus::Can29, 0x18DA_F110, 0x18DA_F118, [0x18DA_10F1, 0x18DA_18F1])]
    {
        let a = Address::functional(bus);
        let mut car = VirtualCar::default();
        let mut both = long_reply(one);
        both.extend(frames(&[(two, "100A622E00A1A2A3"), (two, "21A4A5A6A7000000")]));
        car.record(&a, &hex("222E00"), both);
        let (mut e, car) = engine(car);
        let got = data(&e.exchange(a, did("2E00"), None).unwrap());
        assert_eq!(got.len(), 2);
        assert!(got.contains(&(one, vec![1, 2, 3, 4, 5, 6, 7, 8])));
        assert!(got.contains(&(two, vec![0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7])));
        // Flow control goes to each module, never to the broadcast ID.
        let ids: Vec<u32> = sent(&car).iter().filter(|(_, d)| d[0] == 0x30).map(|(id, _)| *id).collect();
        assert_eq!(ids, fc);
    }
}

#[test]
fn a_missing_reply_id_is_learned_not_guessed() {
    let a = Address::new(Bus::Can11, 0x746, None);
    let mut car = VirtualCar::default();
    // 123 is ordinary bus traffic that happens to look like a frame of a long message.
    car.record(
        &a,
        &hex("222E00"),
        frames(&[(0x123, "1020FFFFFFFFFFFF"), (0x74E, "0462 2E0007".replace(' ', "").as_str())]),
    );
    let (mut e, car) = engine(car);
    assert_eq!(data(&e.exchange(a, did("2E00"), None).unwrap()), [(0x74E, vec![7])]);
    assert_eq!(sent(&car).len(), 1, "no flow control for traffic that is not a reply");
}

#[test]
fn a_wrong_reply_id_or_echo_is_not_accepted() {
    let a = Address::new(Bus::Can11, 0x7E0, Some(0x7E8));
    let mut car = VirtualCar::default();
    car.record(&a, &hex("222E00"), frames(&[(0x7E9, "04622E0007"), (0x7E8, "04622E0107")]));
    let (mut e, _) = engine(car);
    assert_eq!(e.exchange(a, did("2E00"), None).unwrap(), Outcome::Timeout);
}

#[test]
fn a_lost_frame_drops_the_whole_reply() {
    let a = Address::new(Bus::Can11, 0x7B3, Some(0x7BB));
    let mut car = VirtualCar::default();
    car.record(
        &a,
        &hex("222E00"),
        frames(&[(0x7BB, "1014622E00010203"), (0x7BB, "2104050607080910"), (0x7BB, "2211121314151617")]),
    );
    car.fail(&a, &hex("222E00"), [Fault::LoseFrame(1)]);
    let (mut e, _) = engine(car);
    assert_eq!(e.exchange(a.clone(), did("2E00"), None).unwrap(), Outcome::Incomplete);
    assert_eq!(e.stats().lost_messages, 1);
    assert_eq!(data(&e.exchange(a, did("2E00"), None).unwrap())[0].1.len(), 17, "the next reply is complete");
}

#[test]
fn still_working_then_success() {
    let a = Address::new(Bus::Can11, 0x7E0, Some(0x7E8));
    let mut car = VirtualCar::default();
    car.record(&a, &hex("222E00"), frames(&[(0x7E8, "04622E0007")]));
    car.fail(&a, &hex("222E00"), [Fault::Busy(3), Fault::Busy(20)]);
    let (mut e, _) = engine(car);
    assert_eq!(data(&e.exchange(a.clone(), did("2E00"), None).unwrap()), [(0x7E8, vec![7])]);
    let start = e.now();
    assert_eq!(e.exchange(a, did("2E00"), None).unwrap(), Outcome::Timeout);
    assert_eq!(e.now() - start, 5000 * MS, "gives up after five seconds");
}

#[test]
fn refusals_and_timeouts() {
    let a = Address::new(Bus::Can11, 0x7E0, Some(0x7E8));
    let mut car = VirtualCar::default();
    car.record(&a, &hex("222E00"), frames(&[(0x7E8, "04622E0007")]));
    car.fail(&a, &hex("222E00"), [Fault::Refuse(0x31), Fault::Silence]);
    let (mut e, _) = engine(car);
    let o = e.exchange(a.clone(), did("2E00"), None).unwrap();
    assert_eq!(refused(&o), 0x31);
    let mut h = RequestHealth::default();
    h.record(&o, e.now(), 1000 * MS);
    assert_eq!((h.health(), h.next_at()), (Health::NotSupported(0x31), None));
    let start = e.now();
    assert_eq!(e.exchange(a, did("2E00"), None).unwrap(), Outcome::Timeout);
    assert_eq!((e.now() - start, e.stats().timeouts), (250 * MS, 1));
}

/// A dead request is asked every 10 s after three timeouts, and a live one keeps its pace.
#[test]
fn dead_requests_back_off() {
    let dead = Address::new(Bus::Can11, 0x700, Some(0x708));
    let live = Address::new(Bus::Can11, 0x7E0, Some(0x7E8));
    let mut car = VirtualCar::default();
    car.record(&live, &hex("222E00"), frames(&[(0x7E8, "04622E0007")]));
    let (mut e, car) = engine(car);
    let mut state = [(dead, RequestHealth::default()), (live, RequestHealth::default())];
    while e.now() < 60_000 * MS {
        for (a, h) in &mut state {
            if h.next_at().is_some_and(|t| t <= e.now()) {
                let o = e.exchange(a.clone(), did("2E00"), None).unwrap();
                h.record(&o, e.now(), 500 * MS);
            }
        }
        let until = state.iter().filter_map(|(_, h)| h.next_at()).min().unwrap();
        e.poll(until).unwrap();
    }
    let count = |id| sent(&car).iter().filter(|(i, _)| *i == id).count();
    assert_eq!(state[0].1.health(), Health::NoReply);
    assert!((7..=9).contains(&count(0x700)), "{}", count(0x700));
    assert!(count(0x7E0) > 105, "{}", count(0x7E0));
}

#[test]
fn several_modules_are_asked_at_once_but_one_request_each() {
    let addr = |n: u32| Address::new(Bus::Can11, 0x7E0 + n, Some(0x7E8 + n));
    let mut car = VirtualCar::default();
    for n in 0..3 {
        car.record(&addr(n), &hex("222E00"), long_reply(0x7E8 + n));
    }
    let (mut e, _) = engine(car);
    for n in 0..3 {
        assert!(e.can_submit(&addr(n)));
        e.submit(addr(n), did("2E00"), None).unwrap();
        assert!(!e.can_submit(&addr(n)));
    }
    for _ in 0..3 {
        let c = e.poll(1000 * MS).unwrap().unwrap();
        assert_eq!(data(&c.outcome), [(c.to.rx.unwrap(), vec![1, 2, 3, 4, 5, 6, 7, 8])]);
    }
    assert!(e.now() < 30 * MS, "in parallel, not one after the other");
}

fn session_car(session: u8) -> (Address, VirtualCar) {
    let a = Address::new(Bus::Can11, 0x7E0, Some(0x7E8));
    let mut car = VirtualCar::default();
    car.record(&a, &hex("222E00"), frames(&[(0x7E8, "04622E0007")]));
    car.require_session(&a, &hex("222E00"), session);
    (a, car)
}

#[test]
fn sessions_need_consent_are_kept_alive_and_end() {
    let (a, car) = session_car(3);
    let (mut e, log) = engine(car);
    assert_eq!(
        e.exchange(a.clone(), did("2E00"), Some(3)).unwrap(),
        Outcome::Unavailable(Unavailable::SessionNotAllowed(3))
    );
    assert!(sent(&log).is_empty(), "nothing is sent without consent");

    e.sessions().extended = true;
    assert_eq!(data(&e.exchange(a.clone(), did("2E00"), Some(3)).unwrap()), [(0x7E8, vec![7])]);
    let idle_from = e.now();
    assert!(e.poll(idle_from + 9000 * MS).unwrap().is_none());
    let hellos: Vec<Duration> =
        log.lock().unwrap().received.iter().filter(|r| r.2[1..3] == [0x3E, 0x80]).map(|r| r.0 - idle_from).collect();
    assert_eq!(hellos.len(), 4, "{hellos:?}");
    assert!(hellos.windows(2).all(|w| w[1] - w[0] <= 2001 * MS));
    e.exchange(a, did("2E00"), Some(3)).unwrap();
    drop(e);
    assert_eq!(log.lock().unwrap().sessions[&(0x7E0, None)], [3, 1], "one change in, one change back");
}

#[test]
fn manufacturer_sessions_are_allowed_one_by_one() {
    for (byte, s) in [(0xC0, ManufacturerSession::C0), (0x92, ManufacturerSession::X92)] {
        let (a, car) = session_car(byte);
        let (mut e, _) = with_sessions(car, SessionPolicy { extended: true, ..Default::default() });
        let blocked = Outcome::Unavailable(Unavailable::SessionNotAllowed(byte));
        assert_eq!(e.exchange(a.clone(), did("2E00"), Some(byte)).unwrap(), blocked);
        e.sessions().manufacturer.insert(s);
        assert_eq!(data(&e.exchange(a, did("2E00"), Some(byte)).unwrap()), [(0x7E8, vec![7])]);
    }
}

#[test]
fn session_01_is_sent_directly() {
    let a = Address::new(Bus::Can11, 0x7E0, Some(0x7E8));
    let mut car = VirtualCar::default();
    car.record(&a, &hex("222E00"), frames(&[(0x7E8, "04622E0007")]));
    let (mut e, log) = engine(car);
    e.exchange(a, did("2E00"), Some(1)).unwrap();
    assert_eq!(sent(&log).len(), 1);
}

#[test]
fn what_the_adapter_cannot_do_is_reported() {
    let mut sim = Simulator::instant(VirtualCar::default());
    sim.capabilities_mut().ext_addr = false;
    sim.capabilities_mut().can29 = false;
    let mut e = Engine::new(Box::new(sim), EngineConfig::default());
    let mut bmw = Address::new(Bus::Can11, 0x6F1, Some(0x612));
    bmw.ext = Some(0x12);
    for (a, why) in [(bmw, "extended addresses"), (Address::functional(Bus::Can29), "29-bit CAN")] {
        assert_eq!(e.exchange(a, did("2E00"), None).unwrap(), Outcome::Unavailable(Unavailable::Adapter(why)));
    }
}

#[test]
fn support_discovery_finds_the_bus_and_each_modules_pids() {
    for bus in [Bus::Can11, Bus::Can29] {
        let (tx, rx) = if bus == Bus::Can11 { (0x7E0, 0x7E8) } else { (0x18DA_10F1, 0x18DA_F110) };
        let mut car = VirtualCar::default();
        for (module, pids) in [(0, &[0x0C, 0x0D, 0x20 + 0x01, 0xA6][..]), (1, &[0x05][..])] {
            let a = if bus == Bus::Can11 {
                Address::new(bus, tx + module, Some(rx + module))
            } else {
                Address::new(bus, tx + (module << 8), Some(rx + module))
            };
            for &pid in pids {
                car.record(&a, &[1, pid], vec![(rx + module, vec![3, 0x41, pid, 1])]);
            }
        }
        car.add_support_masks(bus);
        let (mut e, _) = engine(car);
        let found = discover(&mut e).unwrap().unwrap();
        assert_eq!(found.bus, bus);
        for pid in [0x0C, 0x0D, 0x21, 0xA6] {
            assert!(found.modules[&rx].contains(&pid), "{pid:02X}");
        }
        assert!(!found.modules[&rx].contains(&0x05) && found.modules[&(rx + 1)].contains(&0x05));
        assert!(!found.supports(0x0B));
    }
    let (mut e, _) = engine(VirtualCar::default());
    assert_eq!(discover(&mut e).unwrap(), None);
}

/// Every recorded reply goes through the whole engine: request, flow control, reassembly, matching.
#[test]
fn recorded_replies_survive_the_engine() {
    use lkdiag_pid::engine::isotp::{Reply, replies};
    let (mut ok, mut other_id, mut broken) = (0, 0, 0);
    for line in fs::read_to_string(common::pack("tests/golden_vectors.jsonl")).unwrap().lines() {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        let text = |k: &str| v[k].as_str().unwrap().to_owned();
        let id = |k: &str| v[k].as_str().map(|s| u32::from_str_radix(s, 16).unwrap());
        let (bus, id_len) = if v["transport"] == "can29" { (Bus::Can29, 8) } else { (Bus::Can11, 3) };
        let reply: Vec<Frame> = text("reply")
            .lines()
            .map(|l| l.chars().filter(|c| !c.is_whitespace()).collect::<String>())
            .filter(|l| l.len() > id_len && l.chars().all(|c| c.is_ascii_hexdigit()))
            .map(|l| (u32::from_str_radix(&l[..id_len], 16).unwrap(), hex(&l[id_len..])))
            .collect();
        let mut a = Address::new(bus, id("tx").unwrap(), id("rx"));
        a.ext = v["ext"].as_str().map(|e| u8::from_str_radix(e, 16).unwrap());
        let (service, identifier) = (u8::from_str_radix(&text("service"), 16).unwrap(), hex(&text("identifier")));
        let want: Vec<(u32, Vec<u8>)> = replies(&reply, a.ext.is_some(), service, &identifier)
            .into_iter()
            .filter_map(|r| match r {
                Reply::Positive { from, data } => Some((from, data)),
                Reply::Negative { .. } => None,
            })
            .filter(|(from, _)| a.rx.is_none_or(|rx| rx == *from))
            .collect();
        let request = ReadRequest::read(service, &identifier).unwrap();
        let mut car = VirtualCar::default();
        car.record(&a, request.payload(), reply.clone());
        let (mut e, _) = engine(car);
        match e.exchange(a.clone(), request, None).unwrap() {
            Outcome::Answered(got) => {
                let first = got.iter().find_map(|g| match &g.kind {
                    AnswerKind::Data(d) => Some((g.from, d.clone())),
                    AnswerKind::Refused(_) => None,
                });
                match first {
                    Some(f) => assert!(want.contains(&f), "{line}"),
                    None => assert!(want.is_empty() || a.rx.is_some(), "{line}"),
                }
                ok += 1;
            }
            _ if want.is_empty() && reply.iter().all(|f| a.rx.is_some_and(|rx| rx != f.0)) => other_id += 1,
            o => {
                broken += 1;
                if broken <= 10 {
                    println!("{o:?} {line}");
                }
            }
        }
    }
    println!("answered {ok}, recorded from another reply ID {other_id}, not usable {broken}");
    assert!(ok > 37_000);
}

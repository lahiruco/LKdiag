mod common;
use lkdiag_pid::{
    catalogue::SignalQuery,
    decode,
    engine::{Address, AnswerKind, Bus, Engine, EngineConfig, Outcome, ReadRequest, discovery::discover},
    sim::{Demo, Simulator},
};

/// Browses the demo car like the app does, and decodes what it answers.
#[test]
fn the_demo_vehicle_answers_its_own_list() {
    let demo = Demo::open(&common::pack("../demo/demo-vehicle.json")).unwrap();
    let c = common::open();
    let mut e = Engine::new(Box::new(Simulator::instant(demo.car)), EngineConfig::default());
    let pids = discover(&mut e).unwrap().unwrap();
    assert!(pids.bus == Bus::Can11 && pids.supports(0x0C), "{pids:?}");
    let mut read = 0;
    for offset in [0, 500, 1000] {
        let q = SignalQuery {
            slug: Some(demo.vehicle.clone()),
            year: Some(demo.year),
            limit: Some(500),
            offset,
            ..SignalQuery::default()
        };
        for s in c.list_signals(&q).unwrap().items {
            if s.transport != "can11" || s.ext_addr.is_some() || s.blocked.is_some() {
                continue;
            }
            let id = |t: &str| u32::from_str_radix(t, 16).unwrap();
            let a = Address::new(Bus::Can11, id(&s.send_id), s.reply_id.as_deref().map(id));
            let n = |t: &str| (0..t.len() / 2).map(|i| id(&t[2 * i..2 * i + 2]) as u8).collect::<Vec<_>>();
            let request = ReadRequest::read(n(&s.service)[0], &n(&s.identifier)).unwrap();
            if let Outcome::Answered(answers) = e.exchange(a, request, None).unwrap()
                && let AnswerKind::Data(d) = &answers[0].kind
            {
                read += usize::from({
                    let x = c.definition(&s.uid).unwrap();
                    decode::read(&x.spec, &x.labels, d).unwrap().value.is_some()
                });
            }
        }
    }
    println!("{read} signals with a value");
    assert!(read > 250);
}

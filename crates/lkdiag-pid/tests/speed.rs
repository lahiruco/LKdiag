//! Alone in its file, so that no other test runs at the same time.
mod common;
use lkdiag_pid::catalogue::SignalQuery;
use std::time::Instant;

/// Acceptance: under 50 ms in a release build, in the largest model list.
#[test]
fn search_speed() {
    let c = common::open();
    let mut worst = (0.0f64, String::new());
    for shared in [false, true] {
        for q in ["", "t", "temp", "battery volt", "7E0", "22", "zzz"] {
            for offset in [0, 1000] {
                let q = SignalQuery {
                    query: Some(q.into()),
                    year: Some(2022),
                    include_shared: shared,
                    offset,
                    limit: Some(100),
                    slug: Some("renault-captur".into()),
                    ..SignalQuery::default()
                };
                let t = Instant::now();
                c.list_signals(&q).unwrap();
                let ms = t.elapsed().as_secs_f64() * 1e3;
                println!("{ms:6.1} ms  {:?} shared={shared} offset={offset}", q.query.as_deref().unwrap());
                if ms > worst.0 {
                    worst = (ms, format!("{:?} shared={shared}", q.query));
                }
            }
        }
    }
    println!("slowest search: {:.1} ms ({})", worst.0, worst.1);
    if !cfg!(debug_assertions) {
        assert!(worst.0 < 50.0, "{worst:?}");
    }
}

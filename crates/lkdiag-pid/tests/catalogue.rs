mod common;
use lkdiag_pid::{
    catalogue::*,
    decode::{Quality, YearFilter, read},
};
use std::time::Instant;

fn query(slug: &str) -> SignalQuery {
    SignalQuery { slug: Some(slug.into()), limit: Some(500), ..SignalQuery::default() }
}

fn all(c: &Catalogue, q: &SignalQuery) -> Vec<SignalSummary> {
    let mut out = Vec::new();
    loop {
        let page = c.list_signals(&SignalQuery { offset: out.len() as u32, ..q.clone() }).unwrap();
        out.extend(page.items);
        if out.len() as u32 >= page.total {
            assert_eq!(out.len() as u32, page.total);
            return out;
        }
    }
}

#[test]
fn row_counts_equal_the_manifest() {
    let db = common::raw();
    let m: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(common::pack("manifest.json")).unwrap()).unwrap();
    let tables = m["table_rows"].as_object().unwrap();
    assert_eq!(tables.len(), 13);
    for (table, want) in tables {
        let got: i64 = db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap();
        assert_eq!(got, want.as_i64().unwrap(), "{table}");
    }
}

#[test]
fn every_signal_has_a_usable_definition_or_an_error_flag() {
    let (c, db) = (common::open(), common::raw());
    let mut st = db.prepare("SELECT uid FROM signal").unwrap();
    for uid in st.query_map([], |r| r.get::<_, String>(0)).unwrap() {
        let d = c.definition(&uid.unwrap()).unwrap();
        assert!((1..=40).contains(&d.spec.bit_length) && d.spec.div != 0.0);
    }
    let mut st = db.prepare("SELECT DISTINCT f FROM (SELECT year_filter f FROM vehicle_signal UNION SELECT debug_filter FROM vehicle_signal) WHERE f IS NOT NULL").unwrap();
    for f in st.query_map([], |r| r.get::<_, String>(0)).unwrap() {
        serde_json::from_str::<YearFilter>(&f.unwrap()).unwrap();
    }
}

#[test]
fn injection_timing_uses_the_correction() {
    let c = common::open();
    let page = c.list_signals(&SignalQuery { query: Some("5D".into()), ..SignalQuery::default() }).unwrap();
    let s = page.items.iter().find(|s| s.name == "Fuel injection timing").unwrap();
    assert!(s.corrected && s.blocked.is_none());
    let d = c.definition(&s.uid).unwrap();
    let r = read(&d.spec, &d.labels, &[0x69, 0x00]).unwrap();
    assert_eq!((r.value, r.in_range, r.quality), (Some(0.0), true, Quality::Ok));
    let detail = c.get_signal(&s.uid).unwrap();
    assert!(detail.source_formula.contains("38665") && detail.correction.unwrap().formula.contains("210"));
    assert_eq!(s.unit.as_deref(), Some("°"));
}

#[test]
fn vehicles_have_three_states() {
    let c = common::open();
    let (mut own, mut shared, mut none) = (0, 0, 0);
    for make in c.list_makes().unwrap() {
        for v in c.list_vehicles(&make.slug).unwrap() {
            assert!(!v.slug.contains('@'), "year variants are not separate models");
            assert_eq!(v.signals > 0, v.state == VehicleState::OwnList);
            match v.state {
                VehicleState::OwnList => own += 1,
                VehicleState::SharedOnly => shared += 1,
                VehicleState::NoData => none += 1,
            }
        }
    }
    assert_eq!((own, shared + none, none), (637, 170, 28));
}

#[test]
fn lists_resolve_in_order_and_years_pick_variants() {
    let c = common::open();
    let slugs = |slug, year, shared| -> Vec<String> {
        c.resolve_vehicle(slug, year, shared).unwrap().into_iter().map(|l| l.slug).collect()
    };
    assert_eq!(slugs(None, None, false), ["sae-j1979"]);
    assert_eq!(slugs(Some("ford-ranger"), None, false), ["sae-j1979", "ford-ranger"]);
    assert_eq!(slugs(Some("ford-ranger"), Some(1999), false), ["sae-j1979", "ford-ranger@0000-2004"]);
    assert_eq!(slugs(Some("ford-ranger"), Some(2018), false), ["sae-j1979", "ford-ranger@2005-2018"]);
    assert_eq!(slugs(Some("ford-ranger"), Some(2019), true), ["sae-j1979", "ford-ranger", "_make-ford"]);
    assert!(matches!(c.resolve_vehicle(Some("nope"), None, false), Err(CatalogueError::UnknownVehicle(_))));
    assert!(c.resolve_vehicle(Some("ford-ranger@2005-2018"), None, false).is_err());
}

#[test]
fn shared_lists_need_an_opt_in_and_never_look_confirmed() {
    let c = common::open();
    let without = all(&c, &query("kia-ev6"));
    assert!(without.iter().all(|s| s.list != ListRole::MakeShared));
    let with = all(&c, &SignalQuery { include_shared: true, ..query("kia-ev6") });
    assert!(with.len() > without.len());
    assert!(with.iter().filter(|s| s.list == ListRole::MakeShared).all(|s| s.status == Status::Unconfirmed));
    let mut uids: Vec<_> = with.iter().map(|s| &s.uid).collect();
    uids.sort();
    uids.dedup();
    assert_eq!(uids.len(), with.len(), "a signal in two lists appears once");
}

/// Recomputes status and visibility from the raw rows, for every vehicle and a spread of years.
#[test]
fn status_follows_the_chosen_year() {
    let (c, db) = (common::open(), common::raw());
    let parse = |f: &Option<String>| f.as_ref().map(|f| serde_json::from_str::<YearFilter>(f).unwrap());
    let mut changed = 0;
    for slug in ["hyundai-ioniq-5", "ford-f-150", "toyota-prius", "volkswagen-golf", "honda-civic", "bmw-3-series"] {
        type Row = (String, String, Option<String>, Option<String>);
        let rows: Vec<Row> = db
            .prepare("SELECT s.uid, vs.status, vs.year_filter, vs.debug_filter FROM vehicle_signal vs JOIN vehicle v ON v.id=vs.vehicle_id JOIN signal s ON s.id=vs.signal_id WHERE v.slug=?1 AND vs.is_hidden=0")
            .unwrap()
            .query_map([slug], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        for year in [2003, 2012, 2018, 2024] {
            let got = all(&c, &SignalQuery { year: Some(year), ..query(slug) });
            let got: std::collections::HashMap<_, _> =
                got.iter().filter(|s| s.list == ListRole::Model).map(|s| (s.uid.clone(), s.status)).collect();
            let mut want = std::collections::HashMap::new();
            for (uid, status, yf, df) in &rows {
                if parse(yf).is_some_and(|f| !f.matches(year)) {
                    continue;
                }
                let ok = status == "confirmed" && !parse(df).is_some_and(|f| f.matches(year));
                changed += u32::from(status == "confirmed" && !ok);
                let e = want.entry(uid.clone()).or_insert(Status::Unconfirmed);
                if ok {
                    *e = Status::Confirmed;
                }
            }
            assert_eq!(got, want, "{slug} {year}");
        }
    }
    assert!(changed > 0, "the sample must contain signals that lose their confirmation in some year");
}

#[test]
fn search_finds_names_identifiers_and_modules() {
    let c = common::open();
    let find = |q: &str| c.list_signals(&SignalQuery { query: Some(q.into()), ..query("renault-captur") }).unwrap();
    assert!(find("engine spe").items.iter().any(|s| s.name.to_lowercase().contains("engine speed")));
    assert!(find("0C").items.iter().any(|s| s.service == "01" && s.identifier == "0C"));
    let by_module = find("7e0");
    assert!(by_module.total > 0);
    assert!(by_module.items.iter().any(|s| s.send_id == "7E0"));
    let m = c.list_signals(&SignalQuery { module: Some("7e0".into()), ..query("renault-captur") }).unwrap();
    assert!(m.total > 0 && m.items.iter().all(|s| s.send_id == "7E0"));
    // Nothing typed is read as an operator, and nothing breaks the query.
    for odd in ["\"", "a\"b", "NOT", "temp OR", "(", "*", "name:x", "-", "'; DROP TABLE signal", "NEAR(a b)", "%", "é"]
    {
        find(odd);
    }
    assert_eq!(find("zzzzqqq").total, 0);
}

#[test]
fn order_is_status_then_name_and_pages_do_not_overlap() {
    let c = common::open();
    let rows = all(&c, &SignalQuery { limit: Some(97), ..query("renault-captur") });
    let rank = |s: &SignalSummary| match s.status {
        Status::Standard => 0,
        Status::Confirmed => 1,
        Status::Unconfirmed => 2,
    };
    assert!(
        rows.windows(2).all(|w| {
            (rank(&w[0]), w[0].name.to_ascii_lowercase()) <= (rank(&w[1]), w[1].name.to_ascii_lowercase())
        })
    );
    assert_eq!(rows.iter().filter(|s| s.list == ListRole::Model).count(), 1497);
    let cats = c.list_categories(&query("renault-captur")).unwrap();
    assert_eq!(cats.iter().map(|c| c.signals as usize).sum::<usize>(), rows.len());
    let confirmed = all(&c, &SignalQuery { status: Some(Status::Confirmed), ..query("renault-captur") });
    assert_eq!(confirmed.len(), rows.iter().filter(|s| s.status == Status::Confirmed).count());
}

#[test]
fn doubtful_definitions_are_blocked_or_flagged() {
    let (c, db) = (common::open(), common::raw());
    // MG: same bits, different modules. Not a conflict, so both stay usable.
    let mg = all(&c, &query("mg-mg4"));
    let b001: Vec<_> = mg.iter().filter(|s| s.identifier == "B001").collect();
    assert!(b001.len() >= 2 && b001.iter().all(|s| s.blocked.is_none()));
    // A value millions of bytes into the reply cannot be read.
    let slug: String = db.query_row("SELECT v.slug FROM quality_flag f JOIN vehicle_signal vs ON vs.signal_id=f.signal_id JOIN vehicle v ON v.id=vs.vehicle_id WHERE f.rule='IMPOSSIBLE_POSITION' AND v.scope='model' AND v.variant_of IS NULL LIMIT 1", [], |r| r.get(0)).unwrap();
    let blocked: Vec<_> = all(&c, &query(&slug)).into_iter().filter(|s| s.blocked.is_some()).collect();
    assert!(!blocked.is_empty());
    assert!(blocked.iter().all(
        |s| s.blocked == Some(Blocked::DefinitionError) && s.flags.iter().any(|f| f.rule == "IMPOSSIBLE_POSITION")
    ));
    // K-line requests are shown, not polled.
    let slug: String = db.query_row("SELECT v.slug FROM vehicle v JOIN vehicle_signal vs ON vs.vehicle_id=v.id JOIN signal s ON s.id=vs.signal_id JOIN command c ON c.id=s.command_id JOIN ecu_address a ON a.id=c.address_id WHERE a.transport='kwp2000' AND v.scope='model' LIMIT 1", [], |r| r.get(0)).unwrap();
    let kline = all(&c, &SignalQuery { include_shared: true, ..query(&slug) });
    assert!(kline.iter().any(|s| s.transport == "kwp2000" && s.blocked == Some(Blocked::Transport)));
}

#[test]
fn a_catalogue_with_another_format_is_refused() {
    let p = std::env::temp_dir().join(format!("lkdiag # test? {}.sqlite", std::process::id()));
    let db = rusqlite::Connection::open(&p).unwrap();
    db.execute_batch(
        "CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT); INSERT INTO meta VALUES('schema_version','2')",
    )
    .unwrap();
    drop(db);
    let e = Catalogue::open(&p).err().unwrap();
    std::fs::remove_file(&p).unwrap();
    assert!(matches!(&e, CatalogueError::Version { found } if found == "2"), "{e}");
    assert!(matches!(Catalogue::open(&p), Err(CatalogueError::Missing(_))));
}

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
                    ..query("renault-captur")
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

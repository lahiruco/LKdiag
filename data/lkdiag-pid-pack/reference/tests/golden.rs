use lkdiag_pid_reference::*;
use rusqlite::Connection;
use std::{collections::HashMap, fs, path::PathBuf};

fn pack(p: &str) -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join(p) }
fn hex(s: &str) -> Vec<u8> { (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect() }

type Row = (DecodeSpec, HashMap<i64, String>);
fn catalogue() -> HashMap<String, Row> {
    let db = Connection::open(pack("db/pid_catalogue.sqlite")).unwrap();
    let mut out: HashMap<String, Row> = HashMap::new();
    let mut by_id: HashMap<i64, String> = HashMap::new();
    // Source definitions on purpose, without signal_override: the recorded values were made with them.
    let mut st = db.prepare("SELECT id,uid,bit_offset,bit_length,is_signed,is_little_endian,mul,div,add_,min_value,max_value,null_min,null_max FROM signal").unwrap();
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, DecodeSpec {
        bit_offset: r.get::<_, i64>(2)? as usize, bit_length: r.get::<_, i64>(3)? as usize, signed: r.get(4)?, little_endian: r.get(5)?,
        mul: r.get(6)?, div: r.get(7)?, add: r.get(8)?, min: r.get(9)?, max: r.get(10)?, null_min: r.get(11)?, null_max: r.get(12)? }))).unwrap();
    for r in rows { let (id, uid, s) = r.unwrap(); by_id.insert(id, uid.clone()); out.insert(uid, (s, HashMap::new())); }
    let mut st = db.prepare("SELECT signal_id,raw,token FROM enum_value").unwrap();
    for r in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?))).unwrap() {
        let (id, raw, t) = r.unwrap(); out.get_mut(&by_id[&id]).unwrap().1.insert(raw, t);
    }
    out
}

#[test]
fn recorded_replies_decode_to_the_recorded_values() {
    let cat = catalogue();
    let (mut checked, mut failed, mut no_frame) = (0u32, Vec::new(), 0u32);
    for line in fs::read_to_string(pack("tests/golden_vectors.jsonl")).unwrap().lines() {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        let id_len = if v["transport"] == "can29" { 8 } else { 3 };
        let frames: Vec<(u32, Vec<u8>)> = v["reply"].as_str().unwrap().lines().filter_map(|l| {
            let l: String = l.chars().filter(|c| !c.is_whitespace()).collect();
            let ok = l.len() > id_len && l.chars().all(|c| c.is_ascii_hexdigit());
            ok.then(|| (u32::from_str_radix(&l[..id_len], 16).unwrap(), hex(&l[id_len..])))
        }).collect();
        let service = u8::from_str_radix(v["service"].as_str().unwrap(), 16).unwrap();
        let all = replies(&frames, !v["ext"].is_null(), service, &hex(v["identifier"].as_str().unwrap()));
        let datas: Vec<&Vec<u8>> = all.iter().filter_map(|r| match r { Reply::Positive { data, .. } => Some(data), _ => None }).collect();
        if datas.is_empty() { no_frame += 1; println!("no usable frame: {} {}", v["vehicle"], v["reply"]); continue; }
        for (uid, want) in v["expected"].as_object().unwrap() {
            let (spec, tokens) = &cat[uid];
            // Several modules may answer one request; the recording does not say which one was used.
            let hit = datas.iter().any(|d| match decode(spec, d) {
                Ok(Decoded::NoData { .. }) => want.is_null(),
                Ok(Decoded::Value { raw, value, .. }) => match want {
                    serde_json::Value::Number(n) => { let w = n.as_f64().unwrap(); let c = clamp(value, spec.min, spec.max); (c - w).abs() <= 1e-3f64.max(w.abs() * 1e-4) }
                    serde_json::Value::String(s) => tokens.get(&raw) == Some(s),
                    _ => false,
                },
                Err(_) => false,
            });
            checked += 1;
            if !hit { failed.push(format!("{} {} {} want {} from {}", v["vehicle"], v["identifier"], uid, want, v["reply"].as_str().unwrap().replace('\n', " / "))); }
        }
    }
    println!("checked {checked}, failed {}, replies without a usable frame {no_frame}", failed.len());
    for f in failed.iter().take(12) { println!("{}", &f[..f.len().min(200)]); }
    assert!(checked > 50_000);
    assert!(failed.is_empty(), "{} of {checked} failed", failed.len());
    assert_eq!(no_frame, 2, "two recordings have missing frames and must be rejected, not guessed");
}

#[test]
fn standard_formulas_match_the_published_standard() {
    let s = |o, l, sg, m, d, a| DecodeSpec { bit_offset: o, bit_length: l, signed: sg, little_endian: false, mul: m, div: d, add: a, min: None, max: None, null_min: None, null_max: None };
    for (spec, data, want) in [
        (s(0, 16, false, 1., 4., 0.), "1AF8", 1726.0),       // 0C engine speed
        (s(0, 8, false, 1., 1., -40.), "7B", 83.0),          // 05 coolant
        (s(0, 8, false, 1., 2., -64.), "98", 12.0),          // 0E timing advance
        (s(0, 16, false, 1., 100., 0.), "01F4", 5.0),        // 10 air flow
        (s(0, 16, false, 1., 1000., 0.), "3390", 13.2),      // 42 module voltage
        (s(0, 16, false, 1., 128., -210.), "6900", 0.0),     // 5D injection timing, WITH the override
        (s(0, 16, true, 1., 4000., 0.), "FF38", -0.05),      // 32 evap pressure, negative
    ] {
        match decode(&spec, &hex(data)).unwrap() { Decoded::Value { value, .. } => assert!((value - want).abs() < 1e-9, "{data}: {value} != {want}"), d => panic!("{d:?}") }
    }
}

#[test]
fn edge_cases() {
    let le = DecodeSpec { bit_offset: 8, bit_length: 16, signed: false, little_endian: true, mul: 1., div: 1., add: 0., min: Some(0.), max: Some(100.), null_min: None, null_max: None };
    assert_eq!(decode(&le, &[0xFF, 0x34, 0x12]), Ok(Decoded::Value { raw: 0x1234, value: 4660., in_range: false }));
    assert_eq!(decode(&le, &[0xFF, 0x34]), Err(DecodeError::ShortReply { need_bytes: 3, have_bytes: 2 }));
    let f = vec![(0x7E8, vec![0x03, 0x7F, 0x22, 0x78, 0, 0, 0, 0]), (0x7E8, vec![0x04, 0x62, 0x2A, 0x0C, 0x64, 0, 0, 0])];
    assert_eq!(replies(&f, false, 0x22, &[0x2A, 0x0C]), vec![Reply::Negative { from: 0x7E8, nrc: 0x78 }, Reply::Positive { from: 0x7E8, data: vec![0x64] }]);
    let lost = vec![(0x7E8, vec![0x10, 0x0A, 0x62, 0x10, 0x01, 1, 2, 3]), (0x7E8, vec![0x22, 4, 5, 6, 7, 8, 9, 10])];
    assert!(replies(&lost, false, 0x22, &[0x10, 0x01]).is_empty());
    let gap = YearFilter { to: Some(2020), from: Some(2026), years: vec![2024] };
    assert_eq!([2019, 2022, 2024, 2026].map(|y| gap.matches(y)), [true, false, true, true]);
    assert!(is_read_only(&[0x22, 0x2A, 0x0C]) && is_read_only(&[0x10, 0x03]));
    for bad in [&[0x2E, 0, 0, 1][..], &[0x2F, 0, 0, 3], &[0x31, 1, 2, 3], &[0x11, 1], &[0x27, 1], &[0x10, 0x02], &[0x14, 255, 255, 255], &[0x04]] { assert!(!is_read_only(bad)); }
}

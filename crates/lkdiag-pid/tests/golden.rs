//! Decodes the pack's recorded replies. Uses the source definitions, without corrections:
//! the recorded values were made with them.
mod common;
use lkdiag_pid::{
    decode::{DecodeSpec, Decoded, clamp, decode},
    engine::isotp::{Reply, replies},
};
use std::{collections::HashMap, fs};

fn hex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
}

fn source_definitions() -> HashMap<String, (DecodeSpec, HashMap<i64, String>)> {
    let db = common::raw();
    let mut by_id = HashMap::new();
    let mut st = db
        .prepare("SELECT id,uid,bit_offset,bit_length,is_signed,is_little_endian,mul,div,add_,min_value,max_value,null_min,null_max FROM signal")
        .unwrap();
    let rows = st.query_map([], |r| {
        let spec = DecodeSpec {
            bit_offset: r.get(2)?,
            bit_length: r.get(3)?,
            signed: r.get(4)?,
            little_endian: r.get(5)?,
            mul: r.get(6)?,
            div: r.get(7)?,
            add: r.get(8)?,
            min: r.get(9)?,
            max: r.get(10)?,
            null_min: r.get(11)?,
            null_max: r.get(12)?,
        };
        Ok((r.get::<_, i64>(0)?, (r.get::<_, String>(1)?, spec, HashMap::new())))
    });
    for r in rows.unwrap() {
        let (id, v) = r.unwrap();
        by_id.insert(id, v);
    }
    let mut st = db.prepare("SELECT signal_id,raw,token FROM enum_value").unwrap();
    for r in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get(1)?, r.get(2)?))).unwrap() {
        let (id, raw, token) = r.unwrap();
        by_id.get_mut(&id).unwrap().2.insert(raw, token);
    }
    by_id.into_values().map(|(uid, spec, tokens)| (uid, (spec, tokens))).collect()
}

#[test]
fn recorded_replies_decode_to_the_recorded_values() {
    let defs = source_definitions();
    let (mut checked, mut wrong, mut rejected) = (0u32, Vec::new(), 0u32);
    for line in fs::read_to_string(common::pack("tests/golden_vectors.jsonl")).unwrap().lines() {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        let id_len = if v["transport"] == "can29" { 8 } else { 3 };
        let frames: Vec<(u32, Vec<u8>)> = v["reply"]
            .as_str()
            .unwrap()
            .lines()
            .map(|l| l.chars().filter(|c| !c.is_whitespace()).collect::<String>())
            .filter(|l| l.len() > id_len && l.chars().all(|c| c.is_ascii_hexdigit()))
            .map(|l| (u32::from_str_radix(&l[..id_len], 16).unwrap(), hex(&l[id_len..])))
            .collect();
        let service = u8::from_str_radix(v["service"].as_str().unwrap(), 16).unwrap();
        let answers: Vec<Vec<u8>> =
            replies(&frames, !v["ext"].is_null(), service, &hex(v["identifier"].as_str().unwrap()))
                .into_iter()
                .filter_map(|r| match r {
                    Reply::Positive { data, .. } => Some(data),
                    Reply::Negative { .. } => None,
                })
                .collect();
        if answers.is_empty() {
            rejected += 1;
            continue;
        }
        for (uid, want) in v["expected"].as_object().unwrap() {
            let (spec, tokens) = &defs[uid];
            // Several modules may answer one request; the recording does not say which one was used.
            let hit = answers.iter().any(|d| match decode(spec, d) {
                Ok(Decoded::NoData { .. }) => want.is_null(),
                Ok(Decoded::Value { raw, value, .. }) => match want {
                    serde_json::Value::Number(n) => {
                        let w = n.as_f64().unwrap();
                        (clamp(value, spec.min, spec.max) - w).abs() <= 1e-3f64.max(w.abs() * 1e-4)
                    }
                    serde_json::Value::String(s) => tokens.get(&raw) == Some(s),
                    _ => false,
                },
                Err(_) => false,
            });
            checked += 1;
            if !hit {
                wrong.push(format!("{} {} {uid} want {want}", v["vehicle"], v["identifier"]));
            }
        }
    }
    println!("checked {checked}, wrong {}, replies rejected {rejected}", wrong.len());
    assert!(wrong.is_empty(), "{:#?}", &wrong[..wrong.len().min(12)]);
    assert!(checked >= 73_110);
    assert_eq!(rejected, 2, "two recordings have missing frames and must be rejected, not guessed");
}

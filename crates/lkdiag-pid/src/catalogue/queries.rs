use super::*;
use crate::{
    decode::{DecodeSpec, Labels},
    engine::{Address, Bus},
};
use rusqlite::{OptionalExtension, Row, ToSql, named_params, params_from_iter};
use std::collections::HashMap;

const MAX_PAGE: u32 = 500;

impl Catalogue {
    pub fn info(&self) -> Result<CatalogueInfo> {
        Ok(self.db.query_row(
            "SELECT (SELECT value FROM meta WHERE key='catalogue_version'), snapshot_date, name, url, licence, attribution,
                    (SELECT count(*) FROM make),
                    (SELECT count(*) FROM vehicle WHERE scope='model' AND has_signals=1 AND variant_of IS NULL),
                    (SELECT count(*) FROM signal), (SELECT count(*) FROM j1939_spn)
             FROM data_source ORDER BY id LIMIT 1",
            [],
            |r| {
                Ok(CatalogueInfo {
                    catalogue_version: r.get(0)?,
                    schema_version: SCHEMA_VERSION,
                    snapshot_date: r.get(1)?,
                    source_name: r.get(2)?,
                    source_url: r.get(3)?,
                    licence: r.get(4)?,
                    attribution: r.get(5)?,
                    makes: r.get(6)?,
                    models_with_data: r.get(7)?,
                    signals: r.get(8)?,
                    heavy_duty: r.get(9)?,
                })
            },
        )?)
    }

    pub fn list_makes(&self) -> Result<Vec<Make>> {
        let mut st = self.db.prepare_cached(
            "SELECT m.slug, m.name,
                    count(*) FILTER (WHERE v.scope='model' AND v.variant_of IS NULL),
                    count(*) FILTER (WHERE v.scope='model' AND v.variant_of IS NULL AND v.has_signals=1),
                    count(*) FILTER (WHERE v.scope='make_shared' AND v.has_signals=1) > 0
             FROM make m JOIN vehicle v ON v.make_id=m.id GROUP BY m.id ORDER BY m.name COLLATE NOCASE",
        )?;
        let rows = st.query_map([], |r| {
            Ok(Make {
                slug: r.get(0)?,
                name: r.get(1)?,
                models: r.get(2)?,
                models_with_data: r.get(3)?,
                has_shared_list: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The models of one make. Year-specific lists are not listed; `resolve_vehicle` picks them by year.
    pub fn list_vehicles(&self, make: &str) -> Result<Vec<Vehicle>> {
        let mut st = self.db.prepare_cached(
            "SELECT v.slug, v.name, v.has_signals,
                    EXISTS(SELECT 1 FROM vehicle s WHERE s.make_id=v.make_id AND s.scope='make_shared' AND s.has_signals=1),
                    (SELECT count(*) FROM vehicle_signal vs WHERE vs.vehicle_id=v.id),
                    (SELECT count(*) FROM vehicle_signal vs WHERE vs.vehicle_id=v.id AND vs.status='confirmed')
             FROM vehicle v JOIN make m ON m.id=v.make_id
             WHERE m.slug=?1 AND v.scope='model' AND v.variant_of IS NULL ORDER BY v.name COLLATE NOCASE",
        )?;
        let rows = st.query_map([make], |r| {
            let (own, shared): (bool, bool) = (r.get(2)?, r.get(3)?);
            Ok(Vehicle {
                slug: r.get(0)?,
                name: r.get(1)?,
                state: match (own, shared) {
                    (true, _) => VehicleState::OwnList,
                    (false, true) => VehicleState::SharedOnly,
                    (false, false) => VehicleState::NoData,
                },
                signals: r.get(4)?,
                confirmed: r.get(5)?,
                has_shared_list: shared,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The lists that apply to a vehicle, in order: standard, model (or its year variant), shared (only on request).
    pub fn resolve_vehicle(
        &self,
        slug: Option<&str>,
        year: Option<i32>,
        include_shared: bool,
    ) -> Result<Vec<ResolvedList>> {
        let list = |role, year_variant| {
            move |r: &Row| {
                Ok(ResolvedList { vehicle_id: r.get(0)?, role, slug: r.get(1)?, name: r.get(2)?, year_variant })
            }
        };
        let mut out: Vec<ResolvedList> = Vec::new();
        let mut st = self.db.prepare_cached("SELECT id, slug, name FROM vehicle WHERE scope='standard'")?;
        for l in st.query_map([], list(ListRole::Standard, false))? {
            out.push(l?);
        }
        let Some(slug) = slug else { return Ok(out) };
        let (id, make_id, has_signals): (i64, i64, bool) = self
            .db
            .query_row(
                "SELECT id, make_id, has_signals FROM vehicle WHERE slug=?1 AND scope='model' AND variant_of IS NULL",
                [slug],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
            .ok_or_else(|| CatalogueError::UnknownVehicle(slug.to_owned()))?;
        let variant = match year {
            Some(y) => self
                .db
                .query_row(
                    "SELECT id, slug, name FROM vehicle WHERE variant_of=?1 AND has_signals=1
                       AND (variant_from IS NULL OR variant_from<=?2) AND (variant_to IS NULL OR variant_to>=?2)",
                    (id, y),
                    list(ListRole::Model, true),
                )
                .optional()?,
            None => None,
        };
        if let Some(v) = variant {
            out.push(v);
        } else if has_signals {
            out.push(self.db.query_row(
                "SELECT id, slug, name FROM vehicle WHERE id=?1",
                [id],
                list(ListRole::Model, false),
            )?);
        }
        if include_shared {
            let mut st = self.db.prepare_cached(
                "SELECT id, slug, name FROM vehicle WHERE make_id=?1 AND scope='make_shared' AND has_signals=1",
            )?;
            for l in st.query_map([make_id], list(ListRole::MakeShared, false))? {
                out.push(l?);
            }
        }
        Ok(out)
    }

    /// One page of signals, ordered by status and then name. A signal that is in two lists appears once.
    pub fn list_signals(&self, q: &SignalQuery) -> Result<SignalPage> {
        let lists = self.resolve_vehicle(q.slug.as_deref(), q.year, q.include_shared)?;
        let (from, mut args) = candidates(&lists, q);
        let filters = args.len();
        args.push(Box::new(q.limit.unwrap_or(100).min(MAX_PAGE)));
        args.push(Box::new(q.offset));
        let n = args.len();
        // Sorts the short rows first and looks up the details of one page only.
        let sql = format!(
            "{from}, page AS (SELECT *, count(*) OVER () AS total FROM hit
                              ORDER BY status_rank, name COLLATE NOCASE, signal_id LIMIT ?{} OFFSET ?{n})
             SELECT s.id, s.uid, s.name, s.category, hit.ecu_label, a.tx_id, a.rx_id, a.ext_addr, a.transport,
                    c.service, c.identifier, c.session_in, s.kind, coalesce(o.unit_key, s.unit_key), u.symbol,
                    hit.list_rank, hit.status_rank, hit.confirmed_years, hit.suggested_metric, hit.poll_interval_s,
                    o.signal_id IS NOT NULL, hit.total
             FROM page hit JOIN signal s ON s.id=hit.signal_id JOIN command c ON c.id=s.command_id
             JOIN ecu_address a ON a.id=c.address_id LEFT JOIN signal_override o ON o.signal_id=s.id
             LEFT JOIN unit u ON u.key=coalesce(o.unit_key, s.unit_key)
             ORDER BY hit.status_rank, s.name COLLATE NOCASE, s.id",
            n - 1
        );
        let mut st = self.db.prepare_cached(&sql)?;
        let mut total = None;
        let rows = st.query_map(params_from_iter(args.iter()), |r| {
            total = Some(r.get(21)?);
            Ok((r.get::<_, i64>(0)?, summary(r, &lists)?))
        })?;
        let mut rows: Vec<(i64, SignalSummary)> = rows.collect::<rusqlite::Result<_>>()?;
        // A page past the end has no row to carry the total.
        let total = match total {
            Some(t) => t,
            None if q.offset == 0 => 0,
            None => self
                .db
                .prepare_cached(&format!("{from} SELECT count(*) FROM hit"))?
                .query_row(params_from_iter(args[..filters].iter()), |r| r.get(0))?,
        };
        let ids: Vec<i64> = rows.iter().map(|(id, _)| *id).collect();
        let mut flags = self.flags(&ids, &lists)?;
        for (id, s) in &mut rows {
            s.flags = flags.remove(id).unwrap_or_default();
            s.blocked = if s.transport == "kwp2000" {
                Some(Blocked::Transport)
            } else if !s.corrected && s.flags.iter().any(|f| f.severity == Severity::Error) {
                Some(Blocked::DefinitionError)
            } else {
                None
            };
        }
        Ok(SignalPage { total, items: rows.into_iter().map(|(_, s)| s).collect() })
    }

    /// Signals per system for the same vehicle and filters. The query's own category is ignored.
    pub fn list_categories(&self, q: &SignalQuery) -> Result<Vec<CategoryCount>> {
        let lists = self.resolve_vehicle(q.slug.as_deref(), q.year, q.include_shared)?;
        let (from, args) = candidates(&lists, &SignalQuery { category: None, ..q.clone() });
        let mut st = self.db.prepare_cached(&format!(
            "{from} SELECT s.category, count(*) FROM hit JOIN signal s ON s.id=hit.signal_id
             GROUP BY s.category ORDER BY count(*) DESC, s.category"
        ))?;
        let rows = st.query_map(params_from_iter(args.iter()), |r| {
            Ok(CategoryCount { category: r.get(0)?, signals: r.get(1)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn get_signal(&self, uid: &str) -> Result<SignalDetail> {
        let (id, mut d) = self
            .db
            .query_row(
                "SELECT s.id, s.uid, s.name, s.description, s.formula_text, o.formula_text, o.reason, o.evidence,
                        coalesce(o.min_value, s.min_value), coalesce(o.max_value, s.max_value),
                        u.key, u.symbol,
                        (SELECT f.upstream_url FROM vehicle_signal vs JOIN vehicle v ON v.id=vs.vehicle_id
                         JOIN source_file f ON f.id=v.source_file_id WHERE vs.signal_id=s.id
                         ORDER BY v.scope='make_shared', vs.id LIMIT 1)
                 FROM signal s LEFT JOIN signal_override o ON o.signal_id=s.id
                 LEFT JOIN unit u ON u.key=coalesce(o.unit_key, s.unit_key) WHERE s.uid=?1",
                [uid],
                |r| {
                    let correction = match r.get::<_, Option<String>>(5)? {
                        Some(formula) => Some(Correction { formula, reason: r.get(6)?, evidence: r.get(7)? }),
                        None => None,
                    };
                    let (unit, unit_known) = unit(r.get(10)?, r.get(11)?);
                    Ok((
                        r.get::<_, i64>(0)?,
                        SignalDetail {
                            uid: r.get(1)?,
                            name: r.get(2)?,
                            description: r.get(3)?,
                            source_formula: r.get(4)?,
                            correction,
                            declared_min: r.get(8)?,
                            declared_max: r.get(9)?,
                            unit,
                            unit_known,
                            labels: Vec::new(),
                            source_url: r.get(12)?,
                            flags: Vec::new(),
                        },
                    ))
                },
            )
            .optional()?
            .ok_or(CatalogueError::UnknownSignal)?;
        d.labels = match self.definition(uid)?.labels {
            Labels::None => Vec::new(),
            Labels::Pair(zero, one) => vec![EnumLabel { raw: 0, label: zero }, EnumLabel { raw: 1, label: one }],
            Labels::Map(m) => m.into_iter().map(|(raw, label)| EnumLabel { raw, label }).collect(),
        };
        d.flags = self.flags(&[id], &[])?.remove(&id).unwrap_or_default();
        Ok(d)
    }

    /// The decoding rule of one signal, with `signal_override` applied.
    pub fn definition(&self, uid: &str) -> Result<Definition> {
        let (id, kind, spec, pair) = self
            .db
            .prepare_cached(
                "SELECT s.id, s.kind, s.bit_offset, s.bit_length, s.is_signed, s.is_little_endian,
                        coalesce(o.mul, s.mul), coalesce(o.div, s.div), coalesce(o.add_, s.add_),
                        coalesce(o.min_value, s.min_value), coalesce(o.max_value, s.max_value),
                        s.null_min, s.null_max, u.label0, u.label1
                 FROM signal s LEFT JOIN signal_override o ON o.signal_id=s.id
                 LEFT JOIN unit u ON u.key=coalesce(o.unit_key, s.unit_key) WHERE s.uid=?1",
            )?
            .query_row([uid], |r| {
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
                let pair: (Option<String>, Option<String>) = (r.get(13)?, r.get(14)?);
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, spec, pair))
            })
            .optional()?
            .ok_or(CatalogueError::UnknownSignal)?;
        let labels = match (kind.as_str(), pair) {
            ("enum", _) => {
                let mut st = self.db.prepare_cached("SELECT raw, label FROM enum_value WHERE signal_id=?1")?;
                let map = st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
                Labels::Map(map)
            }
            (_, (Some(zero), Some(one))) => Labels::Pair(zero, one),
            _ => Labels::None,
        };
        Ok(Definition { spec, labels })
    }

    /// Everything the request engine needs to read one signal.
    pub fn request(&self, uid: &str) -> Result<SignalRequest> {
        let hex = |t: Option<String>| t.map(|t| u32::from_str_radix(&t, 16)).transpose();
        let definition = self.definition(uid)?;
        let row: [Option<String>; 9] = self
            .db
            .prepare_cached(
                "SELECT a.transport, a.tx_id, a.rx_id, a.ext_addr, a.tester_addr, c.service, c.identifier, c.session_in,
                        CAST(c.force_flow_control AS TEXT)
                 FROM signal s JOIN command c ON c.id=s.command_id JOIN ecu_address a ON a.id=c.address_id
                 WHERE s.uid=?1",
            )?
            .query_row([uid], |r| {
                let mut row: [Option<String>; 9] = Default::default();
                for (i, cell) in row.iter_mut().enumerate() {
                    *cell = r.get(i)?;
                }
                Ok(row)
            })?;
        let [transport, tx, rx, ext, tester, service, identifier, session, flow] = row;
        let parse = || -> std::result::Result<Option<SignalRequest>, std::num::ParseIntError> {
            let bus = match transport.as_deref() {
                Some("can11") => Bus::Can11,
                Some("can29") => Bus::Can29,
                _ => return Ok(None),
            };
            let identifier = identifier.unwrap_or_default();
            let bytes = (0..identifier.len() / 2).map(|i| u8::from_str_radix(&identifier[2 * i..2 * i + 2], 16));
            Ok(Some(SignalRequest {
                to: Address {
                    bus,
                    tx: hex(tx)?.unwrap_or_default(),
                    rx: hex(rx)?,
                    ext: hex(ext)?.map(|b| b as u8),
                    tester: hex(tester)?.map(|b| b as u8),
                    force_flow_control: flow.as_deref() == Some("1"),
                },
                service: hex(service)?.unwrap_or_default() as u8,
                identifier: bytes.collect::<std::result::Result<_, _>>()?,
                session: hex(session)?.map(|b| b as u8),
                definition,
            }))
        };
        parse().ok().flatten().ok_or(CatalogueError::NoTransport)
    }

    /// Every module on CAN that the lists of this vehicle mention, the model's own first. Broadcast addresses are left out.
    pub fn modules(&self, slug: Option<&str>, year: Option<i32>, include_shared: bool) -> Result<Vec<KnownModule>> {
        let mut out: Vec<KnownModule> = Vec::new();
        let mut st = self.db.prepare_cached(
            "SELECT a.transport, a.tx_id, a.rx_id, a.ext_addr, a.tester_addr, max(vs.ecu_label), max(c.force_flow_control)
             FROM vehicle_signal vs CROSS JOIN signal s ON s.id=vs.signal_id CROSS JOIN command c ON c.id=s.command_id
             CROSS JOIN ecu_address a ON a.id=c.address_id
             WHERE vs.vehicle_id=?1 AND a.transport IN ('can11','can29')
               AND (?2 IS NULL OR vs.year_filter IS NULL OR year_match(vs.year_filter, ?2))
             GROUP BY a.id ORDER BY a.transport, a.tx_id, a.ext_addr, a.rx_id",
        )?;
        for list in self.resolve_vehicle(slug, year, include_shared)? {
            if list.role == ListRole::Standard {
                continue; // these are found by asking the car
            }
            let mut rows = st.query((list.vehicle_id, year))?;
            while let Some(r) = rows.next()? {
                let hex = |i: usize| -> rusqlite::Result<Option<u32>> {
                    let text: Option<String> = r.get(i)?;
                    Ok(text.and_then(|t| u32::from_str_radix(&t, 16).ok()))
                };
                let bus = if r.get_ref(0)?.as_str().map_err(rusqlite::Error::from)? == "can29" {
                    Bus::Can29
                } else {
                    Bus::Can11
                };
                let Some(tx) = hex(1)? else { continue };
                let to = Address {
                    ext: hex(3)?.map(|b| b as u8),
                    tester: hex(4)?.map(|b| b as u8),
                    force_flow_control: r.get(6)?,
                    ..Address::new(bus, tx, None)
                };
                if to.is_functional() {
                    continue;
                }
                let (reply, name): (_, Option<String>) = (hex(2)?, r.get(5)?);
                match out.iter_mut().find(|m| m.key() == to.module()) {
                    Some(m) => {
                        m.replies.extend(reply.filter(|rx| !m.replies.contains(rx)));
                        m.name = m.name.take().or(name);
                    }
                    None => out.push(KnownModule { to, replies: reply.into_iter().collect(), name, list: list.role }),
                }
            }
        }
        Ok(out)
    }

    /// Flags of these signals. Flags that belong to one vehicle count only when it is in `lists`.
    fn flags(&self, ids: &[i64], lists: &[ResolvedList]) -> Result<HashMap<i64, Vec<Flag>>> {
        let mut out: HashMap<i64, Vec<Flag>> = HashMap::new();
        let mut st = self.db.prepare_cached(
            "SELECT DISTINCT rule, severity, detail, vehicle_id FROM quality_flag WHERE signal_id=:id
             ORDER BY CASE severity WHEN 'error' THEN 0 WHEN 'warning' THEN 1 ELSE 2 END, rule",
        )?;
        for &id in ids {
            let mut rows = st.query(named_params! {":id": id})?;
            while let Some(r) = rows.next()? {
                let vehicle: Option<i64> = r.get(3)?;
                if vehicle.is_some_and(|v| !lists.iter().any(|l| l.vehicle_id == v)) {
                    continue;
                }
                let severity = match r.get_ref(1)?.as_str().map_err(rusqlite::Error::from)? {
                    "error" => Severity::Error,
                    "warning" => Severity::Warning,
                    _ => Severity::Info,
                };
                out.entry(id).or_default().push(Flag { rule: r.get(0)?, severity, detail: r.get(2)? });
            }
        }
        Ok(out)
    }
}

type Args = Vec<Box<dyn ToSql>>;

/// The CTE `hit`: every signal that the query matches, once, from its first list and with its best status.
/// CROSS JOIN fixes the join order in SQLite: start from the vehicle's few lists, not from all signals.
fn candidates(lists: &[ResolvedList], q: &SignalQuery) -> (String, Args) {
    let mut args: Args = vec![Box::new(q.year)];
    let arg = |args: &mut Args, v: Box<dyn ToSql>| {
        args.push(v);
        format!("?{}", args.len())
    };
    let values: Vec<String> = lists.iter().enumerate().map(|(rank, l)| format!("({},{rank})", l.vehicle_id)).collect();
    let mut wh = String::new();
    if let Some(c) = &q.category {
        let p = arg(&mut args, Box::new(c.clone()));
        wh += &format!(" AND s.category={p}");
    }
    for token in q.query.iter().flat_map(|t| t.split_whitespace()).filter(|t| t.chars().any(char::is_alphanumeric)) {
        // Quoted, so nothing the user types is read as a search operator.
        let fts = arg(&mut args, Box::new(format!("\"{}\"*", token.replace('"', "\"\""))));
        // The + stops SQLite from walking all text matches for every signal instead of looking the signal up.
        wh += &format!(" AND (+s.id IN (SELECT rowid FROM signal_fts WHERE signal_fts MATCH {fts})");
        if token.len() >= 3 && token.chars().all(|c| c.is_ascii_hexdigit()) {
            let id = arg(&mut args, Box::new(format!("{}%", token.to_ascii_uppercase())));
            wh += &format!(" OR a.tx_id LIKE {id} OR a.rx_id LIKE {id}");
        }
        wh += ")";
    }
    if let Some(m) = q.module.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
        let p = arg(&mut args, Box::new(m.to_owned()));
        wh += &format!(
            " AND (a.tx_id={p} COLLATE NOCASE OR a.rx_id={p} COLLATE NOCASE OR vs.ecu_label={p} COLLATE NOCASE)"
        );
    }
    if let Some(uids) = &q.uids {
        let p = arg(&mut args, Box::new(serde_json::to_string(uids).unwrap_or_default()));
        wh += &format!(" AND s.uid IN (SELECT value FROM json_each({p}))");
    }
    let status = match q.status {
        None => "",
        Some(Status::Standard) => " WHERE status_rank=0",
        Some(Status::Confirmed) => " WHERE status_rank=1",
        Some(Status::Unconfirmed) => " WHERE status_rank=2",
    };
    let address = if wh.contains(" a.") || wh.contains("(a.") {
        " CROSS JOIN command c ON c.id=s.command_id CROSS JOIN ecu_address a ON a.id=c.address_id"
    } else {
        ""
    };
    // With min() in the select list, SQLite takes the other columns from the row that holds the minimum.
    let sql = format!(
        "WITH list(vehicle_id, list_rank) AS (VALUES {}),
         hit AS (SELECT * FROM (
            SELECT vs.signal_id, s.name, list.list_rank, vs.ecu_label, vs.confirmed_years, vs.suggested_metric, vs.poll_interval_s,
                   CASE WHEN vs.status='standard' THEN 0
                        WHEN vs.status='confirmed' AND NOT (?1 IS NOT NULL AND vs.debug_filter IS NOT NULL
                             AND year_match(vs.debug_filter, ?1)) THEN 1 ELSE 2 END AS status_rank,
                   min(list.list_rank * 10 + CASE vs.status WHEN 'unconfirmed' THEN 1 ELSE 0 END)
            FROM list CROSS JOIN vehicle_signal vs ON vs.vehicle_id=list.vehicle_id
            CROSS JOIN signal s ON s.id=vs.signal_id{address}
            WHERE vs.is_hidden=0 AND (?1 IS NULL OR vs.year_filter IS NULL OR year_match(vs.year_filter, ?1)){wh}
            GROUP BY vs.signal_id){status})",
        values.join(",")
    );
    (sql, args)
}

fn unit(key: Option<String>, symbol: Option<String>) -> (Option<String>, bool) {
    (symbol.filter(|s| !s.is_empty()), key.as_deref() != Some("unknown"))
}

fn summary(r: &Row, lists: &[ResolvedList]) -> rusqlite::Result<SignalSummary> {
    let (unit, unit_known) = unit(r.get(13)?, r.get(14)?);
    Ok(SignalSummary {
        uid: r.get(1)?,
        name: r.get(2)?,
        category: r.get(3)?,
        module: r.get(4)?,
        send_id: r.get(5)?,
        reply_id: r.get(6)?,
        ext_addr: r.get(7)?,
        transport: r.get(8)?,
        service: r.get(9)?,
        identifier: r.get(10)?,
        session: r.get(11)?,
        kind: match r.get_ref(12)?.as_str()? {
            "boolean" => SignalKind::Boolean,
            "enum" => SignalKind::Enum,
            _ => SignalKind::Number,
        },
        unit,
        unit_known,
        list: lists[r.get::<_, usize>(15)?].role,
        status: match r.get::<_, i64>(16)? {
            0 => Status::Standard,
            1 => Status::Confirmed,
            _ => Status::Unconfirmed,
        },
        confirmed_years: r.get(17)?,
        suggested_metric: r.get(18)?,
        poll_interval_s: r.get(19)?,
        corrected: r.get(20)?,
        blocked: None,
        flags: Vec::new(),
    })
}

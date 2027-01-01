//! CSV files (RFC 4180, UTF-8, decimal point) with a JSON file that explains them.
use super::{Result, Store, StoreError, time};
use rusqlite::{OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::HashMap,
    fs::File,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum CsvLayout {
    /// One row per sample.
    #[default]
    Long,
    /// One column per signal.
    Wide,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct CsvOptions {
    pub layout: CsvLayout,
    /// Wide layout only: repeat the last value until the next one. Off, because a repeated value is not a reading.
    pub fill_forward: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Exported {
    pub csv: String,
    pub json: String,
    #[ts(type = "number")]
    pub rows: u64,
}

struct Channel {
    id: i64,
    uid: String,
    name: String,
    module: String,
    send_id: String,
    reply_id: Option<String>,
    service: String,
    identifier: String,
    unit: String,
    status: String,
    definition: serde_json::Value,
}

/// Text that a spreadsheet would run as a formula gets a leading apostrophe. Numbers do not pass through here.
fn text(t: &str) -> Cow<'_, str> {
    if t.starts_with(['=', '+', '-', '@']) { format!("'{t}").into() } else { t.into() }
}

fn number(v: Option<f64>) -> String {
    v.map(|v| v.to_string()).unwrap_or_default()
}

impl Store {
    /// Writes `path` and, beside it, the same name with `.json`.
    pub fn export_csv(&self, log: i64, path: &Path, options: CsvOptions, attribution: &str) -> Result<Exported> {
        let about = self
            .db
            .query_row(
                "SELECT v.catalogue_slug, v.model_year, s.adapter, s.catalogue_version, s.started_at, s.ended_at, s.note
                 FROM log_session s LEFT JOIN user_vehicle v ON v.id=s.user_vehicle_id WHERE s.id=?1",
                [log],
                |r| {
                    Ok(serde_json::json!({
                        "vehicle": r.get::<_, Option<String>>(0)?,
                        "year": r.get::<_, Option<i32>>(1)?,
                        "adapter": r.get::<_, Option<String>>(2)?,
                        "catalogueVersion": r.get::<_, String>(3)?,
                        "startedAt": r.get::<_, String>(4)?,
                        "endedAt": r.get::<_, Option<String>>(5)?,
                        "note": r.get::<_, Option<String>>(6)?,
                    }))
                },
            )
            .optional()?
            .ok_or(StoreError::NoSuchLog)?;
        let start = about["startedAt"].as_str().and_then(time::parse).unwrap_or(0);
        let channels = self.log_channels(log)?;
        let mut out = csv::WriterBuilder::new()
            .terminator(csv::Terminator::CRLF)
            .from_writer(BufWriter::new(File::create(path)?));
        let rows = match options.layout {
            CsvLayout::Long => self.long(log, start, &channels, &mut out)?,
            CsvLayout::Wide => self.wide(log, start, &channels, options.fill_forward, &mut out)?,
        };
        out.into_inner().map_err(|e| std::io::Error::other(e.to_string()))?.flush()?;

        let json = path.with_extension("json");
        let signals: Vec<_> = channels
            .iter()
            .map(|c| {
                serde_json::json!({
                    "uid": c.uid, "name": c.name, "module": c.module, "sendId": c.send_id, "replyId": c.reply_id,
                    "status": c.status, "definition": c.definition,
                })
            })
            .collect();
        let mut sidecar = about;
        sidecar["signals"] = signals.into();
        sidecar["dataCredit"] = format!(
            "{attribution} Changes: files combined, addresses written in full, formulas and units written out, corrections added."
        )
        .into();
        std::fs::write(&json, serde_json::to_string_pretty(&sidecar)?)?;
        let show = |p: PathBuf| p.to_string_lossy().into_owned();
        Ok(Exported { csv: show(path.to_owned()), json: show(json), rows })
    }

    fn log_channels(&self, log: i64) -> Result<Vec<Channel>> {
        let mut st = self.db.prepare(
            "SELECT id, signal_uid, name, module, send_id, reply_id, service, identifier, unit, status, definition_json
             FROM log_channel WHERE session_id=?1 ORDER BY id",
        )?;
        let optional = |r: &Row, i| Ok::<_, rusqlite::Error>(r.get::<_, Option<String>>(i)?.unwrap_or_default());
        let rows = st.query_map([log], |r| {
            Ok(Channel {
                id: r.get(0)?,
                uid: r.get(1)?,
                name: r.get(2)?,
                module: optional(r, 3)?,
                send_id: r.get(4)?,
                reply_id: r.get(5)?,
                service: r.get(6)?,
                identifier: r.get(7)?,
                unit: optional(r, 8)?,
                status: r.get(9)?,
                definition: serde_json::from_str(r.get_ref(10)?.as_str()?).unwrap_or_default(),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn long(&self, log: i64, start: i64, channels: &[Channel], out: &mut csv::Writer<impl Write>) -> Result<u64> {
        out.write_record([
            "time_iso",
            "elapsed_ms",
            "signal_uid",
            "name",
            "module",
            "send_id",
            "service",
            "identifier",
            "raw",
            "value",
            "unit",
            "label",
            "status",
            "quality",
        ])?;
        let by_id: HashMap<i64, &Channel> = channels.iter().map(|c| (c.id, c)).collect();
        let mut count = 0;
        self.each_sample(log, |ch, t, value, label, quality, raw| {
            let c = by_id[&ch];
            out.write_record([
                &time::iso(start + t),
                &t.to_string(),
                &*text(&c.uid),
                &text(&c.name),
                &text(&c.module),
                &text(&c.send_id),
                &text(&c.service),
                &text(&c.identifier),
                raw.unwrap_or_default(),
                &number(value),
                &text(&c.unit),
                &text(label.unwrap_or_default()),
                &c.status,
                quality,
            ])?;
            count += 1;
            Ok(())
        })?;
        Ok(count)
    }

    fn wide(
        &self,
        log: i64,
        start: i64,
        channels: &[Channel],
        fill: bool,
        out: &mut csv::Writer<impl Write>,
    ) -> Result<u64> {
        let plain = |c: &Channel| if c.unit.is_empty() { c.name.clone() } else { format!("{} [{}]", c.name, c.unit) };
        let header = channels.iter().map(|c| {
            let same_name = channels.iter().filter(|o| o.name == c.name).count() > 1;
            let extra = format!("{} {} {}{}", c.module, c.send_id, c.service, c.identifier);
            if same_name { format!("{} ({})", plain(c), extra.trim()) } else { plain(c) }
        });
        let header: Vec<String> = ["time_iso".into(), "elapsed_s".into()].into_iter().chain(header).collect();
        out.write_record(header.iter().map(|h| text(h).into_owned()))?;
        let column: HashMap<i64, usize> = channels.iter().enumerate().map(|(i, c)| (c.id, i)).collect();
        let (mut cells, mut row_time, mut rows) = (vec![String::new(); channels.len()], None::<i64>, 0);
        let mut put = |t: i64, cells: &[String]| {
            rows += 1;
            let time = [time::iso(start + t), format!("{}.{:03}", t / 1000, t % 1000)];
            out.write_record(time.iter().chain(cells))
        };
        self.each_sample(log, |ch, t, value, label, _, _| {
            if row_time != Some(t) {
                if let Some(done) = row_time {
                    put(done, &cells)?;
                }
                if !fill {
                    cells.iter_mut().for_each(String::clear);
                }
                row_time = Some(t);
            }
            // A failed reading clears the cell also when filling forward.
            cells[column[&ch]] = match label {
                Some(l) => text(l).into_owned(),
                None => number(value),
            };
            Ok(())
        })?;
        if let Some(last) = row_time {
            put(last, &cells)?;
        }
        Ok(rows)
    }

    /// Every sample of a log in time order: channel, time, value, label, quality, raw.
    fn each_sample(
        &self,
        log: i64,
        mut f: impl FnMut(i64, i64, Option<f64>, Option<&str>, &str, Option<&str>) -> Result<()>,
    ) -> Result<()> {
        let mut st = self.db.prepare(
            "SELECT x.channel_id, x.t_ms, x.value, x.label, x.quality, x.raw FROM log_sample x
             JOIN log_channel c ON c.id=x.channel_id WHERE c.session_id=?1 ORDER BY x.t_ms, x.channel_id",
        )?;
        let mut rows = st.query([log])?;
        while let Some(r) = rows.next()? {
            let cell = |i| r.get_ref(i).and_then(|c| Ok(c.as_str_or_null()?)).map_err(super::StoreError::from);
            f(r.get(0)?, r.get(1)?, r.get(2)?, cell(3)?, cell(4)?.unwrap_or_default(), cell(5)?)?;
        }
        Ok(())
    }
}

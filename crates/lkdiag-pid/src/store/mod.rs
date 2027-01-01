//! The user's own database: vehicles, watchlists and logs. Separate from the catalogue.
mod csv_export;
mod log;
pub mod time;

pub use csv_export::{CsvLayout, CsvOptions, Exported};
pub use log::{LogStart, LogStatus, LogWriter};

use crate::engine::{Bus, ModuleKey};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, path::Path, time::Duration};
use ts_rs::TS;

const SCHEMA: &str = include_str!("../../../../data/lkdiag-pid-pack/db/user_schema.sql");
const VERSION: i64 = 1;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("LKdiag's own data could not be read or saved: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("This data was saved by a newer LKdiag (format {0}). Update LKdiag.")]
    Newer(i64),
    #[error("The file could not be written: {0}")]
    File(#[from] std::io::Error),
    #[error("The file could not be written: {0}")]
    Csv(#[from] csv::Error),
    #[error("The file could not be written: {0}")]
    Json(#[from] serde_json::Error),
    #[error("This log does not exist any more.")]
    NoSuchLog,
}

impl StoreError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Db(_) => "store",
            Self::Newer(_) => "store_version",
            Self::File(_) | Self::Csv(_) | Self::Json(_) => "file",
            Self::NoSuchLog => "no_such_log",
        }
    }
}

pub type Result<T> = std::result::Result<T, StoreError>;

pub struct Store {
    db: Connection,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct WatchItem {
    pub uid: String,
    /// Name and identifier when it was saved, to find a successor if the definition changes.
    pub name: String,
    pub identifier: String,
    /// "row", "gauge" or "graph".
    pub widget: String,
    /// Limits the user has set. LKdiag never sets any.
    pub low: Option<f64>,
    pub high: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Watchlist {
    #[ts(type = "number")]
    pub id: i64,
    pub name: String,
    pub slug: Option<String>,
    pub items: Vec<WatchItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct LogInfo {
    #[ts(type = "number")]
    pub id: i64,
    pub slug: Option<String>,
    pub year: Option<i32>,
    pub adapter: Option<String>,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub note: Option<String>,
    pub channels: u32,
    #[ts(type = "number")]
    pub samples: u64,
}

fn connect(path: &Path) -> Result<Connection> {
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL;")?;
    Ok(db)
}

impl Store {
    /// Opens or creates the database, and closes logs that a crash left open.
    pub fn open(path: &Path) -> Result<Self> {
        let mut db = connect(path)?;
        match db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? {
            0 => {
                // The journal mode cannot change inside a transaction.
                db.execute_batch("PRAGMA journal_mode=WAL;")?;
                let tables: String =
                    SCHEMA.lines().filter(|l| !l.starts_with("PRAGMA")).map(|l| format!("{l}\n")).collect();
                let t = db.transaction()?;
                t.execute_batch(&tables)?;
                t.pragma_update(None, "user_version", VERSION)?;
                t.commit()?;
            }
            VERSION => {}
            newer => return Err(StoreError::Newer(newer)),
        }
        let store = Self { db };
        store.close_open_logs()?;
        Ok(store)
    }

    fn close_open_logs(&self) -> Result<()> {
        let mut st = self.db.prepare(
            "SELECT s.id, s.started_at, (SELECT max(t_ms) FROM log_sample x JOIN log_channel c ON c.id=x.channel_id
                                         WHERE c.session_id=s.id) FROM log_session s WHERE s.ended_at IS NULL",
        )?;
        let open: Vec<(i64, String, Option<i64>)> =
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        for (id, started, last) in open {
            let end = time::parse(&started).map(|s| time::iso(s + last.unwrap_or(0)));
            self.db.execute(
                "UPDATE log_session SET ended_at=?2, note='LKdiag closed during this log. It ends at the last saved value.'
                 WHERE id=?1",
                (id, end.unwrap_or(started)),
            )?;
        }
        Ok(())
    }

    /// The record for a model and year. Made on first use. Holds no VIN.
    pub fn vehicle(&self, slug: Option<&str>, year: Option<i32>) -> Result<i64> {
        let known = self
            .db
            .query_row(
                "SELECT id FROM user_vehicle WHERE catalogue_slug IS ?1 AND model_year IS ?2",
                (slug, year),
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = known {
            return Ok(id);
        }
        self.db.execute(
            "INSERT INTO user_vehicle(catalogue_slug, model_year, created_at) VALUES(?1,?2,?3)",
            (slug, year, time::now_iso()),
        )?;
        Ok(self.db.last_insert_rowid())
    }

    /// Reply IDs found earlier, for request IDs that had exactly one.
    pub fn learned(&self, vehicle: i64) -> Result<HashMap<ModuleKey, u32>> {
        let mut st = self.db.prepare(
            "SELECT transport, tx_id, ext_addr, min(rx_id) FROM learned_reply_id WHERE user_vehicle_id=?1
             GROUP BY 1,2,3 HAVING count(*)=1",
        )?;
        let rows = st.query_map([vehicle], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let (transport, tx, ext, rx) = row?;
            let bus = if transport == "can29" { Bus::Can29 } else { Bus::Can11 };
            let hex = |t: &str| u32::from_str_radix(t, 16).ok();
            if let (Some(tx), Some(rx)) = (hex(&tx), hex(&rx)) {
                out.insert((bus, tx, hex(&ext).map(|e| e as u8)), rx);
            }
        }
        Ok(out)
    }

    pub fn learn(&self, vehicle: i64, (bus, tx, ext): ModuleKey, rx: u32) -> Result<()> {
        let transport = if bus == Bus::Can29 { "can29" } else { "can11" };
        let ext = ext.map_or(String::new(), |e| format!("{e:02X}"));
        self.db.execute(
            "INSERT OR IGNORE INTO learned_reply_id VALUES(?1,?2,?3,?4,?5,?6)",
            (vehicle, transport, bus.id_text(tx), ext, bus.id_text(rx), time::now_iso()),
        )?;
        Ok(())
    }

    pub fn watchlists(&self) -> Result<Vec<Watchlist>> {
        let mut st =
            self.db.prepare("SELECT id, name, catalogue_slug FROM watchlist ORDER BY name COLLATE NOCASE, id")?;
        let mut items = self.db.prepare(
            "SELECT signal_uid, name, identifier, widget, low, high FROM watchlist_item WHERE watchlist_id=?1 ORDER BY position",
        )?;
        let lists =
            st.query_map([], |r| Ok(Watchlist { id: r.get(0)?, name: r.get(1)?, slug: r.get(2)?, items: vec![] }))?;
        lists
            .map(|l| {
                let mut l = l?;
                let rows = items.query_map([l.id], |r| {
                    Ok(WatchItem {
                        uid: r.get(0)?,
                        name: r.get(1)?,
                        identifier: r.get(2)?,
                        widget: r.get(3)?,
                        low: r.get(4)?,
                        high: r.get(5)?,
                    })
                })?;
                l.items = rows.collect::<rusqlite::Result<_>>()?;
                Ok(l)
            })
            .collect()
    }

    /// Saves a watchlist. With an `id` it replaces that list.
    pub fn save_watchlist(
        &mut self,
        id: Option<i64>,
        name: &str,
        slug: Option<&str>,
        items: &[WatchItem],
    ) -> Result<i64> {
        let t = self.db.transaction()?;
        let id = match id {
            Some(id) => {
                t.execute("UPDATE watchlist SET name=?2, catalogue_slug=?3 WHERE id=?1", (id, name, slug))?;
                t.execute("DELETE FROM watchlist_item WHERE watchlist_id=?1", [id])?;
                id
            }
            None => {
                t.execute(
                    "INSERT INTO watchlist(name, catalogue_slug, created_at) VALUES(?1,?2,?3)",
                    (name, slug, time::now_iso()),
                )?;
                t.last_insert_rowid()
            }
        };
        for (i, item) in items.iter().enumerate() {
            t.execute(
                "INSERT INTO watchlist_item VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                (id, &item.uid, &item.name, &item.identifier, i as i64, &item.widget, item.low, item.high),
            )?;
        }
        t.commit()?;
        Ok(id)
    }

    pub fn delete_watchlist(&self, id: i64) -> Result<()> {
        self.db.execute("DELETE FROM watchlist WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn logs(&self) -> Result<Vec<LogInfo>> {
        let mut st = self.db.prepare(
            "SELECT s.id, v.catalogue_slug, v.model_year, s.adapter, s.started_at, s.ended_at, s.note,
                    (SELECT count(*) FROM log_channel c WHERE c.session_id=s.id),
                    (SELECT count(*) FROM log_sample x JOIN log_channel c ON c.id=x.channel_id WHERE c.session_id=s.id)
             FROM log_session s LEFT JOIN user_vehicle v ON v.id=s.user_vehicle_id ORDER BY s.started_at DESC, s.id DESC",
        )?;
        let rows = st.query_map([], |r| {
            Ok(LogInfo {
                id: r.get(0)?,
                slug: r.get(1)?,
                year: r.get(2)?,
                adapter: r.get(3)?,
                started_at: r.get(4)?,
                ended_at: r.get(5)?,
                note: r.get(6)?,
                channels: r.get(7)?,
                samples: r.get::<_, i64>(8)? as u64,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn delete_log(&self, id: i64) -> Result<()> {
        self.db.execute("DELETE FROM log_session WHERE id=?1", [id])?;
        Ok(())
    }
}

-- LKdiag user data. Separate, writable database. Refers to signals by uid (a hash of the definition). Logs also store the full definition.
PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;
CREATE TABLE user_vehicle(id INTEGER PRIMARY KEY, nickname TEXT, catalogue_slug TEXT, model_year INTEGER, vin_last6 TEXT, created_at TEXT NOT NULL);
CREATE TABLE watchlist(id INTEGER PRIMARY KEY, name TEXT NOT NULL, catalogue_slug TEXT, created_at TEXT NOT NULL);
CREATE TABLE watchlist_item(watchlist_id INTEGER NOT NULL REFERENCES watchlist(id) ON DELETE CASCADE, signal_uid TEXT NOT NULL,
  name TEXT NOT NULL, identifier TEXT NOT NULL, position INTEGER NOT NULL, widget TEXT NOT NULL DEFAULT 'row' CHECK(widget IN('row','gauge','graph')), low REAL, high REAL,
  PRIMARY KEY(watchlist_id,signal_uid)) WITHOUT ROWID;
CREATE TABLE ecu_capability(user_vehicle_id INTEGER NOT NULL REFERENCES user_vehicle(id) ON DELETE CASCADE, signal_uid TEXT NOT NULL,
  result TEXT NOT NULL CHECK(result IN('answers','no_reply','refused')), nrc TEXT, checked_at TEXT NOT NULL,
  PRIMARY KEY(user_vehicle_id,signal_uid)) WITHOUT ROWID;
CREATE TABLE learned_reply_id(user_vehicle_id INTEGER NOT NULL REFERENCES user_vehicle(id) ON DELETE CASCADE, transport TEXT NOT NULL,
  tx_id TEXT NOT NULL, ext_addr TEXT NOT NULL DEFAULT '', rx_id TEXT NOT NULL, learned_at TEXT NOT NULL,
  PRIMARY KEY(user_vehicle_id,transport,tx_id,ext_addr,rx_id)) WITHOUT ROWID;
CREATE TABLE log_session(id INTEGER PRIMARY KEY, user_vehicle_id INTEGER REFERENCES user_vehicle(id), catalogue_version TEXT NOT NULL,
  adapter TEXT, started_at TEXT NOT NULL, ended_at TEXT, note TEXT);
CREATE TABLE log_channel(id INTEGER PRIMARY KEY, session_id INTEGER NOT NULL REFERENCES log_session(id) ON DELETE CASCADE,
  signal_uid TEXT NOT NULL, name TEXT NOT NULL, module TEXT, send_id TEXT NOT NULL, reply_id TEXT, service TEXT NOT NULL,
  identifier TEXT NOT NULL, unit TEXT, status TEXT NOT NULL, definition_json TEXT NOT NULL);
CREATE TABLE log_sample(channel_id INTEGER NOT NULL REFERENCES log_channel(id) ON DELETE CASCADE, t_ms INTEGER NOT NULL,
  value REAL, label TEXT, quality TEXT NOT NULL DEFAULT 'ok' CHECK(quality IN('ok','no_data','timeout','refused','short_reply')), raw TEXT,
  PRIMARY KEY(channel_id,t_ms)) WITHOUT ROWID;
CREATE TABLE user_definition(uid TEXT PRIMARY KEY, catalogue_slug TEXT, definition_json TEXT NOT NULL, note TEXT, created_at TEXT NOT NULL) WITHOUT ROWID;

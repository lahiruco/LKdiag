-- LKdiag PID catalogue, schema version 1. Read-only at runtime. User data lives in a separate database (user_schema.sql).
PRAGMA foreign_keys=ON;
CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;

CREATE TABLE data_source(
  id INTEGER PRIMARY KEY, key TEXT NOT NULL UNIQUE, name TEXT NOT NULL, url TEXT,
  licence TEXT NOT NULL, attribution TEXT NOT NULL, snapshot_date TEXT NOT NULL);

CREATE TABLE source_file(             -- one row per untouched original file in source/
  id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL REFERENCES data_source(id),
  path TEXT NOT NULL UNIQUE, upstream_url TEXT, upstream_commit TEXT, sha256 TEXT NOT NULL);

CREATE TABLE make(id INTEGER PRIMARY KEY, slug TEXT NOT NULL UNIQUE, name TEXT NOT NULL);

CREATE TABLE vehicle(
  id INTEGER PRIMARY KEY, make_id INTEGER REFERENCES make(id),
  slug TEXT NOT NULL UNIQUE, name TEXT NOT NULL,
  scope TEXT NOT NULL CHECK(scope IN('standard','model','make_shared','heavy_duty')),
  source_file_id INTEGER REFERENCES source_file(id),
  has_signals INTEGER NOT NULL CHECK(has_signals IN(0,1)),
  variant_of INTEGER REFERENCES vehicle(id),          -- set when this row is a year-specific list
  variant_from INTEGER, variant_to INTEGER);           -- model years it replaces the base list for
CREATE INDEX ix_vehicle_make ON vehicle(make_id, scope, name);

CREATE TABLE ecu_address(             -- how to reach one module
  id INTEGER PRIMARY KEY,
  transport TEXT NOT NULL CHECK(transport IN('can11','can29','kwp2000','j1939')),
  tx_id TEXT NOT NULL,                -- full CAN ID in hex; for kwp2000 the 3-byte header
  rx_id TEXT,                         -- NULL = the source gives no reply ID. Never fill this in silently.
  ext_addr TEXT,                      -- first data byte, hex (for example BMW)
  tester_addr TEXT, src_hdr TEXT NOT NULL, src_rax TEXT, src_pri TEXT, src_proto TEXT,
  kline_baud INTEGER, kline_init TEXT,
  UNIQUE(transport,tx_id,rx_id,ext_addr,tester_addr,src_proto));

CREATE TABLE command(                 -- one read request
  id INTEGER PRIMARY KEY, address_id INTEGER NOT NULL REFERENCES ecu_address(id),
  service TEXT NOT NULL CHECK(service IN('01','21','22')),
  identifier TEXT NOT NULL,           -- PID or DID, upper-case hex
  session_in TEXT, session_out TEXT,  -- diagnostic session needed before / after, hex
  force_flow_control INTEGER NOT NULL DEFAULT 0, timeout_hex TEXT,
  UNIQUE(address_id,service,identifier,session_in,session_out,force_flow_control,timeout_hex));
CREATE INDEX ix_command_ident ON command(identifier);

CREATE TABLE unit(
  key TEXT PRIMARY KEY, symbol TEXT NOT NULL, quantity TEXT,
  label0 TEXT, label1 TEXT, note TEXT) WITHOUT ROWID;

CREATE TABLE signal(                  -- one decoded value inside a reply; identical definitions are stored once
  id INTEGER PRIMARY KEY, uid TEXT NOT NULL UNIQUE,   -- stable content hash; use it for favourites and logs
  command_id INTEGER NOT NULL REFERENCES command(id),
  name TEXT NOT NULL, category TEXT NOT NULL, path TEXT NOT NULL, description TEXT,
  kind TEXT NOT NULL CHECK(kind IN('number','boolean','enum')),
  bit_offset INTEGER NOT NULL CHECK(bit_offset>=0),
  bit_length INTEGER NOT NULL CHECK(bit_length BETWEEN 1 AND 64),
  is_signed INTEGER NOT NULL, is_little_endian INTEGER NOT NULL,
  mul REAL NOT NULL, div REAL NOT NULL CHECK(div<>0), add_ REAL NOT NULL,
  min_value REAL, max_value REAL, null_min REAL, null_max REAL,
  unit_key TEXT REFERENCES unit(key), formula_text TEXT NOT NULL);
CREATE INDEX ix_signal_command ON signal(command_id);

CREATE TABLE enum_value(
  signal_id INTEGER NOT NULL REFERENCES signal(id), raw INTEGER NOT NULL,
  token TEXT NOT NULL, label TEXT NOT NULL, PRIMARY KEY(signal_id,raw)) WITHOUT ROWID;

CREATE TABLE vehicle_signal(          -- which vehicle offers which signal, and how sure we are
  id INTEGER PRIMARY KEY, vehicle_id INTEGER NOT NULL REFERENCES vehicle(id),
  signal_id INTEGER NOT NULL REFERENCES signal(id), source_signal_id TEXT NOT NULL,
  status TEXT NOT NULL CHECK(status IN('standard','confirmed','unconfirmed')),
  year_filter TEXT, debug_filter TEXT,                -- original JSON, or NULL
  confirmed_years TEXT, poll_interval_s REAL NOT NULL,
  ecu_label TEXT, suggested_metric TEXT, is_hidden INTEGER NOT NULL DEFAULT 0,
  source_pointer TEXT NOT NULL);                      -- JSON pointer into the original file
CREATE INDEX ix_vs_vehicle ON vehicle_signal(vehicle_id, status);
CREATE INDEX ix_vs_signal ON vehicle_signal(signal_id);

CREATE TABLE signal_override(         -- corrections; the source row is never edited
  signal_id INTEGER PRIMARY KEY REFERENCES signal(id),
  mul REAL, div REAL, add_ REAL, min_value REAL, max_value REAL, unit_key TEXT,   -- NULL = keep the source value
  formula_text TEXT NOT NULL,
  reason TEXT NOT NULL, evidence TEXT NOT NULL);

CREATE TABLE quality_flag(
  id INTEGER PRIMARY KEY, rule TEXT NOT NULL, severity TEXT NOT NULL CHECK(severity IN('error','warning','info')),
  signal_id INTEGER REFERENCES signal(id), vehicle_id INTEGER REFERENCES vehicle(id), detail TEXT NOT NULL);
CREATE INDEX ix_flag_signal ON quality_flag(signal_id);

-- Heavy duty. Created empty on purpose: this pack contains no J1939 definitions.
CREATE TABLE j1939_pgn(
  pgn INTEGER PRIMARY KEY CHECK(pgn BETWEEN 0 AND 262143), acronym TEXT, name TEXT NOT NULL,
  length_bytes INTEGER, rate_ms INTEGER, source_id INTEGER NOT NULL REFERENCES data_source(id));
CREATE TABLE j1939_spn(
  id INTEGER PRIMARY KEY, spn INTEGER NOT NULL, pgn INTEGER NOT NULL REFERENCES j1939_pgn(pgn),
  name TEXT NOT NULL, start_bit INTEGER NOT NULL, bit_length INTEGER NOT NULL,
  resolution REAL NOT NULL, offset_ REAL NOT NULL, unit_key TEXT REFERENCES unit(key),
  min_value REAL, max_value REAL, source_id INTEGER NOT NULL REFERENCES data_source(id),
  UNIQUE(spn,pgn,start_bit));

CREATE VIRTUAL TABLE signal_fts USING fts5(name, path, identifier, content='', tokenize='unicode61 remove_diacritics 2');

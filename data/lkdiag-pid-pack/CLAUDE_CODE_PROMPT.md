# LKdiag: integrate the PID catalogue and live data

You are a senior Rust and React/TypeScript engineer with automotive diagnostics experience. Integrate the data pack in `data/lkdiag-pid-pack/` into LKdiag, a macOS diagnostic app with a Rust backend and a React/TypeScript frontend. Passenger cars come first. Heavy-duty vehicles come later, so leave a clean place for them and do not build them now.

Work in the phases below, in order. Stop after Phase 0 and wait for my answer. After every later phase, run its acceptance checks, show me the results, commit, and continue.

---

## 1. Rules that override everything else

1. **LKdiag's existing architecture wins.** Whoever wrote this prompt has not seen the LKdiag code. File paths, type names and libraries below are proposals. Where LKdiag already has a module, pattern, database, state library, chart library, error type or design token that does the job, use it and tell me what you mapped to what.
2. **Never invent data.** No made-up PIDs, DIDs, SPNs, reply IDs, units, limits, warning thresholds or vehicle compatibility. If the pack does not say it, the app shows that it is unknown.
3. **Never edit source data.** `source/` and the `signal` table keep the original values. Corrections live only in `signal_override`, each with a reason and evidence.
4. **The PID engine only reads.** It may send services 01, 02, 09, 21, 22, tester present (3E) and the session changes allowed in section 6.5. It must be impossible to send 04, 11, 14, 27, 28, 2E, 2F, 31, 34–37 or 85 through this path. Enforce this in the lowest layer of the engine, not in the UI. Existing LKdiag features that clear codes keep their own path.
5. **Show uncertainty.** Every value carries its status (`standard`, `confirmed`, `unconfirmed`) and its quality flags all the way to the screen and the CSV file.
6. **Do not break existing features.** Run the existing tests before you start and after each phase.
7. Do not add a dependency without naming it, its licence and why the existing stack cannot do the job.

---

## 2. What is in the pack

| Path | Content |
| --- | --- |
| `db/pid_catalogue.sqlite` | The ready-to-use, read-only catalogue (48 MB) |
| `db/schema.sql`, `db/user_schema.sql` | Schemas of the catalogue and of the separate, writable user database |
| `source/` | 704 original files, unchanged, and `index.json` |
| `manifest.json` | Exact row counts for the acceptance checks |
| `audit/AUDIT.md`, `audit/quality_flags.csv` | What is wrong, missing or doubtful, row by row |
| `tests/golden_vectors.jsonl` | 39,229 recorded replies from real cars with 73,124 expected values |
| `reference/` | A dependency-free Rust decoder that passes those tests |
| `tools/build_catalogue.py` | Rebuilds the database from `source/`; `--check` compares it with the manifest |

Read `audit/AUDIT.md`, `db/schema.sql` and `reference/src/lib.rs` in full before you design anything.

### 2.1 Facts you must design for

| Fact | Consequence |
| --- | --- |
| 637 models from 55 makes have their own list; 62 makes also have a shared list; 170 models have no data | Three clearly different states in the vehicle picker |
| 296,867 vehicle–signal links, 27,296 distinct signals, 11,060 distinct requests | Query the database; never load it all into React |
| The largest model list has 1,497 signals from 969 requests; the largest shared list has 3,293 | Virtualised list, server-side search and paging |
| Only 94,317 of 205,750 model-specific entries (46%) are `confirmed` | Status is visible everywhere, and a "Confirmed only" filter exists |
| `confirmed` means a real car of that model and year answered the request | It does not prove the formula. Say so in the UI help text |
| Requests: 219 service 01, 521 service 21, 10,320 service 22 | One request often carries many signals. Poll requests, not signals |
| Addresses: 9,117 requests on 11-bit CAN, 1,941 on 29-bit CAN, 2 on K-line | Support 11-bit and 29-bit now. Show K-line entries as "not supported yet" |
| 895 requests use an extended address (BMW and others) | The first data byte is the module address, in requests, replies and flow control |
| 1,245 requests have no reply ID in the source (`rx_id` is NULL) | See 6.3. Never fill it in silently |
| 302 requests need session 03, 322 need session C0, 6 need session 92 | See 6.5 |
| 8,888 signals need more than 4 data bytes | Full ISO-TP (multi-frame) reassembly is required |
| 774 signals are little-endian, 3,209 are signed, the longest is 40 bits | Use the reference decoder's bit rules |
| 747 signals have an unknown unit | Show "unit not known" |
| No J1939 PGNs or SPNs are in the pack | The heavy-duty tables are empty on purpose |

### 2.2 Three kinds of data, never mixed

| Kind | Where | Rule |
| --- | --- | --- |
| Standard OBD-II (SAE J1979) | `vehicle.scope = 'standard'`, 1,134 signals in 213 PIDs | Offer for every car, after support discovery (6.4) |
| Manufacturer-specific | `scope = 'model'` and `scope = 'make_shared'` | Offer only for the chosen vehicle. Shared lists are always `unconfirmed` and need an explicit opt-in |
| Heavy duty (SAE J1939) | `j1939_pgn`, `j1939_spn`, `scope = 'heavy_duty'` | Empty. No UI beyond one disabled entry |

---

## 3. Phase 0: read LKdiag, then stop

Do not write code. Report:

1. The app shell (for example Tauri and its version), Rust workspace layout, async runtime, error handling, logging and state management on both sides.
2. How the frontend calls the backend today, and how streamed data reaches it.
3. The adapter or transport layer: which devices are supported (ELM327/STN, slcan, gs_usb, the ESP32 adapter, others), and the trait or interface they share. Say whether it can send raw CAN frames or only AT commands, and whether ISO-TP already exists.
4. Existing PID, DTC, VIN, vehicle-selection, logging and database code, with file paths.
5. The design system: tokens, components, chart library, icons, fonts, theme handling.
6. Test setup and CI, and whether the current tests pass.
7. The toolchain: `rustc --version`, `cargo --version`, `node --version`, `uname -m`. My Mac is Intel (x86_64). If Rust is missing, stop and tell me how to install it.

Then give me:

- a **mapping table**: each proposal in sections 4–9, what LKdiag already has, and what you will do (reuse, extend, add);
- every conflict between this prompt and the code, with your recommendation;
- the folder structure you will really use.

**Stop here and wait for my approval.**

---

## 4. Architecture

```
Adapter (existing) ── Transport trait ── ISO-TP ── Request engine ── Decoder ── Live session ──► frontend
                                                       ▲                ▲            │
                                              read-only allowlist   Catalogue (ro)   └──► Logger ──► user DB ──► CSV
```

Keep four parts independent, so each can grow without touching the others:

- **catalogue**: read-only queries on `pid_catalogue.sqlite`. Knows nothing about adapters.
- **decode**: pure functions. No I/O.
- **engine**: sends requests and reassembles replies through the Transport trait. Knows nothing about vehicles or the UI.
- **live**: scheduling, subscriptions, logging and streaming.

Proposed layout, to be adapted to what exists:

```
src-tauri/                      (or LKdiag's backend crate)
  crates/lkdiag-pid/
    src/catalogue/{mod,queries,models}.rs
    src/decode/{mod,bits,year_filter}.rs      # port of reference/src/lib.rs
    src/engine/{mod,transport,isotp,allowlist,nrc}.rs
    src/live/{mod,scheduler,ring,stats}.rs
    src/log/{mod,writer,csv}.rs
    src/j1939/{mod,id}.rs                     # ID parsing and types only
    tests/{golden,engine_sim,scheduler,csv}.rs
  resources/pid_catalogue.sqlite
src/features/live-data/
  api.ts  types.ts                            # types generated from Rust
  VehiclePicker/  SignalBrowser/  LiveBoard/  SignalCard/  GraphPanel/  Gauge/  LogPanel/
data/lkdiag-pid-pack/                         # this pack, for rebuilds and tests; not shipped in the app
```

**Two databases.** Open the catalogue read-only (`mode=ro&immutable=1`) from the app's resources. Keep user data in a separate database in `~/Library/Application Support/<bundle id>/`, based on `user_schema.sql`. If LKdiag already has a user database, add these tables with its migration system. User tables refer to signals by `signal.uid`, a hash of the definition. Old logs stay readable because they store the full definition. If an update removes a `uid` that a watchlist uses, say "This definition changed" and offer the signals that now share the same request.

**Versioning.** At start-up check `meta.schema_version`. Refuse an unknown major version with a clear message. Show `catalogue_version` in About.

**Adding data later** must need no code change: new files in `source/`, a rebuild, new tests. New transports implement the Transport trait. New protocol families add a module next to `engine`, not inside it.

---

## 5. Phase 1: catalogue and decoder

### 5.1 Decoder

Port `reference/src/lib.rs`, or include it as a crate. Keep these rules:

- Data starts **after** the service and identifier echo. Bit 0 is the most significant bit of the first data byte.
- Little-endian signals: reverse only the bytes that hold the value, then read as usual.
- `value = raw × mul ÷ div + add`. Signed values are two's complement at `bit_length`.
- Apply `signal_override` with COALESCE before decoding, and show its `formula_text` and `reason`.
- `null_min` and `null_max` mark "no data" patterns. Compare them after clamping to the declared range, as the reference does.
- **Never clamp the value you show.** Return it with `in_range = false`.
- A reply that is too short is an error, not a zero.
- Enum and boolean signals: show the label, and keep the raw number. An unlisted raw value shows as "Unknown (raw 7)". For units with `label0` and `label1`, show the label only for raw 0 and 1.
- Reject any signal with a flag of severity `error` from polling, except where `signal_override` corrects it.

### 5.2 Vehicle and year resolution

`resolve_vehicle(slug, model_year)` returns lists in this order:

1. The standard list.
2. The model list. If a row has `variant_of` = this model and the year lies in `variant_from`–`variant_to` (NULL = open), use the variant list **instead of** the base list.
3. The make's shared list, only when the user turns on "Try shared list".

Year filters (`year_filter`, `debug_filter`) keep the source meaning:

- `from < to`: a closed range. `from > to`: up to `to`, or from `from` on. `years` adds single years.
- `year_filter` says when a signal applies. Hide it for other years.
- `debug_filter` says for which years it is **not** confirmed. Work out the status for the chosen year; do not rely on the stored text.
- With no year chosen, show the stored status and `confirmed_years`.

### 5.3 Search

Use `signal_fts` (its `rowid` is `signal.id`) for names and identifiers, with prefix matching. Quote user input before building the MATCH string. Also match a module ID such as `7E0`. Order by status, then name. Page with limit and offset.

### Acceptance, Phase 1

- Row counts equal `manifest.json`.
- The golden test passes: at least 73,110 values checked, **0 wrong**, and exactly 2 replies rejected because frames are missing.
- PID 5D with raw `6900` decodes to 0.0° with the override.
- A search inside the largest model list takes under 50 ms in a release build on this Mac.

---

## 6. Phase 2: request engine

### 6.1 Transport trait

Reuse LKdiag's. It needs: open, close, capabilities (`raw_can`, `elm_at`, `bitrates`, `ext_addr`, `can29`), send, and a receive stream with timestamps. Build a **simulator transport** first. It replays `golden_vectors.jsonl` and can inject timeouts, negative responses, lost frames and several modules answering. All tests use it, and the app offers it as "Demo vehicle", clearly marked as recorded data.

### 6.2 ISO-TP

- Single, first, consecutive and flow-control frames. Pad requests to 8 bytes with `55`.
- Answer a first frame with `30 00 00`, sent to the request ID. With an extended address, put the address byte first.
- Check the sequence number. On a gap, drop the whole message and count it. Never pad or guess.
- Reassemble per source ID, so two modules answering at once cannot mix.
- ELM327-type adapters: set header, receive filter and, for `ext_addr`, `AT CEA`. Use manual flow control when `force_flow_control = 1`. Detect clones that reject these commands, and report which signals are then unavailable.

### 6.3 Matching replies

- Accept a reply only if it echoes `service + 0x40` and the identifier.
- If `rx_id` is given, require it.
- If `rx_id` is NULL, listen without an ID filter and match on the echo. Store the ID that answered in `learned_reply_id` and show it as "learned". Never write it into the catalogue.
- If several modules answer, keep the values separate by source ID and let the user choose.

### 6.4 Standard PIDs

- The source lists them at 7E0/7E8 only. Many cars, such as several Honda and Volvo models in the recordings, use 29-bit CAN. Detect the protocol, then ask on `7DF` (11-bit) or `18DB33F1` (29-bit), and accept replies from `7E8`–`7EF` or `18DAF1xx`.
- First read the support masks (PIDs 00, 20, 40, 60, 80, A0, C0, E0). They are not in the catalogue because they are not readings. Poll only supported PIDs. Skip an identifier the car does not report.

### 6.5 Sessions

- `session_in` NULL or `01`: send the request directly.
- `03`: allowed after one clear confirmation per connection. Send `10 03`, keep it alive with `3E 80` about every 2 s, and return to `10 01` when finished, on error and on disconnect.
- `C0` and `92` are manufacturer sessions. Off by default. Enable per vehicle under an "Advanced" switch that explains the risk. Extend the allowlist only for those exact bytes.
- Never send `10 02` (programming).

### 6.6 Timing and negative responses

- First-reply timeout: 250 ms on raw CAN, 500 ms on ELM-type adapters, both configurable. `timeout_hex` is only a hint, because the source does not state its unit.
- `7F xx 78` means "still working": keep waiting, up to 5 s.
- `7F xx 11`, `12` or `31`: not supported. Stop polling for this connection and store it in `ecu_capability`.
- `7F xx 22` or `7F`: conditions or session not correct. Show the reason, retry every 10 s.
- `7F xx 33`: security access needed. Show "locked by the manufacturer". Never try to unlock.
- Three timeouts in a row: mark "no reply" and retry every 10 s, so dead signals do not slow the others.

### Acceptance, Phase 2

- Simulator tests cover multi-frame, extended address, 29-bit, two modules answering, lost frame, NRC 78 then success, NRC 31, and timeout back-off.
- A property test sends random payloads to the allowlist. Nothing outside the read-only set passes.

---

## 7. Phase 3: live data and logging (backend)

### 7.1 Scheduler

- Subscriptions are signals; the scheduler works on **distinct requests**. One reply updates all its signals.
- Start from `poll_interval_s` (seconds). Signals on a visible graph or gauge get priority. The user can choose Fast, Normal or Slow.
- One request in flight on ELM-type adapters. On raw CAN, one per module and a small global limit.
- When the adapter cannot keep up, lengthen all intervals evenly and **show the real rate** per signal. Never repeat an old value as if it were new.
- Ask several DIDs in one service 22 request only after the module has proved it supports that.

### 7.2 Streaming

- Keep the newest samples in a fixed-size ring buffer per signal (default 10 minutes).
- Send batches to the frontend at most 15 times per second, over LKdiag's existing channel (a Tauri `Channel` if it uses Tauri 2). Use timestamps from the backend's monotonic clock.

```ts
type Quality = 'ok' | 'no_data' | 'timeout' | 'refused' | 'short_reply';
type Status  = 'standard' | 'confirmed' | 'unconfirmed';

interface SignalSummary {
  uid: string; name: string; category: string; module: string | null;
  sendId: string; replyId: string | null; extAddr: string | null;
  service: '01' | '21' | '22'; identifier: string;
  kind: 'number' | 'boolean' | 'enum'; unit: string | null; unitKnown: boolean;
  status: Status; confirmedYears: string | null; corrected: boolean;
  flags: { rule: string; severity: 'error' | 'warning' | 'info'; detail: string }[];
}
interface LiveBatch {
  liveId: string;
  samples: { ch: number; tMs: number; v: number | null; label?: string; inRange: boolean; q: Quality }[];
  stats: { requestsPerSecond: number; timeouts: number; channelHz: Record<number, number> };
}
```

Backend calls: `catalogue_info`, `list_makes`, `list_vehicles`, `resolve_vehicle`, `list_signals({slug, year, query, category, status, module, offset, limit})`, `get_signal(uid)`, `watchlist_*`, `live_start`, `live_update`, `live_stop`, `log_start`, `log_stop`, `log_list`, `export_csv`. Generate the TypeScript types from Rust with the tool LKdiag already uses, or `ts-rs`.

### 7.3 Logging and CSV

- Write samples in batched transactions on a separate task. Logging must never delay polling. Recover cleanly if the app closes during a log.
- Store the full definition used (`definition_json`), the status and `catalogue_version` with each log, so old logs stay readable.
- CSV, RFC 4180, UTF-8, `.` as decimal point, two layouts:
  - **Long:** `time_iso, elapsed_ms, signal_uid, name, module, send_id, service, identifier, raw, value, unit, label, status, quality`
  - **Wide:** `time_iso, elapsed_s`, then one column per signal named `Name [unit]`. Add module and identifier when two names are equal. Leave a cell empty when there is no new sample. Filling forward is an option, off by default.
- Write a small `.json` file beside the CSV with vehicle, year, adapter, catalogue version, signal definitions, flags and the data credit from section 10.
- Protect against spreadsheet formula injection: prefix text cells that start with `=`, `+`, `-` or `@` with `'`. Do not touch numbers.
- Never log the VIN by default. Store at most the last 6 characters, and only if the user agrees.

### Acceptance, Phase 3

- A 30-minute simulated session with 40 signals keeps memory stable and loses no sample between engine and log.
- Export, parse the CSV again, and compare every value with the log.

---

## 8. Phase 4: the interface

### 8.1 Direction

**Work flow like a professional workshop tablet** (Thinkcar-style steps): connect, choose the vehicle, choose the module or system, choose the function, read, save a report. Take only the order of tasks. Do not copy Thinkcar's or any other company's name, logo, icons, artwork or screen layouts.

**Look: simple, calm, warm dark panels.** Large quiet surfaces, thin lines, one strong number at a time, colour only for meaning. Build it from the tokens below, or map them to LKdiag's tokens if it has them.

| Token | Value | Use |
| --- | --- | --- |
| `bg` | gradient `#D6C1AD` to `#999493` | Window background only |
| `panel` | `#45403B` at 92% | Main work area |
| `card` | `#3A3938` | Detail card |
| `well` | `#262525` | Charts and inputs inside a card |
| `line` | white at 12% | Row dividers, 1 px |
| `text` / `text-2` | `#FFFFFF` / white at 72% | Main and secondary text |
| `ok` | `#45CB8B` | Answering and confirmed |
| `warn` | `#EBA24A` | Unconfirmed, or needs attention |
| `alert` | `#FF8A8D` | A limit that the user set is crossed, or an error |
| `idle` | `#B3AFAA` | No reply, no data |

- Type: Manrope (SIL Open Font Licence) or LKdiag's font, with tabular figures for all live values. Sizes 13, 15, 20 and 40.
- Corners 14 px for panels, 8 px for controls. Spacing in steps of 8.
- Text on `panel`, `card` and `well` must reach a contrast of 4.5:1. The status colours above do. Check `text-2`, and anything you map to LKdiag's own tokens. Never show status by colour alone; always add a word.
- Movement: 150–200 ms fades and line drawing only. No glow on live data. Follow `prefers-reduced-motion`.
- Keyboard: every action reachable, visible focus, Cmd+F for search, Space to pause.

### 8.2 Screens

**Top bar:** vehicle and year, connection state with adapter name and battery voltage if known, search, log button with elapsed time, settings.

**Vehicle picker:** make, then model, then year. Read the VIN to suggest a make if LKdiag can already do that; the user confirms. Three states: own list (with the count and share confirmed), shared list only, no data yet. In the last case offer standard OBD-II.

**Signal browser:** left column with system filter (Engine, Battery, Transmission, Tires and so on) and "Confirmed only". Virtualised rows: checkbox, name, module, unit, status word with dot. A short row of suggested signals first, taken from `suggested_metric` when present.

**Live board (main screen):** a wide work area and one detail card on the right, 340 px.

- Work area tabs: **List**, **Graphs**, **Gauges**. The same selected signals appear in all three.
- List rows: name, large value, unit, 30-second trend line, status dot and word, real update rate.
- Detail card for the selected signal: name, big value, trend, one alert line only when something needs attention, then rows for raw value, minimum, maximum, average, update rate, module and request. Three tabs: **Value**, **Graph**, **Definition** (formula, IDs, years, flags, correction, source link).
- Under 1,000 px wide, the detail card becomes a sheet.

**Graphs:** use LKdiag's chart library if it handles 8 signals at 15 updates per second without dropping frames; otherwise uPlot. Windows of 30 s, 2 min and 10 min. Pause, scroll back, a shared cursor with values, and zoom. Signals with the same unit share an axis, with at most two axes per chart; add charts below for more. Reduce points with min/max per pixel, so short peaks stay visible. Draw a gap where data is missing.

**Gauges:** scale from the user's limits if set. Otherwise use the declared range when it is realistic for the unit, or the range seen so far, labelled "auto". Declared ranges such as 0–65,535 are only storage limits; never present them as normal values. **No red zones unless the user sets limits.**

**What the dot means:** green "Live", amber "Not confirmed", grey "No reply" or "No data", coral "Limit crossed" or an error. The app has no data about what is normal for a car, so it must never call a reading "good" or "critical" by itself.

**Empty, loading and error states** for every screen, in plain English: say what happened and what to do next.

### Acceptance, Phase 4

- Component tests for the status logic, the three vehicle states and number formatting.
- 1,497 rows scroll smoothly. 8 graphs at 15 updates per second stay above 50 frames per second in a release build; measure and report it.
- Screenshots of every screen at 1440 × 900 and 1024 × 768, in demo mode, for my review.

---

## 9. Phase 5: heavy-duty groundwork only

Trucks come later. Now add only what avoids rebuilding later:

- Keep `j1939_pgn` and `j1939_spn` in the schema, empty.
- Write a J1939 ID parser with tests: `0CF00400` gives priority 3, PGN 61444, source 00. `18EAFFF9` gives PGN 59904, destination FF, source F9.
- Define a `SignalSource` enum (`Obd`, `Uds`, `Kwp`, `J1939`) and use it in the live model, because J1939 is mostly **listened to**, not requested.
- Write `docs/heavy-duty.md`: passive listening, multi-packet transport (TP.BAM and RTS/CTS), DM1 and DM2, "not available" and "error" value ranges, 250 and 500 kbit/s, the 9-pin connector and 24 V safety for adapters.
- Design, but do not build, an importer for a DBC file or a licensed copy of the SAE J1939 Digital Annex that **I** supply. Do not fill in SPNs from memory or from the web.
- In the vehicle picker show "Heavy duty: no definitions installed".

---

## 10. Licence and credit

- The catalogue is adapted from OBDb under **CC BY-SA 4.0**. Keep the database as a separate file with `LICENSE-DATA.md` beside it, and do not mix its data into source code.
- Show the credit text from `data_source.attribution` in About, and say that the data was changed (combined, addresses written in full, corrections added).
- OBDb asks anyone who ships an app, tool or service with its data to register first at obdb@clutch.engineering. Remind me before the first release build. Do not contact anyone yourself.

---

## 11. Validation rules for the data

Run `tools/build_catalogue.py --check` in CI. The importer must fail on: an unknown service, a missing identifier, a bit length outside 1–64, `div = 0`, a duplicate `uid`, a broken foreign key, or a row count that differs from the manifest. It must flag, not hide: the rules in `audit/AUDIT.md`.

Show flags to the user like this:

| Rule | In the app |
| --- | --- |
| `FORMULA_OUTSIDE_RANGE`, `IMPOSSIBLE_POSITION`, `CONFLICT_IN_VEHICLE` | Cannot be polled unless corrected. Explain why in Definition |
| `CONFLICT_BETWEEN_MODELS`, `CONFLICT_IN_SHARED_LIST`, `DIFFERS_FROM_SAE_MIRROR` | Can be polled. Warn: "Sources disagree on the scale. Check against a factory tester" |
| `UNKNOWN_UNIT`, `EMPTY_RANGE`, `RANGE_UNREACHABLE` | Can be polled. No gauge scale from the declared range |
| `FUNCTIONAL_ADDRESS`, `NO_REPLY_ID`, `NEEDS_SESSION` | Handled by the engine as described in section 6 |

---

## 12. Finish

Deliver: passing tests, `docs/pid-catalogue.md` (how to update the data), `docs/live-data.md` (engine and scheduler), the mapping table from Phase 0 updated to what was built, and a list of everything you could not verify.

Nothing here has been tested on a real car through LKdiag. End with a short test plan for the first real connection: car parked, ignition on, standard PIDs first, then three confirmed signals of that model compared with a factory tester.

Start with Phase 0 now.

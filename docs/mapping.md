# What the prompt asked for and what was built

The repository was empty at Phase 0, so everything was added. Design decisions are in the
[approved design](https://claude.ai/artifact/MD4PDcSjQiVoqDuzrxmpc3).

| Section | Built | Where |
|---|---|---|
| 4 Architecture | Catalogue, decoder, engine and live part, each on its own. Two databases | `crates/lkdiag-pid` |
| 4 Versioning | Unknown database versions are refused. The catalogue version is under Settings | `catalogue/mod.rs` |
| 5 Catalogue and decoder | Search, filters, vehicle and year, flags, corrections | `catalogue`, `decode` |
| 6 Request engine | Read-only gate, ISO-TP, several answering modules, sessions, back-off | `engine` |
| 6 Transport | Demo vehicle, ELM327 and STN/OBDLink | `sim.rs`, `crates/lkdiag-adapters` |
| 7.1 Scheduler | One request per reply, focus first, Fast/Normal/Slow, measured rate | `live/scheduler.rs` |
| 7.2 Streaming | At most 15 batches per second, 10 minutes of history, generated types | `live`, `src-tauri/src/live_commands.rs` |
| 7.3 Logs and CSV | Long and wide, JSON file beside it, repair after a crash | `store` |
| 8 Interface | Vehicle, Signals, Live (list, graphs, gauges), Logs, Settings | `src` |
| 9 Heavy duty | ID parser, `SignalSource`, [heavy-duty.md](heavy-duty.md) | `j1939.rs` |
| 10 Licence and credit | Separate data file, credit under Settings and in each export | `data/lkdiag-pid-pack/LICENSE-DATA.md` |
| 11 Data checks | In the build tool and in CI | `tools/build_catalogue.py`, `.github/workflows/ci.yml` |

## Different from the prompt

Agreed in the design:

- Flow control for a request to all modules goes to the module that answers.
- The four conflicts on the MG EHS, MG3 and MG4 were false alarms. The build tool compares reply IDs now.
- Several learned reply IDs are possible per request ID, and the log keeps the reply ID of each signal.
- The panel colour is solid, so that text has enough contrast.
- No VIN is read. The make is chosen by hand.
- No trouble codes are read or cleared. Changed in version 0.2: the [system scan](live-data.md#system-scan-crateslkdiag-pidsrcscan)
  reads them, as Lahiru asked. Nothing clears them.

Found while building:

- Several DIDs in one request: not built. Each DID is asked on its own.
- A chart holds one unit. The prompt allowed two axes per chart; more charts below are easier to read.
- The demo repeats each recorded reply for 15 seconds. The file holds a few moments of a car, not a drive.
- Signals that cannot have a value in this car get no empty chart. The Graphs tab names them in one line.

## Before the first release

- **Register with OBDb** at obdb@clutch.engineering. They ask this of everyone who ships an app with their data.
- Choose a licence for LKdiag's own code. The repository has none.
- Sign and notarise the app with an Apple developer account.
- Do the [first test with a real car](first-car-test.md).

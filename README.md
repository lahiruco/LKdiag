# LKdiag

Live vehicle diagnostics for macOS. Tauri 2, Rust and React.

## Run it

You need Xcode Command Line Tools, [Rust](https://rustup.rs), Node 24 and Python 3.

```sh
npm install
npm run catalogue     # builds the PID database from data/lkdiag-pid-pack/source
npm run tauri dev
```

## Test it

```sh
npm run catalogue:check
cargo test --workspace --release
npm test
```

## Layout

- `crates/lkdiag-pid`: catalogue, decoder and request engine
- `crates/lkdiag-adapters`: ELM327 and STN adapters
- `src-tauri`: the app shell and its commands
- `src`: the interface
- `data/demo`: recorded replies of one car, for the demo vehicle (`tools/build_demo.py`)
- `docs`: [catalogue](docs/pid-catalogue.md), [live data](docs/live-data.md), [what was built](docs/mapping.md),
  [first test with a real car](docs/first-car-test.md) and [heavy duty](docs/heavy-duty.md)
- `data/lkdiag-pid-pack`: the PID definitions, their audit and the recorded test replies

## Data credit

Vehicle signal definitions adapted from the [OBDb](https://github.com/OBDb), by OBDb contributors, licensed under
[CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/). See `data/lkdiag-pid-pack/LICENSE-DATA.md`.

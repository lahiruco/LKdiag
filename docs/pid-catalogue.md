# The PID catalogue

`pid_catalogue.sqlite` is built from `data/lkdiag-pid-pack/source` and is not stored in Git. The app opens it read-only.

## Update the data

1. Add or replace files in `data/lkdiag-pid-pack/source/obdb` and list them in `source/index.json`.
2. Run `npm run catalogue`. It rebuilds the database, `manifest.json` and `audit/quality_flags.csv`.
3. Run `cargo test --workspace --release` and read the changes in `quality_flags.csv`.

No app code changes. Never edit a source file to fix a value: add a correction with a reason and evidence to
`OVERRIDES` in `tools/build_catalogue.py`.

## Changes to the original pack

- The conflict checks now compare reply IDs. Two definitions of the same bits are a conflict only when the same
  module could send both. This removed four false errors on the MG EHS, MG3 and MG4, and six false warnings.
- The build stops when an identifier is missing or has the wrong length.

# LKdiag PID pack

Vehicle diagnostic definitions, tests and a build prompt for LKdiag. Snapshot: 1 January 2027.

## Use it

1. Copy this folder into your LKdiag project as `data/lkdiag-pid-pack/`.
2. Open Claude Code in the LKdiag project folder.
3. Type: `Read data/lkdiag-pid-pack/CLAUDE_CODE_PROMPT.md and follow it. Start with Phase 0.`

Claude Code first reads your app and reports back. It writes no code until you approve.

The pack is about 137 MB unpacked. If your project is on GitHub, keep the pack out of normal commits: use Git LFS, or add it to `.gitignore`. Only `db/pid_catalogue.sqlite` and `LICENSE-DATA.md` go into the finished app.

## Check it

- `python3 tools/build_catalogue.py --check` rebuilds the database and compares it with `manifest.json`.
- `cd reference && cargo test --release` decodes the recorded replies.

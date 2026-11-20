# AGENTS.md

Orientation for anyone — human or agent — changing this repository.

## What this is

Takeflow is a native Windows app that organizes OBS recordings: scan a folder,
group clips into sessions, propose names, rename safely. It is a Rust workspace
with a Tauri v2 shell and a static UI embedded in the binary.

## Layout

```
Cargo.toml              workspace: members, shared deps, release profile
apps/takeflow/          Tauri app
  src/main.rs           commands: thin wrappers over takeflow-core
  ui/                   index.html, styles.css, app.js — embedded, no build step
  tauri.conf.json       window, frontendDist: "ui", bundle: off
  icons/                app icons
  capabilities/         Tauri v2 permissions
crates/takeflow-core/   scan, sessions, naming, plan, rename, settings, ffprobe
crates/takeflow-mcp/    MCP server over stdio
packaging/windows/      takeflow.nsi (plain NSIS)
scripts/test.mjs        npm test wrapper around cargo test
docs/                   architecture notes
```

## Commands

```sh
cargo build --release -p takeflow              # the whole app build
cargo test --workspace --all-targets           # tests
npm test                                       # same, with a summary line
cargo fmt && cargo clippy --workspace --all-targets
```

Build output goes to `target/` unless `CARGO_TARGET_DIR` says otherwise. The UI
is embedded at compile time, so changing `ui/` requires a rebuild — there is no
dev server and no Vite.

## Rules

1. **No logic in JavaScript.** The UI renders state and calls commands. Every
   decision (naming, grouping, conflicts, what a rename does) lives in
   `takeflow-core` with a test.
2. **Tauri commands stay thin.** Parse the arguments, call the core, map errors
   into the shape the UI expects. No filesystem work in `main.rs`.
3. **A rename is all-or-nothing.** Do not weaken the preflight in
   `crates/takeflow-core/src/rename.rs`: conflicts, duplicate targets and missing
   sources must still abort before the first file is touched. Add a test in
   `tests/rename_safety.rs` for any new rule.
4. **No npm, bundler or server in the app build path.** `package.json` exists
   only to expose `npm test`.
5. **Offline.** No network calls, no telemetry, no updater, no account.
6. **The Tauri UI is frozen.** `apps/takeflow/ui/` is kept as the reference the
   `apps/takeflow-egui/` window was ported from: new behaviour lands in the egui
   app and is described in `crates/takeflow-core`, not in `app.js`.
7. **Do not commit build output.** `target/`, `dist/`, `release/`, installers and
   `apps/takeflow/{binaries,gen}` are ignored; keep it that way.

## Before you finish

Run `cargo test --workspace --all-targets` (or `npm test`) and
`cargo build --release -p takeflow`. If you touched the UI, rebuild and say
whether you actually looked at the window — an untested visual change is an
unverified one.

# AGENTS.md

Orientation for anyone — human or agent — changing this repository.

## What this is

Takeflow is a native Windows app that organizes OBS recordings: scan a folder,
group clips into sessions, propose names, rename safely. It is a Rust workspace
whose window is drawn with egui on wgpu — no webview, no HTML, no frontend build.

## Layout

```
Cargo.toml              workspace: members, shared deps, release profile
apps/takeflow/          the app
  src/main.rs           window, titlebar, toast; calls takeflow-core
  src/state.rs          the app's state: folder, scan, plan, rename, settings
  src/sidebar.rs        folder, template, ffprobe, MCP card, footer
  src/list.rs           sessions, rows, selection, the report banner
  src/modal.rs          rename preview and result dialog
  src/theme.rs          widgets, colours, fonts, glass surfaces
  src/glass.rs          aurora + blur + composite pass on wgpu
  src/backdrop.rs       the platform blur behind the window
  src/shaders.rs        the WGSL, kept as Rust string constants
crates/takeflow-core/   scan, sessions, naming, plan, rename, settings, ffprobe
crates/takeflow-mcp/    MCP server over stdio
assets/icons/           app and installer icons
xtask/                  packaging: writes the NSIS script (runs makensis) and the portable zip
docs/                   architecture notes
```

## Commands

```sh
cargo build --release -p takeflow              # the whole app build
cargo test --workspace --all-targets           # tests
cargo fmt && cargo clippy --workspace --all-targets
cargo run -p xtask -- installer                 # Windows installer, after a release build
cargo run -p xtask -- portable                  # portable zip, needs no extra tooling
```

Build output goes to `target/` unless `CARGO_TARGET_DIR` says otherwise. The
window is compiled into the binary, so there is no dev server and no reload: a
change is seen by rebuilding and running `cargo run -p takeflow`.

## Rules

1. **No logic in the window.** The window draws state and calls the core. Every
   decision (naming, grouping, conflicts, what a rename does) lives in
   `takeflow-core` with a test.
2. **The window's shell stays thin.** `state.rs` collects what the user asked
   for, calls the core and maps errors into what the window shows. No filesystem
   work in `main.rs`, and no rename decided outside `takeflow-core`.
3. **A rename is all-or-nothing.** Do not weaken the preflight in
   `crates/takeflow-core/src/rename.rs`: conflicts, duplicate targets and missing
   sources must still abort before the first file is touched. Add a test in
   `tests/rename_safety.rs` for any new rule.
4. **No npm, bundler or server anywhere.** Cargo builds, tests and checks
   everything; there is no `package.json` and no JavaScript to reintroduce one.
5. **Offline.** No network calls, no telemetry, no updater, no account.
6. **One window, one binary.** `apps/takeflow` is the only UI and builds as
   `takeflow.exe`; new behaviour lands there and in `crates/takeflow-core`, never
   in a second shell.
7. **Do not commit build output.** `target/`, `dist/`, `release/` and installers
   are ignored; keep it that way.

## Before you finish

Run `cargo test --workspace --all-targets` and
`cargo build --release -p takeflow`. If you touched the window, rebuild and say
whether you actually looked at it — an untested visual change is an unverified
one.

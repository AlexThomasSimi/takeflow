<p align="center">
  <img src="apps/takeflow/icons/128x128.png" width="128" height="128" alt="Takeflow icon">
</p>

<h1 align="center">Takeflow</h1>

<p align="center">
  <b>Recording organization; a native, offline organizer for OBS recordings.</b><br>
  Point it at a capture folder: it reads the clips, groups them into sessions, proposes a clean<br>
  naming scheme and renames them safely. Rust core, Tauri v2 shell, MCP server for agents.
</p>

<p align="center">
  <img alt="100% Rust" src="https://img.shields.io/badge/100%25-Rust-b7410e?style=flat-square&logo=rust">
  <img alt="Windows 10 / 11" src="https://img.shields.io/badge/Windows-10%20%2F%2011-2f7bf5?style=flat-square">
  <img alt="License: MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-3a3a3a?style=flat-square">
  <img alt="Status: 1.0" src="https://img.shields.io/badge/status-1.0-2ea043?style=flat-square">
</p>

<br>

<table>
  <tr>
    <td width="33%" valign="top">
      <h3>🔍 Knows what it is looking at</h3>
      Clips are matched to sessions by their timestamp gap, not their filename, so a rename never splits one recording run into two.
    </td>
    <td width="33%" valign="top">
      <h3>✍️ Names you can search</h3>
      A deterministic naming plan turns <code>Replay 2024-05-01 21-13-04.mkv</code> into <code>2024-05-01_dungeon-run_02.mkv</code>, with the plan shown before anything moves.
    </td>
    <td width="33%" valign="top">
      <h3>🛡️ Refuses to guess</h3>
      A rename is applied only when the plan is complete and conflict-free. Missing files, duplicate targets or a half-applied plan leave the folder untouched.
    </td>
  </tr>
</table>

<br>

## Under the hood

Everything that decides something lives in [`crates/takeflow-core`](crates/takeflow-core): scanning, session grouping, naming, planning and the rename itself. The Tauri commands in [`apps/takeflow`](apps/takeflow) are thin wrappers over that crate, and the UI in [`apps/takeflow/ui`](apps/takeflow/ui) is plain HTML, CSS and JavaScript calling those commands — no frontend build step, no npm in the build path.

The shell embeds the UI into the binary, so `cargo build --release` is the whole app build. Windows glass is real `backdrop-filter`, and the window controls are the app's own.

| Crate | What it owns |
| --- | --- |
| [`takeflow-core`](crates/takeflow-core) | Scan, session grouping, naming, plan, conflict detection, rename, settings, ffprobe probing |
| [`takeflow`](apps/takeflow) | Tauri v2 app, window controls, native folder and ffprobe pickers |
| [`takeflow-mcp`](crates/takeflow-mcp) | MCP server over stdio so an agent can inspect and rename a folder |

## Get started

You need the Rust toolchain (stable) and, on Windows, the WebView2 runtime that ships with Windows 10 and 11.

```sh
cargo build --release -p takeflow
```

That produces `takeflow.exe` (and `takeflow-mcp.exe`) in `target/release`. Set `CARGO_TARGET_DIR` if you would rather keep build output somewhere else.

### Test

```sh
cargo test --workspace --all-targets
```

or, for a summary line and a zero-test guard:

```sh
npm test
```

The suite covers naming, scanning, session grouping, settings and the rename-safety rules (conflicts, missing sources, atomic apply).

### Installer

The Windows installer is plain NSIS, built from the release binaries with no bundler involved:

```sh
cd packaging/windows
makensis /DSOURCE_DIR=<path to release binaries> /DOUT_FILE=Takeflow_1.0.0_x64-setup.exe takeflow.nsi
```

## Layout

```
Cargo.toml              workspace, shared dependencies, release profile
apps/takeflow           Tauri v2 app: src/, ui/, icons/, capabilities/
crates/takeflow-core    all product logic and the rename guarantees
crates/takeflow-mcp     MCP server over stdio
packaging/windows       NSIS installer script
scripts/test.mjs        cargo-test wrapper used by npm test
docs/                   architecture notes
```

[`AGENTS.md`](AGENTS.md) describes the layout and the rules for changes; [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) the flow from folder to renamed files.

## License

Takeflow is dual licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. Third-party material is listed in [`NOTICE`](NOTICE) and [`ATTRIBUTION.md`](ATTRIBUTION.md).

<sub>Takeflow is an independent project and is not affiliated with, sponsored by or endorsed by OBS Studio or its contributors; OBS is named only to describe the recordings it organizes.</sub>

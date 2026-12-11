<p align="center">
  <img src="assets/icons/128x128.png" width="96" height="96" alt="Takeflow icon">
</p>

<h1 align="center">Takeflow</h1>

<p align="center">
  <b>Recording organization; a native, offline organizer for recordings from any recorder.</b><br>
  Point it at a capture folder — OBS, ShadowPlay, Medal, Outplayed or another recorder — and it reads<br>
  the clips, groups them into sessions, proposes a clean naming scheme and renames them safely.<br>
  100% Rust: the core, the window and the MCP server, with no webview and no frontend build.
</p>

<p align="center">
  <img alt="Windows 10 / 11" src="https://img.shields.io/badge/Windows-10%20%2F%2011-0078d4?style=flat-square&logo=windows&logoColor=white">
  <img alt="macOS" src="https://img.shields.io/badge/macOS-builds-3a3a3a?style=flat-square&logo=apple&logoColor=white">
  <img alt="Linux" src="https://img.shields.io/badge/Linux-builds-3a3a3a?style=flat-square&logo=linux&logoColor=white">
  <img alt="100% Rust: no webview, no JavaScript" src="https://img.shields.io/badge/Rust-100%25-b7410e?style=flat-square&logo=rust">
  <img alt="License: MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-3a3a3a?style=flat-square">
  <img alt="Status: 0.2.3" src="https://img.shields.io/badge/status-0.2.3-2ea043?style=flat-square">
</p>

![The Takeflow window: two sessions of takes, each row showing the original file name, date created, resolution, frame rate, length and the proposed new name](docs/images/library.jpg)

_One folder, six takes, grouped into two sessions — with the names it proposes on the right._

## What it does

| | | |
| --- | --- | --- |
| **🔍 Knows what it is looking at** | **✍️ Names you can search** | **🛡️ Refuses to guess** |
| Clips are grouped by when they were captured, not by filename, so a rename never splits one recording run into two. | A deterministic template turns `Replay 2026-11-18 20-14-07.mkv` into `2026-11-18 - 1 - 1.mkv`, previewed before anything moves. | A rename never overwrites. Takes whose new name is already taken keep the name they have while the rest move. A missing source aborts before the first file is touched. |

## Nothing moves until you approve it

![The rename preview dialog listing the takes and their new names, with a Cancel button and a Rename button](docs/images/rename-preview.jpg)

Every target is planned first: the dialog lists the new names and says how many more follow.
A taken name is reviewed the same way: the dialog names each take that cannot move next to the
file already holding its target, and offers to rename only the rest. Sources are re-checked before
the first file moves, and renames go through temporary names so nothing is overwritten. Only names change — video contents are never
edited, moved or deleted.

Names come from a template: `{date}`, `{time}`, `{session}`, `{n}`, `{nn}`, `{duration}`,
`{resolution}`, `{fps}`, `{codec}`, `{app}`, `{title}`, numbered across the folder or restarting per
session. `{title}` is the title a take carries in its container or in a `<take>.txt` beside it, and
falls back to the name the file already has — so an ordinary folder of videos can keep its names
while still being tidied. Treat it as a one-time pass: once a take is renamed, its new name becomes
the fallback title.

## Under the hood

- **Core first.** Scanning, session grouping, naming, planning and the rename itself live in
  [`crates/takeflow-core`](crates/takeflow-core). The window in [`apps/takeflow`](apps/takeflow) is a thin
  shell over it: it draws state and calls the core; nothing that can touch your files is decided there.
- **No webview, no frontend build.** The window is egui on wgpu, drawn straight to the GPU — no HTML,
  CSS, JavaScript or WebView2. `cargo build` is the whole app build: no npm, no bundler.
- **Metadata, not guesswork.** `ffprobe` supplies resolution, frame rate and length; a missing
  `ffprobe` or a truncated recording degrades to blanks instead of failing the scan. Takeflow looks
  for it beside `takeflow.exe` first, then on `PATH`, so a portable folder only needs the binary
  dropped in next to the app.
- **Groups by game or app too.** When a clip carries the title it was recorded from — ShadowPlay,
  Medal and Outplayed put it in the file name, others in the container's title tag — Takeflow reads it
  and can group the whole folder by game instead of by session, with every take of that game together
  no matter which day it was recorded. Files that carry neither, such as a recorder's numbered
  default, are reported as unidentified rather than guessed at, and the sidebar says how many takes
  were named.
- **Says which build it is.** The version is in the titlebar and in the sidebar's About card, which
  also copies a short diagnostics block — version, platform, the `ffprobe` that was resolved, and the
  template in effect — so a bug report can be specific without hunting through the app.
- **Agents can drive it.** [`crates/takeflow-mcp`](crates/takeflow-mcp) exposes the same core over
  MCP/stdio, so a client can scan, preview and rename under the same safety rules.

## Get started

You need the Rust toolchain (stable). The window renders through wgpu — OpenGL on Windows, falling back
to DX12 when no GL adapter can present, and Metal or Vulkan on macOS and Linux. GL is the default there
because it costs roughly a third of the memory DX12 does; `TAKEFLOW_BACKEND=dx12` (or `=gl`) pins one.
Windows is the supported target today: the platform blur is Windows-first, while the rest of the window
builds and runs on the other two.

```sh
cargo build --release -p takeflow -p takeflow-mcp   # takeflow.exe and takeflow-mcp.exe in target/release
cargo test --workspace --all-targets           # the suite
```

Builds are attached to each [release](https://github.com/AlexThomasSimi/takeflow/releases/latest), each
with a `.sha256` beside it: `Takeflow_0.2.3_x64-portable.zip` for Windows, and
`Takeflow_0.2.3_macos-arm64.tar.gz`, `Takeflow_0.2.3_macos-x64.tar.gz` and
`Takeflow_0.2.3_linux-x64.tar.gz` for the other two. Unzip the Windows build anywhere and run
`takeflow.exe`: nothing is installed, there are no shortcuts or registry entries, and your settings
live in `%APPDATA%\Takeflow`. Unpack a `.tar.gz` and run `takeflow` the same way. The builds are
unsigned, so SmartScreen may ask once before the first run. `cargo run -p xtask -- portable`
produces the Windows zip from source, using nothing but Cargo.

## Layout

```
Cargo.toml              workspace, shared dependencies, release profile
apps/takeflow           the app: egui window, shaders, shader-backed glass
crates/takeflow-core    all product logic and the rename guarantees
crates/takeflow-mcp     MCP server over stdio
assets/icons            app icons
xtask/                  packaging: the portable zip
docs/                   architecture notes and screenshots
```

[`AGENTS.md`](AGENTS.md) holds the rules for changes; [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)
follows a folder from scan to renamed files.

## License

Dual licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. Third-party
material is listed in [`NOTICE`](NOTICE) and [`ATTRIBUTION.md`](ATTRIBUTION.md).

<sub>Takeflow is an independent project and is not affiliated with, sponsored by or endorsed by OBS Studio or its contributors; OBS is named only as one of the recorders whose files it organizes.</sub>

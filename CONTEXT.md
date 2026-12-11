# CONTEXT

Everything a fresh chat needs about this repository before touching it, so the
first ten tool calls aren't rediscovery. `AGENTS.md` holds the rules; this holds
the environment, the numbers and the traps. Read this, then `AGENTS.md`, then the
file you actually came for.

Last updated: 2026-11-29, version 0.2.3, branch `rust-ui`.

## What this is

Takeflow: a native Windows app that organizes recordings from any recorder — scan a folder,
group clips into sessions by capture time, propose names, rename safely. Pure
Rust workspace. The window is egui on wgpu; no webview, no HTML/CSS/JS, no
frontend build, no server, no network, no telemetry, no updater, no account.

| Path | What lives there |
| --- | --- |
| `apps/takeflow/` | the only window: `main.rs` (backend choice, titlebar), `state.rs` (library state), `list.rs`, `sidebar.rs`, `modal.rs` (rename + undo dialogs), `theme.rs`, `glass.rs`, `shaders.rs`, `backdrop.rs`, `format.rs` |
| `crates/takeflow-core/` | every decision: `scan.rs`, `sessions.rs`, `naming.rs`, `plan.rs`, `rename.rs`, `journal.rs`, `undo.rs`, `settings.rs`, `apps.rs`, `ffprobe.rs`, `probe_cache.rs`, `diagnostics.rs` |
| `crates/takeflow-mcp/` | MCP server over stdio, same core |
| `xtask/` | packaging: portable zip + `.sha256`, nothing but Cargo |
| `docs/ARCHITECTURE.md` | the flow and the invariants |
| `ROADMAP.md` | shipped / next / not planned |

## Build environment on this machine

The project was moved to `I:/Dev/freebuff-projects/` on 2026-12-09. The Rust
toolchain moved to `F:/Rust` at the same time, so the old
`C:/Users/Alex/.cargo/bin` entry in the user PATH is stale and `cargo` is not
found in a fresh Git Bash. Use the real locations:

```sh
export PATH="/f/Rust/cargo/bin:$PATH"
export CARGO_HOME=F:/Rust/cargo
export RUSTUP_HOME=F:/Rust/rustup
export CARGO_TARGET_DIR=F:/takeflow-target    # build output is NOT in ./target
```

(`CARGO_HOME` and `RUSTUP_HOME` are already user environment variables with
these values; only the PATH entry still points at the old folder.)

- Shell commands are capped at ~295 s. A cold release build is ~2.5–3 min and
  will not fit with anything else; run it alone or expect the cap.
- Debug build of the app: ~40 s first time, ~9 s incremental.
- `cargo test --workspace --all-targets`: 171 tests, ~5 s once compiled.
- Release profile is `lto = true`, `opt-level = "s"`, `strip = true`; the window
  binary is ~10.8 MB, `takeflow-mcp.exe` ~0.7 MB.
- ffprobe: Gyan FFmpeg build under `%LOCALAPPDATA%\Microsoft\WinGet\Packages\...`;
  `find_ffprobe` also checks beside the exe, PATH and Program Files.

## Checks before saying done

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo build --release -p takeflow
```

All four, in that order, and report real numbers. If the window changed, say
whether you actually looked at it — this repo's convention is to admit
"compiled, never rendered" rather than imply a visual check.

Packaging (needs nothing but Cargo, ~3 min first time):

```sh
cargo run -p xtask -- portable     # packaging/windows/Takeflow_<ver>_x64-portable.zip + .sha256
```

## Git

- Remote `origin` = `github.com/AlexThomasSimi/takeflow`, branch `rust-ui`.
- **Commit email must be the noreply address.** It is set per-repo:
  `291691826+AlexThomasSimi@users.noreply.github.com`. GitHub rejects a push of
  commits authored with the gmail address (`GH007: Your push would publish a
  private email address`). The global config is still gmail, so a fresh clone
  needs `git config --local user.email ...` before committing.
- Commit style: imperative subject, one short paragraph saying **why**, no
  attribution/co-author footer (AGENTS.md forbids it).
- Workflow habit: every commit gets a fresh-eyes pass — cut what isn't earning
  its keep — before moving on.
- `packaging/windows/` is gitignored; zips and checksums are local artifacts and
  do not date-stamp the repo.
- `gh` is at `/c/Program Files/GitHub CLI/gh`, logged in as `AlexThomasSimi`
  (id 291691826). The token lacks `user` and `delete_repo`; `curl` to
  api.github.com returns 000, so use `gh api` (no leading slash).

## The window and its graphics

- Backend preference lives in `main.rs`: `Renderer` (`Auto`/`Gl`/`Dx12`), env
  override `TAKEFLOW_BACKEND=gl|dx12` (`WGPU_BACKEND` also read). `Auto` asks for
  GL first and falls back to DX12 through an adapter selector; Vulkan is never
  requested because its driver segfaults here.
- Measured, same 60-take folder: **GL 97 MB** working set, **DX12 318 MB**,
  auto ~107 MB (the DX12 instance is still created for the fallback). Nearly all
  of it is driver, not app: the backdrop targets are ~6.4 MB at 1180×680.
- The window is transparent and draws its own glass; `apps/takeflow/src/backdrop.rs`
  applies the platform acrylic. Nothing here has been visually verified against
  screenshots — say so when reporting.
- No dev server, no hot reload: change → rebuild → `cargo run -p takeflow`.

## Measuring memory (and how it bites)

Launch the exe with PowerShell, sample `WorkingSet64`, kill by PID:

```powershell
$p = Start-Process -FilePath 'F:/takeflow-target/release/takeflow.exe' -PassThru
Start-Sleep -Seconds 10; $p.Refresh(); $p.WorkingSet64/1MB; Stop-Process -Id $p.Id -Force
```

To measure with a folder loaded, point `TAKEFLOW_CONFIG_DIR` at a scratch dir
holding `config.json`. Two traps, both real:

1. **A broken `config.json` is reported, not repaired.** Missing fields fall back
   per field now, and a file that cannot be read at all shows a banner and is
   never written over — but the app still opens on defaults, so a scratch
   folder needs a config the app can parse:
   `{"folder":...,"gapMinutes":15,"nameTemplate":"{n} - {fps}fps","numbering":"global","ffprobePath":null,"presets":{}}`.
2. **Backslash escaping.** Bash heredocs writing Windows paths produce `\U`
   escapes and invalid JSON. Use forward slashes in the JSON (`Path` accepts
   them) and validate with `Get-Content -Raw | ConvertFrom-Json`.

A config that needs one character fixed stays on disk until it is fixed: the
banner names the path, Reload retries the read, and `save_to` will not replace it
with defaults. Do not "helpfully" rewrite that file.

## Core behaviour worth holding in your head

- Scan is recursive; the supported extensions come from `VIDEO_EXTENSIONS` and
  every human-facing list/description is derived from it (`video_extensions_phrase`,
  `gap_choices_phrase`, `SESSION_GROUPING`) so copy cannot drift.
- Capture time is the earlier of file creation time and `mtime - duration`, so a
  copy keeps the take's real time.
- Two rename paths, deliberately: `rename_with_plan` refuses a folder with any
  conflict (used by `takeflow-mcp`), and `rename_ready_entries` applies an
  already-previewed plan's conflict-free entries so the dialog's numbering is
  exactly what lands. Both call `verify_entries` (each source still inside the
  scanned folder, no `..`, still present) before touching a file.
- A rename is all-or-nothing through temporary names; `apply_rename_plan` counts
  conflicted/unchanged entries as `unchanged` and never overwrites. Do not weaken
  this; new rules need a test in `crates/takeflow-core/tests/rename_safety.rs`.
- Undo keeps the last ten renames in `rename-history.json` beside `config.json`
  in `%APPDATA%\Takeflow` (`TAKEFLOW_CONFIG_DIR` overrides), oldest first. Each
  undo restores the newest run and leaves the ones before it, so successive
  undos walk back through the history; a refused or partly failed undo keeps its
  run, and a run that moved nothing is not recorded. An older build's single
  `last-rename.json` is read as the newest run once and removed when the history
  is written, so an undone run cannot come back from it.
- Settings are JSON in `%APPDATA%\Takeflow\config.json`; a per-folder preset is
  that folder's whole scope — names, session gap and numbering — keyed by
  `folder_key`, and every field is optional, so what a folder does not set falls
  back to the global value. `effective_template`, `effective_gap` and
  `effective_numbering` are the resolvers the window, the diagnostics block and
  the MCP server all read, which is what keeps an agent's plan identical to the
  dialog's. `with_gap` / `with_numbering` write the open folder's preset —
  creating it, and pinning nothing else — and the global value when no folder is
  open; `with_preset(…, None)` clears all three at once, which is why the
  window's "Use global" also returns that folder's gap and numbering, and why
  the button carries a line saying so whenever the folder's preset pins either
  of them. `save_settings_in_scope` is what the MCP `set_settings` tool calls:
  a gap and numbering go to the folder named in the call, like the window's
  chips, while the template stays global. A field a
  preset cannot use (a template without `{n}`, a gap no chip offers) is dropped
  on load and falls back on its own, so it cannot cost the folder the rest of
  its scope. In the window the gap card and the numbering radios each say when a
  choice is being saved for the open folder rather than for every folder.
- A `config.json` that cannot be read is reported in the window and never
  written over: `load_settings_checked` returns the file's error beside default
  settings, `save_to` refuses while the file is unreadable, and a *missing*
  field falls back on its own (`#[serde(default)]` on `Settings`) instead of
  failing the whole file.
- A read is two steps. `read_library_streamed` hands the window the walk's own
  listing — names, sizes, stamps, no `ffprobe` — before the first probe, so the
  rows are drawn at once and the durations fill in behind them; the name column
  stays empty and both rename buttons stay disabled until the read finishes,
  with the toolbar saying "reading metadata · n of m". Measured on
  `F:\Recordings\Takes` (8 takes, 1.1 GB, release): listing 0.9–1.1 ms, cold
  probing read 3.1 s, warm-cache read 12 ms.
- A session card is named by the first title its takes carry: the first non-empty
  line of `<take>.txt` (`scan::sidecar_title`, read on the scan thread) or the
  container's title tag, in that order, trimmed and cut at 80 characters. With
  neither it stays "Session N".
- `{title}` in a name template renders that same title, falling back to the
  file's current stem when the take carries none, so an ordinary video folder
  keeps its names (`{title} - {n}`). It is a one-time pass: after a rename the
  new name is what the fallback reads. `{n}` is still required by the window and
  the MCP server, so uniqueness stays with the counter.
- While a folder is open, `watch.rs` lists it every two seconds (paths, sizes and
  stamps only — no `ffprobe`) and compares that against the scan it was seeded
  with. A take that is new, or whose size or stamp changed, is offered once it has
  not been written to for five seconds, so a take a recorder is still writing is never
  planned with a half-written length. The window shows a "new or changed takes"
  banner whose button rescans and opens the review; nothing renames until the
  dialog is confirmed. The same poll reports takes that left the folder, but only
  after a second poll agrees (`settled_missing`), because Takeflow's own rename
  takes files out of the names the watch knows for the second before its rescan
  lands; that banner offers a Rescan rather than dropping rows by itself.

## Known limits (don't "fix" these by accident)

- Symlinked folders are not followed; unreadable subfolders are skipped silently.
- Two same-named takes in one folder sort by exact name, then path.
- A downloader resetting mtime still defeats capture-time recovery.
- A conflict review lists every blocked take and scrolls past seven rows; the
  ready takes are shown in the library's NEW NAME column, not in the dialog.
  Clicking a blocked row opens a name field — core decides whether the name can
  be used — and a take given its own name keeps its row, so the name can be
  changed again without closing the review. The field opens on the first free
  variant of the template's name (`plan::free_variant`: the name, then ` (2)`,
  ` (3)`, skipping what the folder or the rest of the plan claims), so the usual
  collision is one click.
- `%APPDATA%\Takeflow` on this machine also holds ~17 MB of Chromium leftovers
  (`GPUCache`, `DevToolsActivePort`, `DIPS`) from an older webview build. Not
  this binary's doing; safe to delete.

## Reference material the owner pointed at

UI ideas, all React/free-to-copy component galleries: [reactbits.dev](https://reactbits.dev/components/),
[ui.aceternity.com](https://ui.aceternity.com/components),
[untitledui.com](https://www.untitledui.com/react/components), and a round-up of copy-paste
component libraries ([daily.dev](https://daily.dev/posts/top-ui-libraries-with-copy-paste-components-for-developers-vgu9i3lgf)).
**None of it is droppable here** — Takeflow has no webview and no React, so a look from
those galleries can only be reproduced by hand in `theme.rs`/`glass.rs` (fills, strokes,
`CornerRadius`, `Painter`). Treat them as drawings to copy, not dependencies.

Agent tooling for when a job is porting or reverse engineering, not UI:
[rust-anything](https://github.com/erkamyaman/rust-anything) (record a TS/Python/C/Go/Ruby/Java
app's behaviour, port it to Rust piece by piece, prove each piece matches) and
[REA](https://github.com/morluto/rea) (MCP-driven reverse engineering of binaries, Electron apps,
.NET assemblies and sites).

**rust-anything is installed (2026-11-29, v5.0.2).** `cargo install rust-anything` put
`rust-anything.exe` (30 MB) in the cargo bin folder, now `F:\Rust\cargo\bin`. `rust-anything setup` registered its
MCP server (`rust-anything mcp`) in `~/.codex/config.toml` under `[mcp_servers.rust-anything]`
and copied the workflow skill to `~/.codex/skills/rust-anything/` (`SKILL.md`, `whole-app.md`,
`languages/`). Only Codex was detected — Claude Code, Cursor, Gemini CLI and OpenCode are not on
this machine; `rust-anything setup --agent <claude|cursor|gemini|opencode>` adds one, and
`rust-anything setup --remove` takes the entries out again. Before editing it saved
`~/.codex/config.toml.rust-anything.bak`; the only change to `config.toml` is the four-line
`[mcp_servers.rust-anything]` block (`command` = the exe, `args = ["mcp"]`). Nothing was added to
this repo and no app code was touched. Restart the agent for the MCP server to load. It is
reference tooling for future porting jobs only — Takeflow is already pure Rust, so it is never a
Takeflow integration.

**REA is still not installed**: no `rea` on PATH, no npm global package, no `~/.rea`. It is MIT
and local-first; installing it changes the agent's MCP setup, so ask before wiring it in.

## Where it stands

Version 0.2.3, 237 tests, `rust-ui` well ahead of `origin`: the rename journal and
recovery card, the probe cache, per-take naming, the folder watch, settings that
survive a bad file, the listing before probing, recorder-neutral copy with
`{title}`, the rename history, search, keyboard selection in the review and
per-folder scopes are local and not pushed.
`origin` is at `54d1ffe` (a docs commit already part of this history). The
portable zip in `packaging/windows/`, rebuilt on 2026-11-24 from `3f23d83`,
carries the GL switch and the visual fixes but none of the newer work.
A take's row has a right-click menu (added 2026-11-29): **Copy path** puts the
take's full path on the clipboard, and **Reveal in Explorer** opens its folder
with the file selected (`state::reveal_in_explorer`, `explorer /select,` on
Windows, `open -R` on macOS, the containing folder on Linux; the row action is
applied after the list is drawn so the draw still borrows `library`
immutably). Nothing about the take changes. The recent-folder list is in too
(added 2026-11-29): `settings::remember_folder` / `sanitize_recent` move a folder
to the front, de-duplicate it (a trailing separator, or a different case on
Windows, is not a second entry) and cap the list at `RECENT_LIMIT` (6); the
sidebar draws them under the folder block, leaving out the open one, and a click
calls `set_folder`. `apply_patch` records a folder from any patch, so the MCP
`set_settings` path keeps the same list, and a settings file written before the
list existed seeds it from the folder it opens.

Thumbnails are in (added 2026-11-30). `thumbs.rs` pulls one frame per take with
`ffmpeg`, scales it to 96 px and caches it as binary PPM under
`%APPDATA%\Takeflow\thumbnails`, keyed like the probe cache (path, size, stamp),
so a rename costs no frames. PPM carries its own width and height in an ASCII
header, which is why neither side needs an image decoder. A row asks core for a
frame while it draws; the first request starts one of at most three background
`ffmpeg` workers, and a take whose frame cannot be read is not retried. Without
`ffmpeg` the rows keep the same layout and draw an empty well. Measured: the
exact command on this machine returns `P6\n170 96\n255\n`, 48,974 bytes, for a
320x180 source. **The window itself was not visually checked.**

Also added 2026-11-30: a take's `.txt` sidecar moves with it, comes back on undo
and in journal recovery, and is never overwritten (if its new name is taken it
stays beside the old one); duplicates are flagged by size and length
(`duplicates.rs`, shown as "looks like a copy"); the review can give every
blocked take a free name at once (`plan::free_all_variants`); the toolbar copies
the library as CSV (`export.rs`, RFC 4180 quoting); `gap::suggest_gap` offers the
break a folder's own timestamps show; F5 rescans, Ctrl+O opens the picker, Ctrl+Z
offers the last rename back (none of them while a field has the keyboard) and a
folder can be dragged onto the window; and `takeflow-mcp` gained
`takeflow_history` and `takeflow_undo`, with an agent's rename recorded in the
same history the window undoes. Backlog order from here: the rest of
`ROADMAP.md`'s "Later, if it earns its place".

Added 2026-11-24 after the safety review: `rename.rs` writes
`rename-journal.json` (next to the settings) **before** the first file moves,
recording each pair and the temporary name it passes through; a finished run
clears it, and `journal.rs` offers `recover_from` so the next start can put the
names back, gated like undo (every file found, no original name taken).
`model::path_is_too_long` makes a target at or past Windows' 260-unit path limit
an `Invalid` conflict in the plan instead of a failure during the run. Both are
covered in `tests/rename_safety.rs`.

Added 2026-11-24: a conflict review takes choices per take. Clicking a blocked row
opens a name field; `plan::retarget_entry` keeps the take's extension and accepts
the typed name only if Windows allows it, the full path fits, nothing on disk has
it and no other entry of the plan wants it. A refused name leaves the take
blocked and says why; an accepted one becomes part of the reviewed plan, which
`rename_ready_entries` then applies. The take also stays listed, marked with the
name it was given, so clicking it again reopens the field on that name instead
of forcing the dialog closed. Covered in `tests/rename_safety.rs`.

Added 2026-11-24 for scan speed: `probe_cache.rs` keeps each probe's answer in
`probe-cache.json` beside the settings, keyed by size and modification stamp
rather than path — a rename changes neither, so renaming a folder costs no
probes. An entry is handed out once per scan and saved back under the take's
current name, so two lookalike files cannot share one answer; a take whose stamp
or size changed is probed again, a failed probe is never kept, and a cache that
cannot be read or written simply means probing. On `F:\Recordings\Takes` (8
takes, 1.1 GB) a scan went from 855–989 ms to 1 ms warm, with 771 ms for the
first scan that fills the cache, and identical results. Capped at 20 000
entries, oldest dropped first.

Fixed 2026-11-24: a clip with no metadata duration gets `LENGTH` from
the stream duration or, failing that, a scan of the last video packet (ffprobe is
launched with no window so the console does not flash); `{game}` is an alias of
`{app}`; `ORIGINAL FILE` uses middle ellipsis; the path badge is native on Windows
(`format::native_path`); the sidebar scrolls with a hand-painted handle because
egui's own scrollbar ignores this window's theme.

Added 2026-11-25: the open folder is watched. `scan.rs` now exposes one walk
(`find_videos`) used by both the scan and `watch.rs`, so what the watch notices is
exactly what a scan would list, subfolders and skipped files included. The app
keeps a thread that lists the folder every two seconds and reports only paths, a
baseline taken from the scan (`stamps_of`) and a five-second settle window; the
library shows a banner counting them, and its Preview button rescans and opens
the rename review on all takes. Watching can only offer a plan: there is no code
path from it to a rename, and the banner says nothing has been renamed. Covered
in `tests/watch.rs`.

Added 2026-11-25: the list is drawn before the metadata is read.
`read_library_streamed` hands the walk's listing to the window ahead of the first
probe, so the 8-take folder above shows every row in ~1 ms instead of waiting
3.1 s for a cold `ffprobe` pass (12 ms when the probe cache is warm); names wait
for the finished read. Session cards take a title from a `<take>.txt` sidecar or
the container's tag, and the watch now reports takes that left the folder (two
polls, then a banner with Rescan). Covered in `tests/scan.rs`, `tests/sessions.rs`
and `tests/watch.rs`; 162 tests.

Added 2026-11-25: a settings file Takeflow cannot read is no longer a silent
reset. `settings.rs` gained `load_settings_checked`/`load_checked_from`, which
return the parse error beside default settings; the library keeps it, the window
shows a banner naming the path with a Reload button, and `save_to` refuses to
write while the file is unreadable, so a config that needs one character fixed
is never replaced by a default set. Missing fields fall back per field instead
of failing the whole file. In the same pass, clicking a blocked take pre-fills
the first free variant of its template name (`plan::free_variant`: the name,
then ` (2)`, ` (3)`, skipping what the folder or the rest of the plan claims),
so the usual collision is one click; the typed name still goes through
`retarget_entry`. Covered in `tests/settings.rs` and `tests/rename_safety.rs`.

Added 2026-11-25: the app speaks for every recorder, and `{title}` exists. Copy
and docs no longer call it an OBS organiser — the scanner always took eleven
extensions from any folder, and app detection already read ShadowPlay, Medal and
Outplayed names. `{title}` renders the title a take carries (sidecar line, then
container tag) and falls back to its current file stem, so an ordinary folder of
videos keeps its names under a template such as `{title} - {n}`; it is a one-time
pass, since the new name becomes the fallback title. Covered in
`tests/naming.rs`.

Added 2026-11-25: undo is a history, not one record. `undo.rs` keeps the last ten
finished renames in `rename-history.json`, oldest first; `undo_from` restores the
newest run and leaves the ones before it, a refused or partly failed undo keeps
its run, and a run that moved nothing is never recorded. The window's card and
banner say how many earlier runs remain, and an older build's `last-rename.json`
is read once as the newest run and removed when the history is written. Covered in
`tests/undo_history.rs`; 170 tests.

Added 2026-11-26: the window has motion, and it costs nothing at rest.
`apps/takeflow/src/motion.rs` holds the durations (`MICRO` 0.11 s for hover and
press, `STANDARD` 0.16 s for a banner or toast, `ENTER` 0.22 s for a card), one
`ease_out` curve, a colour mixer, and `Motion::enter` — a one-shot fade measured
from the frame a thing first appeared, which asks for a repaint only while it is
still moving. Hover, selection, chips, checkboxes, radios, the folder block and
the titlebar buttons ease with `animate_bool_with_time`, so egui stops asking for
frames the moment the value lands; banners and the toast rise the last 6 points
as they fade in; a dialog's scrim fades up from nothing and its card settles into
place. The switch is `reduce_motion` in `config.json` (About card, "Motion ·
full/off"): it lands every transition instantly and reads as off for a settings
file that predates the key, so an existing config keeps the transitions it had.
The galleries the look was drawn from are React components and there is no
webview here, so only the timing was borrowed. Measured on the release build with
no folder open: **0.000 CPU-seconds over 10 s idle**, 107 MB working set — an
idle window paints no frames at all. **Not visually verified**: the timings were
checked by build, tests and that idle measurement, not by looking at the window.

Fixed 2026-11-26: most of that motion could not be seen, and the reason was a
single egui rule — a galley keeps the colour it was laid out with, so the
`fallback_color` handed to `painter.galley` is ignored. Every fade that switched
its text colour at paint time (banners, the empty state, the toast, and the new
row entrances) was fading only its background, which is a few alpha steps on a
17% white fill: invisible. The fade now goes into the layout. Three things are
plainly visible on top of that: a card's takes ripple in, each row starting
`STAGGER` (18 ms) after the one above and capped near a fifth of a second, keyed
by path so a rescan does not replay it; the four headings in the library head
count up to what the scan found over 0.45 s; and a dialog card now travels
`LIFT` (14 pt) instead of `RISE`. The row ids made `Motion`'s old "clear the map
past 256 entries" behaviour wrong — with a few hundred rows it cleared every
frame and would have replayed the ripple forever — so it now drops only the
entries whose fade is already over. Still 0 CPU-seconds idle.

Added 2026-11-26: hovering pops. `motion::pop(rect, hover)` returns the same
rectangle grown by `POP` (1.4 pt) around its centre at full hover, and every
control that had a hover tween now paints its surface from that instead of from
its own rect: buttons both kinds, chips, the folder block and rows at half the
growth, the titlebar buttons, the radio dot (its circle grows 0.9 pt) and the
conflicts in the review card. The rectangle the pointer is tested against is
untouched, so a surface that grows never steals the hover from the control
beside it, and the labels do not move — only the surface leans towards the
cursor. Same trick as the rest of the motion: `animate_bool_with_time`, so it
costs nothing once the pointer has landed.

Search, added 2026-11-27. `takeflow-core::search::Query` is the whole rule:
whitespace splits the field into terms, every term must match, case is folded
ASCII-wise, and a term may land in a take's file name, the title a sidecar or the
container gave it, or its detected game or app. A card answers on its own name
too — a session title or an app group name — and when it does, every take inside
is kept; when only some takes matched, the card shows just those, and its take
count, its checkbox and the "N of M takes" beside the field all follow what is
drawn. `Query::shown_in_session` / `shown_in_group` are that rule itself — the
list draws their result and `shown_in_sessions` / `shown_in_groups` are their
`len` sums — so the window and the tests cannot disagree about what a query
leaves. The field itself lives in
`list.rs::search_row` above the toolbar: painted hint, Esc to clear, a Clear
button and the count. The bytes are only matched, never lowercased per frame
(`contains_ignore_case`). Empty results get their own empty state, whose button
clears the search instead of opening the folder picker.

Selection under a filter, added 2026-11-27. A search narrows what an action
covers, never what is remembered: takes selected before the query stay selected,
and clearing the field brings them back. While a filter is on, the select-all
checkbox and its undo work on the shown takes only (`Library::select_all_shown`),
`Rename selected` builds its plan from the selected takes the list is drawing
(`Library::visible_paths`, the same core rule the rows use), and the toolbar says
how many it is hiding — "3 selected · 12 hidden by search" — instead of dropping
them silently. Clear drops all of them; "Rename all" still means the folder.

Keyboard in the review, started 2026-11-27. The rows the arrow keys reach are
the takes that can still be given a name (blocked ones, and ones already named);
↑ ↓ walk them, Enter opens the name field on the row under the cursor, and the
cursor is a ring plus the hover surface rather than a colour change. With
nothing focused Enter is still Confirm, so a keyboard user's usual Enter keeps
working until they deliberately walk the list; applying or cancelling a name
clears the cursor so Enter goes back to confirming. The rules about where a step
lands — enter at the top going down, at the bottom going up, stop at the ends,
clamp when the list shrinks — are `takeflow_core::Focus` with tests, and the
dialog only reports how many nameable rows it drew.

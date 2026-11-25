# Architecture

One sentence: the shell asks the core what the folder looks like, the core
proposes a plan, and only an approved plan is applied — atomically.

## Layers

| Layer | Location | Owns |
| --- | --- | --- |
| Window | `apps/takeflow/src` | Rendering, input, window chrome. No decisions. |
| Glass | `apps/takeflow/src/glass.rs`, `src/shaders.rs` | The aurora, its blur and the composite, on wgpu |
| Core | `crates/takeflow-core` | Everything that can be wrong: scan, sessions, naming, plan, rename |
| Agent surface | `crates/takeflow-mcp` | The same core over MCP/stdio |

The window is egui on wgpu: it draws its own chrome, cards and rows, and the glass
is three WGSL shaders run through the same device. There is no webview and no
frontend build — `cargo build` is the app build.

On Windows the window asks for OpenGL first and Direct3D 12 second, chosen by the
adapter selector in `main.rs`: measured on the same sixty-take folder, GL
held 97 MB of working set against 318 MB for DX12, nearly all of it the driver.
Vulkan is not requested at all — its driver on the development machine segfaults
before eframe can report anything. `TAKEFLOW_BACKEND=gl|dx12` pins a backend when
a driver misbehaves; anything else keeps the preference.

## The flow

```
folder ──scan──> clips ──group──> sessions ──name──> plan ──apply──> renamed files
                   │                                             │
                ffprobe                                    preflight (all files)
```

1. **Scan** (`scan.rs`) walks the folder and every subfolder below it (folder
   links are not followed), keeps known video extensions, and asks `ffprobe` for
   durations — one process per file, with a timeout. `ffprobe` is looked for
   beside the executable first, then on `PATH`, and a missing one degrades rather
   than fails. A take's capture time starts as the earlier of creation and
   modification time, then moves to modification minus duration once `ffprobe`
   has one: a copy resets creation time, but the end stamp and the length still
   say when the recording began. Each answer is kept in `probe-cache.json`
   (`probe_cache.rs`) keyed by size and modification stamp rather than path, so a
   rescan only probes new or changed takes and a rename — which changes neither —
   costs no probes at all. The walk is handed to the window before the first probe
   (`read_library_streamed`), so every row is drawn from the filesystem's own
   answer while the durations are still being read; naming and renaming wait for
   the finished read.
2. **Sessions** (`sessions.rs`) sorts clips by capture time and starts a new
   session when the gap exceeds the configured threshold. Filenames are never
   the grouping signal, so a manual rename does not split a run. A session takes
   the first title its takes carry — the first line of a `<take>.txt` sidecar,
   read during the scan, or the container's own title tag — so a run that was
   named is shown by that name, and an unnamed one stays "Session N".
3. **Apps** (`apps.rs`) works out what was recorded: the container's title tag
   first, then the part of the file name before the recorder's timestamp
   (`Valorant 2026-11-22 12-19-34.mp4`). Recorded-only names such as `Replay` or
   `take4` are rejected, so a clip that carries neither is unidentified instead
   of mislabelled. Grouping is over the whole folder, so one game's takes from
   different days land in one group; the key ignores case and punctuation.
4. **Naming** (`naming.rs`) renders the pattern: date, time, session index, clip
   index within the session, media facts, the detected game or app, and `{title}`
   — the take's container title tag or sidecar line, falling back to the name it
   already carries, so a folder that is not a recorder's keeps its names. It is
   pure — same input, same output — and every rendered name goes through
   `sanitize_base_name` before it can touch a path.
5. **Plan** (`plan.rs`) pairs every clip with its target name and detects
   conflicts up front: target already exists, two clips mapping to the same
   target, an empty rendered name, a name that is invalid on Windows, or a full
   path at or past Windows' 260-unit limit (`model::path_is_too_long`, which
   counts the folder as well as the name). A reviewed plan can then be corrected
   one take at a time: `retarget_entry` gives a blocked take a name the user
   typed, keeps the take's own extension, and applies the same rules — legal on
   Windows, fits the folder, free on disk, and not claimed by another entry —
   before the name is accepted into the plan. The take keeps its row in the
   review afterwards, so a name can be corrected without starting over.
   `free_variant` supplies the suggestion the field opens on — the same name,
   then ` (2)`, ` (3)`, skipping what the folder or the plan already claims —
   and is only a suggestion: `retarget_entry` still decides whether it is used.
6. **Rename** (`rename.rs`) applies a confirmed plan, checks that every source
   still exists, and moves files through temporary names. Two entry points use
   it. `rename_with_plan` refuses the whole folder while any conflict exists,
   and is what `takeflow-mcp` calls. `rename_ready_entries` applies an
   already-previewed plan as the dialog showed it: entries with a conflict are
   left under their current names and are never applied, so a take that stays
   put cannot shift the numbering of the ones that move. A failure part-way
   through leaves a report the caller can use; no silent partial success is
   reported as success.

   Before the first file moves, the run writes a journal
   (`journal.rs`, `rename-journal.json` next to the settings) holding each pair
   and the temporary name it passes through, and clears it once every file has
   reached its new name or gone back to its old one. A rename that is killed in
   between therefore leaves a record: the next start offers to restore those
   names, and a rename refuses to begin while a journal is still pending. The
   restore keeps the same all-or-nothing preflight as undo.
7. **Undo** (`undo.rs`) records the pairs a rename actually moved, keeping the
   last ten runs in `rename-history.json` beside the settings, oldest first; a
   run that moved nothing is never recorded. Undo restores the newest run and
   leaves the ones before it, so pressing it again walks further back. The
   single `last-rename.json` an older build wrote is read once as the newest run
   and removed. It keeps the same preflight: every renamed file must still be
   there and no original name may have been taken again, or nothing moves and
   the history is untouched. A finished undo drops its run, so it cannot be
   applied twice.
8. **Watch** (`watch.rs`) lists the open folder every couple of seconds — paths,
   sizes and modification stamps, no probing — and compares it with the listing
   the last scan produced. A take that is new, or whose size or stamp changed, is
   reported once it has not been written to for five seconds, so a recording
   still being written is never planned with the length it had mid-recording.
   The same poll reports takes the scan knew that the folder no longer holds, but
   only once a second poll agrees: Takeflow's own rename briefly removes the
   names the watch knows, and that rescan is a second or two behind. Both the
   walk and the settle rules live in core; the window only shows the counts and
   offers the review or a rescan. There is no path from the watch to a rename:
   the offer opens the same dialog and needs the same confirmation.
9. **Settings** (`settings.rs`) persists the folder, pattern, gap threshold and
   `ffprobe` path as JSON under the config directory
   (`TAKEFLOW_CONFIG_DIR` overrides it). A folder may carry its own name
   template (`presets`, keyed by `folder_key`); `effective_template` resolves
   that preset or falls back to the global `nameTemplate`, and both the preview
   and the rename ask it — never the raw buffer the sidebar is editing. The
   MCP server asks the same function for the folder it is about to rename, so
   an agent and the window always produce the same names; an explicit
   `nameTemplate` argument is the only thing that overrides it. With a folder
   open, the sidebar's "Edit global" switch sends edits to the global template
   while that folder keeps its own preset.

   A file that cannot be read is reported and left alone: `load_settings_checked`
   returns the parse error beside default settings so the window can say what
   happened, and `save_to` refuses to write while the file on disk is
   unreadable, because replacing it would destroy settings that may only need
   one character fixed. A missing field is not a broken file — `Settings`
   defaults each field on its own — so an older or hand-shortened config keeps
   every value it does hold.

## Why the split matters

Every rule that protects a user's files is a pure function or a single
preflight pass in the core, which is why the tests are there and not in the UI.
The window has no branch that can decide to rename a file on its own, and it
cannot construct a rename that the core has not already planned.

## Tests

`crates/takeflow-core/tests/` covers naming, scanning (including the listing
handed over before probing and sidecar titles), session grouping and titles,
settings, the watch (new, changed and missing takes), the rename history and
rename safety (conflicts, duplicates, missing sources, partial application,
per-take names). `crates/takeflow-mcp/tests/protocol.rs` covers the MCP request
shapes. `cargo test --workspace --all-targets` is the only entry point.

# Roadmap

What this file is: the direction, not a promise. Items move when they are
useful, and anything here can be dropped if it makes the safe path less safe.

## Shipped in 1.0

* Scan a recording folder for video files, with `ffprobe` durations.
* Group clips into sessions by recording gap rather than filename.
* Deterministic naming plan, previewed before it is applied.
* All-or-nothing rename with conflict, duplicate-target and missing-source
  detection.
* Native folder and `ffprobe` pickers, rescan, MCP config copy, data-folder shortcut.
* Undo a rename from inside the app, one run at a time: the last ten runs are
  kept beside the settings, so a wrong first pass can be walked back after later
  ones have moved.
* Per-folder naming presets: a folder can carry its own template, and every folder
  without one uses the global template.
* Custom titlebar drawn in Rust, with real glass: aurora and blur shaders in the window and the
  platform acrylic behind it, plus resize, maximize and minimize.
* `takeflow-mcp`: scan, plan and rename over stdio for agent workflows.
* Conflict review in the preview dialog: every take whose new name is taken is
  listed with the reason and left alone, while the free ones are renamed.
* Per-take choices in that review: a blocked take can be given a name of its
  own — checked against the folder and the rest of the plan — and then moves
  with the others.
* A watched folder: new or changed takes are noticed while the app is open and
  offered as a plan — rescan and review — with no rename without confirmation.
* Takes that leave the watched folder are noticed too, and a rescan is offered
  instead of the list quietly disagreeing with the folder.
* The list is drawn before the metadata is read: every row appears from the
  filesystem's own answer while `ffprobe` fills in the durations behind it.
* Sessions named by a title written beside a take or carried in its container,
  instead of always "Session 1, 2, 3".
* `{title}` in the template: the take's container tag or sidecar line when it has
  one, and its current name when it does not, so a folder of ordinary videos can
  keep its names.
* Copy, docs and the MCP descriptions speak for every recorder, not OBS alone.
* A blocked take is offered the first free variant of its name, so the usual
  collision is one click in the review.
* Settings survive a bad `config.json`: an unreadable file is reported and never
  overwritten, and missing fields fall back instead of losing the folder.
* Right-click a take to copy its full path, or open its folder in Explorer with
  the file selected.
* Recent folders: the sidebar keeps the last few folders opened, newest first,
  so switching back does not mean finding one in a picker again.
* A frame from every take, pulled by `ffmpeg` and cached, so the list shows what
  a take looks like instead of only what it is called.
* Takes that look like the same recording flagged by size and length.
* One click in the review gives every blocked take its first free name.
* Copy the library as CSV, for a spreadsheet or an editor's notes.
* The session gap a folder's own timestamps imply, offered as a chip.
* F5 rescans, Ctrl+O opens the picker, Ctrl+Z offers the last rename back, and a
  folder can be dragged onto the window.
* `takeflow-mcp` can list the rename history and undo the newest run.
* Windows portable build, release and test builds.

## Next

* Nothing is committed to yet; the items below wait for a reason to exist.

## Later, if it earns its place

* Additional platforms. The core and the window are portable and build on macOS and
  Linux; the platform blur is Windows-first today.
* Richer `takeflow-mcp` tools once agent clients commonly support them.

## Not planned

* Cloud upload, accounts or sync. Takeflow is offline by design.
* Editing, transcoding or trimming media. It organizes files; it does not change
  their contents.
* Auto-renaming without approval.

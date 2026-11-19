# Attribution

Takeflow is built on other people's work. This file lists what is linked, at
which version range, and under which license. Exact resolved versions, checksums
and authors are in `Cargo.lock`; license texts ship with the crates in the
Cargo registry.

## takeflow-core

| Crate | Version | License |
| --- | --- | --- |
| serde | 1 | MIT OR Apache-2.0 |
| serde_json | 1 | MIT OR Apache-2.0 |
| chrono | 0.4 (no default features; `clock`, `std`) | MIT OR Apache-2.0 |
| wait-timeout | 0.2 | MIT OR Apache-2.0 |
| tempfile (dev only) | 3 | MIT OR Apache-2.0 |

## takeflow-mcp

| Crate | Version | License |
| --- | --- | --- |
| serde | 1 | MIT OR Apache-2.0 |
| serde_json | 1 | MIT OR Apache-2.0 |
| chrono | 0.4 | MIT OR Apache-2.0 |
| tempfile (dev only) | 3 | MIT OR Apache-2.0 |

## takeflow (app)

| Crate | Version | License |
| --- | --- | --- |
| tauri | 2 | MIT OR Apache-2.0 |
| tauri-build | 2 | MIT OR Apache-2.0 |
| tauri-plugin-dialog | 2 | MIT OR Apache-2.0 |
| serde | 1 | MIT OR Apache-2.0 |
| serde_json | 1 | MIT OR Apache-2.0 |
| chrono | 0.4 | MIT OR Apache-2.0 |

Tauri in turn depends on the Rust `windows` crates and WebView2 bindings. Those
are linked through Cargo with their own licenses (MIT OR Apache-2.0, and the
Microsoft WebView2 SDK terms for the loader); their texts travel with the
crates.

## Assets

* `apps/takeflow/icons/*` — original artwork for this project, covered by the
  trademark note in `NOTICE`.
* UI fonts are the system stack; no font file is bundled.
* No third-party images, audio, dictionaries or model weights are included.

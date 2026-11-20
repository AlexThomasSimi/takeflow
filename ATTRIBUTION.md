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
| eframe / egui | 0.37 | MIT OR Apache-2.0 |
| wgpu | (via eframe) | MIT OR Apache-2.0 |
| bytemuck | 1 | Zlib OR MIT OR Apache-2.0 |
| rfd | 0.15 | MIT |
| chrono | 0.4 | MIT OR Apache-2.0 |
| raw-window-handle (Windows only) | 0.6 | MIT OR Apache-2.0 |

wgpu and winit in turn link the platform graphics and windowing crates (`windows`
and Direct3D 12 on Windows, Metal and AppKit on macOS, Vulkan and Wayland/X11 on
Linux). Those are linked through Cargo with their own licenses (mostly MIT OR
Apache-2.0); their texts travel with the crates. No webview runtime is used.

## Assets

* `assets/icons/*` — original artwork for this project, covered by the trademark
  note in `NOTICE`.
* UI fonts are the system stack; no font file is bundled.
* No third-party images, audio, dictionaries or model weights are included.

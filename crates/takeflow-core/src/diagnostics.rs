//! The bug-report block: which build is running, which `ffprobe` it resolved,
//! and the settings that change what a scan does.
//!
//! It lives in core, not the window, so what a report says can be tested without
//! a GPU or a running app.

use crate::model::{NumberingScope, ProbeStatus, Settings};
use crate::settings::{config_path, effective_template, preset_for};

/// Everything the block reports, gathered by the caller so building it stays a
/// pure formatting step.
pub struct Diagnostics<'a> {
    pub version: &'a str,
    pub settings: &'a Settings,
    pub folder: Option<&'a str>,
    pub probe: &'a ProbeStatus,
    pub takes: usize,
    pub skipped: usize,
}

/// Plain text with one `key: value` per line, meant to be pasted into a report.
pub fn diagnostics_text(input: &Diagnostics<'_>) -> String {
    let mut lines: Vec<String> = Vec::new();
    lines.push(format!("Takeflow {}", input.version));
    lines.push(format!("platform: {} {}", std::env::consts::OS, std::env::consts::ARCH));

    let config = config_path();
    lines.push(format!("config: {} ({})", config.display(), if config.is_file() { "present" } else { "missing" }));

    lines.push(format!("folder: {}", input.folder.unwrap_or("none selected")));
    lines.push(format!("takes: {} scanned, {} skipped", input.takes, input.skipped));

    match (&input.probe.path, &input.probe.error) {
        (Some(path), _) => lines.push(format!("ffprobe: {path}")),
        (None, Some(error)) => lines.push(format!("ffprobe: not found ({error})")),
        (None, None) => lines.push("ffprobe: not checked".to_string()),
    }
    lines.push(format!("ffprobe setting: {}", input.settings.ffprobe_path.as_deref().unwrap_or("automatic")));

    // The template a rename here would use, and which of the two it is: the open
    // folder's preset or the global one.
    let scope = match input.folder {
        Some(folder) if preset_for(input.settings, folder).is_some() => "folder preset",
        _ => "global template",
    };
    lines.push(format!("template: {} ({scope})", effective_template(input.settings, input.folder)));

    let numbering = match input.settings.numbering {
        NumberingScope::Global => "across the folder",
        NumberingScope::Session => "restarts per session",
    };
    lines.push(format!("numbering: {numbering}, session gap {} min", input.settings.gap_minutes));

    lines.join("\n")
}

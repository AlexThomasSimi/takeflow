//! The display formatters from `apps/takeflow/ui/app.js`, so the Rust window shows
//! the same strings as the Tauri one.

use chrono::{Local, TimeZone};
use takeflow_core::Recording;

pub fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 MB".to_string();
    }
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let text = if value >= 100.0 || unit == 0 { format!("{value:.0}") } else { format!("{value:.1}") };
    format!("{} {}", text, UNITS[unit])
}

/// `formatRuntime` in app.js, used for the Size/Runtime stats.
pub fn format_runtime(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return "—".to_string();
    }
    if seconds < 60.0 {
        return format!("{}s", seconds.round() as i64);
    }
    let minutes = (seconds / 60.0).round() as i64;
    if minutes < 60 {
        return format!("{minutes} min");
    }
    format!("{:.1} h", minutes as f64 / 60.0)
}

/// `formatClock`: m:ss for one take.
pub fn format_clock(seconds: Option<f64>) -> String {
    let Some(seconds) = seconds else {
        return "—".to_string();
    };
    if !seconds.is_finite() || seconds < 0.0 {
        return "—".to_string();
    }
    let total = seconds.round() as i64;
    format!("{}:{:02}", total / 60, total % 60)
}

fn local(ms: i64) -> Option<chrono::DateTime<Local>> {
    Local.timestamp_millis_opt(ms).single()
}

/// When the take's recording began, not when the file happened to be created.
pub fn format_captured(ms: i64) -> String {
    local(ms).map(|date| date.format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_else(|| "—".to_string())
}

fn session_date(ms: i64) -> String {
    local(ms).map(|date| date.format("%b %-d, %Y").to_string()).unwrap_or_else(|| "—".to_string())
}

fn clock_time(ms: i64) -> String {
    local(ms).map(|date| date.format("%H:%M").to_string()).unwrap_or_else(|| "—".to_string())
}

/// "Nov 20, 2026 · 14:03 – 14:41", or both dates when a session crosses midnight.
pub fn format_session_range(start_ms: i64, end_ms: i64) -> String {
    let start = session_date(start_ms);
    let end = session_date(end_ms);
    if start != end {
        format!("{start} {} → {end} {}", clock_time(start_ms), clock_time(end_ms))
    } else {
        format!("{start} · {} – {}", clock_time(start_ms), clock_time(end_ms))
    }
}

/// The line under a file name: the folder the take sits in when it is below the
/// scanned folder, its size, whether metadata was readable, and the game or app
/// the take was attributed to.
pub fn row_note(recording: &Recording, folder: Option<&str>) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(relative) = folder.and_then(|root| takeflow_core::relative_folder(&recording.path, root)) {
        parts.push(relative);
    }
    parts.push(format_bytes(recording.size_bytes));
    if recording.probe_error.is_some() {
        parts.push("metadata unavailable".to_string());
    }
    if let Some(app) = recording.app.as_deref() {
        parts.push(app.to_string());
    }
    parts.join(" · ")
}

pub fn media_summary(recording: &Recording) -> String {
    let Some(media) = recording.media.as_ref() else {
        return if recording.probe_error.is_some() { "no metadata" } else { "probing…" }.to_string();
    };
    let mut parts: Vec<String> = Vec::new();
    if let (Some(width), Some(height)) = (media.width, media.height) {
        parts.push(format!("{width}×{height}"));
    }
    if let Some(codec) = media.codec.as_ref() {
        parts.push(codec.to_uppercase());
    }
    if parts.is_empty() {
        "—".to_string()
    } else {
        parts.join(" · ")
    }
}

pub fn fps_label(recording: &Recording) -> String {
    let Some(fps) = recording.media.as_ref().and_then(|media| media.fps) else {
        return "—".to_string();
    };
    if !fps.is_finite() || fps <= 0.0 {
        return "—".to_string();
    }
    let rounded = fps.round();
    if (fps - rounded).abs() < 0.02 {
        format!("{} fps", rounded as i64)
    } else {
        format!("{:.2} fps", (fps * 100.0).round() / 100.0)
    }
}

/// A path as this platform writes it. Settings can hold forward slashes from a
/// pasted or hand-edited path, and a window showing `F:/Recordings/Takes` looks
/// like a URL rather than a folder.
pub fn native_path(path: &str) -> String {
    if cfg!(windows) {
        path.replace('/', "\\")
    } else {
        path.to_string()
    }
}

/// The last path segment, which is what the folder card titles itself with.
pub fn folder_label(folder: &str) -> String {
    let trimmed = folder.trim_end_matches(['\\', '/']);
    let name = trimmed.rsplit(['\\', '/']).next().unwrap_or(folder);
    if name.is_empty() {
        folder.to_string()
    } else {
        name.to_string()
    }
}

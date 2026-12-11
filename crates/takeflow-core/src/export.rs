//! The open library as text, for a spreadsheet, an editor's notes or a chat.
//!
//! Nothing here touches the disk: the window copies the string, and the MCP
//! server could return it. Same data either way, so an agent's list and the
//! window's export cannot drift apart.

use crate::model::Recording;

/// Columns in the order they are written. `path` is last because it is the one
/// field that benefits from being easy to select to the end of the line.
pub const CSV_COLUMNS: [&str; 10] = ["name", "game", "title", "captured_at", "duration_seconds", "fps", "resolution", "size_bytes", "folder", "path"];

fn csv_field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

fn captured(recording: &Recording) -> String {
    chrono::DateTime::from_timestamp_millis(recording.created_at_ms).map(|value| value.format("%Y-%m-%dT%H:%M:%S").to_string()).unwrap_or_default()
}

fn resolution(recording: &Recording) -> String {
    match recording.media.as_ref().and_then(|media| Some((media.width?, media.height?))) {
        Some((width, height)) => format!("{width}x{height}"),
        None => String::new(),
    }
}

fn seconds(value: Option<f64>) -> String {
    value.filter(|seconds| seconds.is_finite()).map(|seconds| format!("{seconds:.3}")).unwrap_or_default()
}

fn fps(recording: &Recording) -> String {
    recording.media.as_ref().and_then(|media| media.fps).filter(|value| value.is_finite()).map(|value| format!("{value:.3}")).unwrap_or_default()
}

fn title(recording: &Recording) -> &str {
    recording.title.as_deref().or_else(|| recording.media.as_ref().and_then(|media| media.title.as_deref())).unwrap_or("")
}

fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn folder(recording: &Recording) -> String {
    std::path::Path::new(&recording.path).parent().map(|parent| parent.to_string_lossy().to_string()).unwrap_or_default()
}

/// The library as CSV, with a header row. Fields that contain a comma, a quote
/// or a line break are quoted the RFC 4180 way, so a take called `boss, take 2`
/// stays one column.
pub fn library_csv(recordings: &[Recording]) -> String {
    let mut lines: Vec<String> = Vec::with_capacity(recordings.len() + 1);
    lines.push(CSV_COLUMNS.join(","));
    for recording in recordings {
        let media = recording.media.as_ref();
        let row = [
            recording.file_name.clone(),
            recording.app.clone().unwrap_or_default(),
            title(recording).to_string(),
            captured(recording),
            seconds(media.and_then(|media| media.duration_sec)),
            fps(recording),
            resolution(recording),
            recording.size_bytes.to_string(),
            folder(recording),
            recording.path.clone(),
        ];
        lines.push(row.iter().map(|field| csv_field(field)).collect::<Vec<_>>().join(","));
    }
    lines.join("\n")
}

/// The library as a Markdown table, for pasting into notes or a chat.
pub fn library_markdown(recordings: &[Recording]) -> String {
    let mut lines = vec!["| Take | Game | Title | Length | Size | Path |".to_string(), "| --- | --- | --- | --- | --- | --- |".to_string()];
    for recording in recordings {
        let cells = [
            recording.file_name.replace('|', "\\|"),
            recording.app.clone().unwrap_or_default().replace('|', "\\|"),
            title(recording).replace('|', "\\|"),
            crate::naming::format_duration(recording.media.as_ref().and_then(|media| media.duration_sec)),
            size(recording.size_bytes),
            format!("`{}`", recording.path.replace('|', "\\|")),
        ];
        lines.push(format!("| {} |", cells.join(" | ")));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::{library_csv, library_markdown, CSV_COLUMNS};
    use crate::model::{MediaInfo, Recording};

    fn take(name: &str, app: &str, title: &str) -> Recording {
        Recording {
            path: format!("F:/clips/{name}"),
            file_name: name.to_string(),
            ext: ".mp4".to_string(),
            size_bytes: 1_048_576,
            created_at_ms: 1_700_000_000_000,
            modified_at_ms: 0,
            media: Some(MediaInfo {
                fps: Some(59.94),
                width: Some(1920),
                height: Some(1080),
                codec: Some("h264".to_string()),
                duration_sec: Some(61.5),
                title: None,
            }),
            probe_error: None,
            app: (!app.is_empty()).then(|| app.to_string()),
            title: (!title.is_empty()).then(|| title.to_string()),
        }
    }

    #[test]
    fn csv_has_one_header_and_one_row_per_take() {
        let text = library_csv(&[take("a.mp4", "Apex Legends", "finals"), take("b.mp4", "", "")]);
        let rows: Vec<&str> = text.lines().collect();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], CSV_COLUMNS.join(","));
        assert!(rows[1].contains("Apex Legends,finals,2023-11-14T22:13:20,61.500,59.940,1920x1080,1048576,"));
        assert!(rows[2].contains("b.mp4,,,"), "missing fields stay empty columns");
    }

    #[test]
    fn a_field_with_a_comma_or_quote_is_quoted_not_split() {
        let text = library_csv(&[take("a.mp4", "Apex, Legends", "the \"final\"")]);
        assert!(text.contains("\"Apex, Legends\",\"the \"\"final\"\"\""), "got: {text}");
        assert_eq!(text.lines().count(), 2, "quoting keeps one row per take");
    }

    #[test]
    fn markdown_escapes_the_pipe_that_would_end_a_cell() {
        let text = library_markdown(&[take("a.mp4", "Apex | Legends", "")]);
        assert!(text.contains("Apex \\| Legends"));
    }
}

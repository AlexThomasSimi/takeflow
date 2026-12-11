use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::{Local, TimeZone};

use crate::model::{path_is_too_long, path_length_units, MediaInfo, NumberingScope, PlanConflict, PlanEntry, Recording, RenamePlan, MAX_PATH_UNITS};
use crate::sessions::group_into_sessions;

const RESERVED_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7",
    "LPT8", "LPT9",
];

pub fn format_fps(fps: Option<f64>) -> String {
    let Some(value) = fps else {
        return "unknown".to_string();
    };
    if !value.is_finite() || value <= 0.0 {
        return "unknown".to_string();
    }
    let rounded = value.round();
    if (value - rounded).abs() < 0.02 {
        return format!("{}", rounded as i64);
    }
    let two_dp = (value * 100.0).round() / 100.0;
    if two_dp.fract() == 0.0 {
        return format!("{}", two_dp as i64);
    }
    let text = format!("{:.2}", two_dp);
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

pub fn format_resolution(media: Option<&MediaInfo>) -> String {
    match media {
        Some(info) => match (info.width, info.height) {
            (Some(width), Some(height)) => format!("{}x{}", width, height),
            _ => "unknown".to_string(),
        },
        None => "unknown".to_string(),
    }
}

/// Compact, filename friendly duration such as 1m05s or 42s.
pub fn format_duration(duration_sec: Option<f64>) -> String {
    let Some(value) = duration_sec else {
        return "unknown".to_string();
    };
    if !value.is_finite() || value < 0.0 {
        return "unknown".to_string();
    }
    let total = value.round() as i64;
    let minutes = total / 60;
    let seconds = total % 60;
    if minutes == 0 {
        format!("{}s", seconds)
    } else {
        format!("{}m{:02}s", minutes, seconds)
    }
}

fn local(ms: i64) -> Option<chrono::DateTime<Local>> {
    Local.timestamp_millis_opt(ms).single()
}

pub fn format_date_token(ms: i64) -> String {
    local(ms).map(|date| date.format("%Y-%m-%d").to_string()).unwrap_or_else(|| "unknown-date".to_string())
}

pub fn format_time_token(ms: i64) -> String {
    local(ms).map(|date| date.format("%H%M%S").to_string()).unwrap_or_else(|| "unknown-time".to_string())
}

/// Removes characters Windows rejects and avoids reserved device names.
pub fn sanitize_base_name(base: &str) -> String {
    let mut mapped = String::with_capacity(base.len());
    let mut last_was_space = false;
    for character in base.chars() {
        let replacement = match character {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '-',
            c if (c as u32) < 0x20 => '-',
            ' ' | '\t' | '\n' | '\r' => ' ',
            other => other,
        };
        if replacement == ' ' {
            if last_was_space {
                continue;
            }
            last_was_space = true;
        } else {
            last_was_space = false;
        }
        mapped.push(replacement);
    }

    while mapped.contains("--") {
        mapped = mapped.replace("--", "-");
    }

    let mut cleaned = mapped.trim().to_string();
    while cleaned.ends_with('.') || cleaned.ends_with(' ') {
        cleaned.pop();
    }

    if cleaned.chars().count() > 140 {
        cleaned = cleaned.chars().take(140).collect::<String>().trim_end().to_string();
        while cleaned.ends_with('.') || cleaned.ends_with(' ') {
            cleaned.pop();
        }
    }

    if cleaned.is_empty() {
        return "untitled".to_string();
    }

    let stem = cleaned.split('.').next().unwrap_or("").to_uppercase();
    if RESERVED_NAMES.contains(&stem.as_str()) {
        return format!("_{}", cleaned);
    }
    cleaned
}

pub struct TemplateContext<'a> {
    pub n: usize,
    pub session_number: usize,
    pub recording: &'a Recording,
}

/// What `{title}` renders: the title the take carries — the first line of a
/// `<take>.txt` sidecar or the container's own title tag — or, when it has
/// neither, the name the file already has. That fallback is what makes the
/// token useful outside a recorder's folder: an ordinary video rarely carries a
/// title tag, and its current name is the only title there is.
fn title_token(recording: &Recording) -> String {
    if let Some(title) = recording.title.as_deref().map(str::trim).filter(|title| !title.is_empty()) {
        return title.to_string();
    }
    Path::new(&recording.file_name).file_stem().map(|stem| stem.to_string_lossy().to_string()).unwrap_or_else(|| recording.file_name.clone())
}

pub fn render_template(template: &str, context: &TemplateContext<'_>) -> String {
    let media = context.recording.media.as_ref();
    let app = context.recording.app.clone().unwrap_or_else(|| "unknown".to_string());
    let title = title_token(context.recording);
    // `{game}` is the name people reach for first and `{app}` is the one earlier
    // templates were saved with; both render the detected game or app.
    let replacements: [(&str, String); 12] = [
        ("{n}", context.n.to_string()),
        ("{nn}", format!("{:02}", context.n)),
        ("{fps}", format_fps(media.and_then(|info| info.fps))),
        ("{duration}", format_duration(media.and_then(|info| info.duration_sec))),
        ("{resolution}", format_resolution(media)),
        ("{codec}", media.and_then(|info| info.codec.clone()).unwrap_or_else(|| "unknown".to_string())),
        ("{date}", format_date_token(context.recording.created_at_ms)),
        ("{time}", format_time_token(context.recording.created_at_ms)),
        ("{session}", context.session_number.to_string()),
        ("{app}", app.clone()),
        ("{game}", app),
        // Last, so a title that itself contains a token stays literal.
        ("{title}", title),
    ];

    let mut rendered = template.to_string();
    for (token, value) in replacements {
        rendered = rendered.replace(token, &value);
    }
    sanitize_base_name(&rendered)
}

pub struct PreviewOptions<'a> {
    pub template: &'a str,
    pub numbering: NumberingScope,
    pub gap_minutes: u32,
    /// Only plan names for these paths; when omitted every recording is planned.
    pub only_paths: Option<&'a HashSet<String>>,
    /// Current on-disk names, keyed by the folder they are in; compared
    /// case-insensitively. Keeping the folder is what lets a take in a subfolder
    /// share a name with a file in the folder above it.
    pub existing_names: &'a BTreeMap<PathBuf, Vec<String>>,
}

/**
 * Builds a preview of every rename without touching the filesystem.
 * Numbering runs in capture-time order (globally or restarted per session).
 */
pub fn build_plan(recordings: &[Recording], options: &PreviewOptions<'_>) -> RenamePlan {
    let sessions = group_into_sessions(recordings, options.gap_minutes);
    let existing: HashSet<(PathBuf, String)> =
        options.existing_names.iter().flat_map(|(directory, names)| names.iter().map(move |name| (directory.clone(), name.to_lowercase()))).collect();
    let mut entries: Vec<PlanEntry> = Vec::new();
    let mut used_targets: HashMap<(PathBuf, String), String> = HashMap::new();
    let mut global_counter: usize = 0;

    for session in &sessions {
        let mut session_counter: usize = 0;
        for recording in &session.recordings {
            let planned = options.only_paths.map(|paths| paths.contains(&recording.path)).unwrap_or(true);
            if !planned {
                continue;
            }

            let n = match options.numbering {
                NumberingScope::Global => {
                    global_counter += 1;
                    global_counter
                }
                NumberingScope::Session => {
                    session_counter += 1;
                    session_counter
                }
            };

            let base = render_template(options.template, &TemplateContext { n, session_number: session.index + 1, recording });
            let to = format!("{}{}", base, recording.ext);
            // A target name only has to be free in the take's own folder.
            let directory = Path::new(&recording.path).parent().map(Path::to_path_buf).unwrap_or_default();
            // Windows counts the whole path, not the name: a template that is fine
            // in a short folder can still be impossible inside a deep one.
            let target_path = directory.join(&to);
            let too_long = path_is_too_long(&target_path);
            let target_name = to.to_lowercase();
            let target_key = (directory, target_name.clone());
            let current_key = recording.file_name.to_lowercase();

            let mut conflict = PlanConflict::None;
            let mut detail: Option<String> = None;

            if to == recording.file_name {
                conflict = PlanConflict::Unchanged;
            } else if too_long {
                conflict = PlanConflict::Invalid;
                detail = Some(format!("The full path would be {} characters; Windows allows {}", path_length_units(&target_path), MAX_PATH_UNITS - 1));
            } else if let Some(other) = used_targets.get(&target_key) {
                conflict = PlanConflict::Duplicate;
                detail = Some(format!("Same target name as {}", other));
            } else if target_name != current_key && existing.contains(&target_key) {
                conflict = PlanConflict::Exists;
                detail = Some("A file with this name already exists".to_string());
            } else if base.is_empty() {
                conflict = PlanConflict::Invalid;
                detail = Some("Template produced an empty name".to_string());
            }

            used_targets.entry(target_key).or_insert_with(|| recording.file_name.clone());

            entries.push(PlanEntry {
                path: recording.path.clone(),
                from: recording.file_name.clone(),
                to,
                ext: recording.ext.clone(),
                conflict,
                detail,
                session_index: session.index,
            });
        }
    }

    let conflicts = entries.iter().filter(|entry| matches!(entry.conflict, PlanConflict::Exists | PlanConflict::Duplicate | PlanConflict::Invalid)).count();

    RenamePlan {
        folder: None,
        template: options.template.to_string(),
        numbering: options.numbering,
        entries,
        conflicts,
        generated_at_ms: chrono::Utc::now().timestamp_millis(),
    }
}

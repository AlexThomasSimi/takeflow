use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const VIDEO_EXTENSIONS: [&str; 11] = [".mp4", ".mkv", ".mov", ".avi", ".webm", ".m4v", ".ts", ".flv", ".wmv", ".mpg", ".mts"];

pub const GAP_CHOICES: [u32; 7] = [5, 10, 15, 30, 45, 60, 120];

/// The gap that groups nothing: every take is a session of its own. It is the
/// window's "None" chip, a choice beside `GAP_CHOICES` rather than one of them,
/// because no chip offers "0 min".
pub const GAP_NONE: u32 = 0;

pub const DEFAULT_TEMPLATE: &str = "{n} - {fps}fps";

/// Windows refuses a full path of 260 UTF-16 units or more, because `MAX_PATH`
/// has to hold the terminating null as well. A rendered name that reaches this
/// cannot be created, so it is a conflict like any other.
pub const MAX_PATH_UNITS: usize = 260;

/// The length Windows measures a path by, in UTF-16 code units.
pub fn path_length_units(path: &Path) -> usize {
    path.to_string_lossy().encode_utf16().count()
}

/// Whether Windows would refuse to create this path. Other platforms measure
/// bytes with far more room, so the limit only applies where it is real.
pub fn path_is_too_long(path: &Path) -> bool {
    cfg!(windows) && path_length_units(path) >= MAX_PATH_UNITS
}

pub fn is_video_extension(ext: &str) -> bool {
    let lower = ext.to_ascii_lowercase();
    VIDEO_EXTENSIONS.contains(&lower.as_str())
}

/// The supported extensions as one readable sentence, so the window and the MCP
/// server do not keep second copies of the list that drift from what the scan
/// accepts.
pub fn video_extensions_phrase() -> String {
    and_list(VIDEO_EXTENSIONS.iter().map(|extension| extension.to_string()).collect())
}

/// The gap choices as one readable sentence, for the same reason.
pub fn gap_choices_phrase() -> String {
    format!("{} (or {GAP_NONE} for no session grouping)", and_list(GAP_CHOICES.iter().map(u32::to_string).collect()))
}

/// "a, b and c", the shape both phrases have.
fn and_list(items: Vec<String>) -> String {
    let mut phrase = String::new();
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            phrase.push_str(if index + 1 == items.len() { " and " } else { ", " });
        }
        phrase.push_str(item);
    }
    phrase
}

pub fn is_gap_minutes(value: u32) -> bool {
    value == GAP_NONE || GAP_CHOICES.contains(&value)
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaInfo {
    pub fps: Option<f64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub codec: Option<String>,
    pub duration_sec: Option<f64>,
    /// The container's title tag, which some recorders fill with the window that
    /// was captured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    pub path: String,
    pub file_name: String,
    pub ext: String,
    pub size_bytes: u64,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<MediaInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_error: Option<String>,
    /// The game or app this take was recorded from, when it can be worked out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// A title written beside the take (its `<take>.txt` sidecar), when there is
    /// one. The container's own title stays in `media`; a session reads both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub index: usize,
    pub start_ms: i64,
    pub end_ms: i64,
    /// What the session should be called, when one of its takes carried a title.
    /// `None` leaves the window's "Session N".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub recordings: Vec<Recording>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NumberingScope {
    #[default]
    Global,
    Session,
}

/// A naming scheme that belongs to one folder. Anything a folder does not set
/// falls back to the settings' own fields, so a folder that only pins its
/// session gap still follows the global template, and one that only pins a
/// template still follows the global gap.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NamePreset {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_template: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gap_minutes: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub numbering: Option<NumberingScope>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
// A field this build does not know about falls back to its default instead of
// making the whole file unreadable: settings outlive the binary that wrote them,
// and a missing key must never cost the user their folder.
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub folder: Option<String>,
    pub gap_minutes: u32,
    pub name_template: String,
    pub numbering: NumberingScope,
    pub ffprobe_path: Option<String>,
    /// Whether every transition in the window lands instantly. Saved, because a
    /// machine that cannot keep up should not have to say so again every launch,
    /// and because a settings file written before the switch existed must keep
    /// the transitions it already had.
    pub reduce_motion: bool,
    /// Folders opened lately, newest first, so the sidebar can offer a quick
    /// switch back. De-duplicated and capped by `settings::RECENT_LIMIT`.
    #[serde(default)]
    pub recent_folders: Vec<String>,
    /// Per-folder templates, keyed by `folder_key`. Empty means every folder
    /// uses `name_template`, which is also what a settings file written before
    /// presets existed loads as.
    #[serde(default)]
    pub presets: BTreeMap<String, NamePreset>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            folder: None,
            gap_minutes: 15,
            name_template: DEFAULT_TEMPLATE.to_string(),
            numbering: NumberingScope::Global,
            ffprobe_path: None,
            reduce_motion: false,
            recent_folders: Vec::new(),
            presets: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlanConflict {
    None,
    Exists,
    Duplicate,
    Unchanged,
    Invalid,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanEntry {
    pub path: String,
    pub from: String,
    pub to: String,
    pub ext: String,
    pub conflict: PlanConflict,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub session_index: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenamePlan {
    pub folder: Option<String>,
    pub template: String,
    pub numbering: NumberingScope,
    pub entries: Vec<PlanEntry>,
    pub conflicts: usize,
    pub generated_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenamedPair {
    pub from: String,
    pub to: String,
    /// Where the file sits after the rename. Records written before subfolders
    /// were scanned have none, and undo falls back to the folder plus `to`.
    #[serde(default)]
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameFailure {
    pub path: String,
    pub file_name: String,
    pub error: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameReport {
    pub renamed: Vec<RenamedPair>,
    pub unchanged: usize,
    pub failed: Vec<RenameFailure>,
    pub finished_at_ms: i64,
    pub duration_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeStatus {
    pub available: bool,
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanResult {
    pub folder: String,
    pub recordings: Vec<Recording>,
    pub skipped_files: usize,
    pub probe: ProbeStatus,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub path: String,
    pub media: Option<MediaInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_error: Option<String>,
}

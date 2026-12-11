//! Works out which game or app a take came from, and groups takes by it.
//!
//! A video file rarely says what was on screen. What it does carry is a
//! container title tag if the recorder wrote one, and the recorder's own file
//! name; both are read here. Recorders that put the window title in the name —
//! ShadowPlay, Medal, Outplayed and most others — give a usable game name, while
//! a recorder's numbered default `2026-11-22 12-19-34.mp4` carries nothing, and
//! those takes fall into the unidentified group rather than being guessed at.

use std::collections::BTreeMap;

use crate::model::Recording;
use crate::sessions::sort_recordings;

/// The group for takes whose source could not be worked out.
pub const UNKNOWN_APP: &str = "Unidentified captures";

/// Recorded names that describe the recording rather than what was recorded.
const NOISE_WORDS: [&str; 16] = [
    "replay",
    "recording",
    "recordings",
    "capture",
    "captures",
    "clip",
    "clips",
    "dvr",
    "obs",
    "shadowplay",
    "screen",
    "desktop",
    "fullscreen",
    "video",
    "gameplay",
    "movie",
];

fn is_noise_word(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    NOISE_WORDS.contains(&lower.as_str())
}

fn digits_at(chars: &[char], start: usize, count: usize) -> Option<u32> {
    let slice = chars.get(start..start + count)?;
    if !slice.iter().all(char::is_ascii_digit) {
        return None;
    }
    slice.iter().collect::<String>().parse().ok()
}

fn is_date_separator(character: char) -> bool {
    matches!(character, '-' | '_' | '.' | ' ')
}

fn is_month(value: u32) -> bool {
    (1..=12).contains(&value)
}

fn is_day(value: u32) -> bool {
    (1..=31).contains(&value)
}

/// Where a recording timestamp starts in the stem, if it has one.
///
/// Handles `2026-11-22 12-19-34`, `2026.11.22 - 12.19.34.05.DVR` and the compact
/// `20261122_121934`, all of which are common recorder defaults.
fn timestamp_start(chars: &[char]) -> Option<usize> {
    for index in 0..chars.len() {
        if let (Some(year), Some(month), Some(day)) = (digits_at(chars, index, 4), digits_at(chars, index + 4, 2), digits_at(chars, index + 6, 2)) {
            if (1970..=2200).contains(&year) && is_month(month) && is_day(day) {
                return Some(index);
            }
        }

        let (Some(year), Some(month_digits)) = (digits_at(chars, index, 4), digits_at(chars, index + 5, 1)) else {
            continue;
        };
        if !is_date_separator(chars[index + 4]) || !(1970..=2200).contains(&year) {
            continue;
        }

        // One or two digits for the month, then a separator, then the day.
        let (month, day_start) = match digits_at(chars, index + 6, 1) {
            Some(next) if chars.get(index + 7).copied().is_some_and(is_date_separator) && is_month(month_digits * 10 + next) => {
                (month_digits * 10 + next, index + 7)
            }
            _ => (month_digits, index + 6),
        };
        if !is_month(month) || !chars.get(day_start).copied().is_some_and(is_date_separator) {
            continue;
        }
        let day = digits_at(chars, day_start + 1, 2).filter(|value| is_day(*value)).or_else(|| digits_at(chars, day_start + 1, 1));
        if day.is_some_and(is_day) {
            return Some(index);
        }
    }
    None
}

/// Trims a candidate down to something worth showing, or rejects it.
fn clean_app(raw: &str) -> Option<String> {
    let mut text = raw.replace('_', " ").trim().to_string();
    while text.contains("  ") {
        text = text.replace("  ", " ");
    }

    // Trailing copies and counters such as "(1)" or "[2]".
    if text.ends_with(')') || text.ends_with(']') {
        if let Some(index) = text.rfind(['(', '[']) {
            let inner = text[index + 1..].trim_end_matches([')', ']']);
            if !inner.is_empty() && inner.chars().all(|character| character.is_ascii_digit()) {
                text.truncate(index);
            }
        }
    }
    while text.ends_with('.') || text.ends_with('-') || text.ends_with(' ') {
        text.pop();
    }

    let words: Vec<&str> = text.split(' ').filter(|word| !word.is_empty()).collect();
    let mut start = 0;
    let mut end = words.len();
    while start < end && is_noise_word(words[start]) {
        start += 1;
    }
    while end > start && is_noise_word(words[end - 1]) {
        end -= 1;
    }
    if start >= end {
        return None;
    }

    let name = words[start..end].join(" ");
    if name.len() < 2 || name.chars().count() > 60 {
        return None;
    }
    if name.chars().all(|character| character.is_ascii_digit() || is_date_separator(character)) {
        return None;
    }

    // "take 4", "session 12" and friends name the recording, not the game.
    let lower = name.to_ascii_lowercase();
    for prefix in ["take", "session", "clip", "recording", "video"] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let rest = rest.trim_start_matches([' ', '-', '_']);
            if !rest.is_empty() && rest.chars().all(|character| character.is_ascii_digit()) {
                return None;
            }
        }
    }

    Some(name)
}

/// The game or app a take came from: the container title when the recorder wrote
/// one, otherwise whatever the file name says before the recorder's timestamp.
pub fn detect_app(file_name: &str, title: Option<&str>) -> Option<String> {
    if let Some(title) = title.and_then(clean_app) {
        return Some(title);
    }

    let stem = file_name.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(file_name);
    let chars: Vec<char> = stem.chars().collect();
    let cut = timestamp_start(&chars).unwrap_or(chars.len());
    clean_app(&chars[..cut].iter().collect::<String>())
}

/// The comparison key two takes must share to be in the same group, so
/// "Apex Legends", "apex legends" and "Apex_Legends" land together.
pub fn app_key(name: &str) -> String {
    name.chars().filter(|character| character.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

#[derive(Clone, Debug)]
pub struct AppGroup {
    /// Display name, taken from the first take that named the app.
    pub name: String,
    pub key: String,
    /// Sorted by capture time, like a session.
    pub recordings: Vec<Recording>,
    pub size_bytes: u64,
    pub duration_sec: f64,
}

impl AppGroup {
    pub fn is_unknown(&self) -> bool {
        self.key.is_empty()
    }
}

/// Fills in `app` for takes that do not have one yet. Called after probing so a
/// container title is preferred over the file name.
pub fn assign_apps(recordings: &mut [Recording]) {
    for recording in recordings {
        if recording.app.is_some() {
            continue;
        }
        let title = recording.media.as_ref().and_then(|media| media.title.as_deref());
        recording.app = detect_app(&recording.file_name, title);
    }
}

/// Every take that shares a game or app, largest group first, with everything
/// unidentified collected into one group at the end.
pub fn group_by_app(recordings: &[Recording]) -> Vec<AppGroup> {
    let mut buckets: BTreeMap<String, (String, Vec<Recording>)> = BTreeMap::new();
    for recording in recordings {
        let key = recording.app.as_deref().map(app_key).unwrap_or_default();
        let display = recording.app.clone().unwrap_or_else(|| UNKNOWN_APP.to_string());
        let bucket = buckets.entry(key).or_insert_with(|| (display, Vec::new()));
        bucket.1.push(recording.clone());
    }

    let mut groups: Vec<AppGroup> = buckets
        .into_iter()
        .map(|(key, (name, recordings))| {
            let size_bytes = recordings.iter().map(|recording| recording.size_bytes).sum();
            let duration_sec = recordings.iter().filter_map(|recording| recording.media.as_ref().and_then(|media| media.duration_sec)).sum();
            AppGroup { name, key, recordings: sort_recordings(&recordings), size_bytes, duration_sec }
        })
        .collect();

    groups.sort_by(|a, b| {
        let unknown = a.is_unknown().cmp(&b.is_unknown());
        unknown.then_with(|| b.recordings.len().cmp(&a.recordings.len())).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    groups
}

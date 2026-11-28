use crate::model::{Recording, Session, GAP_NONE};

/// What takes become sessions by, as one noun phrase: the MCP tool and the
/// window's empty state complete it rather than keeping their own summary of the
/// rule this module implements.
pub const SESSION_GROUPING: &str = "sessions by capture time and the configured time gap";

/// Stable ordering: capture time (with exact time), then file name, then path —
/// subfolders can hold takes with the same name, and the path keeps the order,
/// and so the numbering, stable from one scan to the next.
pub(crate) fn sort_in_place(recordings: &mut [Recording]) {
    recordings.sort_by(|a, b| {
        a.created_at_ms
            .cmp(&b.created_at_ms)
            .then_with(|| a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()))
            .then_with(|| a.file_name.cmp(&b.file_name))
            .then_with(|| a.path.cmp(&b.path))
    });
}

pub fn sort_recordings(recordings: &[Recording]) -> Vec<Recording> {
    let mut ordered = recordings.to_vec();
    sort_in_place(&mut ordered);
    ordered
}

/// The longest title a session card takes from a take, so a stray long line in a
/// sidecar cannot push the card's own range off the row.
const TITLE_MAX_CHARS: usize = 80;

/// What a take says its session is called: the title written beside it, or the
/// container's own, whichever comes first.
fn title_of(recording: &Recording) -> Option<String> {
    let raw = recording.title.as_deref().or_else(|| recording.media.as_ref().and_then(|media| media.title.as_deref()))?;
    let title = raw.trim();
    (!title.is_empty()).then(|| title.chars().take(TITLE_MAX_CHARS).collect())
}

/// Groups recordings into sessions. A new session starts whenever the gap between
/// two consecutive recordings (by capture time) is larger than the configured gap;
/// a gap of `GAP_NONE` starts one for every take.
///
/// A session takes the first title its takes carry, in capture order, so a folder
/// where only one recording was named still gets a titled session rather than a
/// blank one.
pub fn group_into_sessions(recordings: &[Recording], gap_minutes: u32) -> Vec<Session> {
    let ordered = sort_recordings(recordings);
    let gap_ms = i64::from(gap_minutes) * 60_000;
    let mut sessions: Vec<Session> = Vec::new();

    for recording in ordered {
        match sessions.last_mut() {
            Some(current) if gap_minutes != GAP_NONE && recording.created_at_ms - current.end_ms <= gap_ms => {
                let created = recording.created_at_ms;
                if current.title.is_none() {
                    current.title = title_of(&recording);
                }
                current.recordings.push(recording);
                current.end_ms = current.end_ms.max(created);
            }
            _ => {
                let start = recording.created_at_ms;
                let title = title_of(&recording);
                sessions.push(Session { index: sessions.len(), start_ms: start, end_ms: start, title, recordings: vec![recording] });
            }
        }
    }

    sessions
}

use crate::model::{Recording, Session};

/// Stable ordering: Date Created (with exact time), then file name.
pub fn sort_recordings(recordings: &[Recording]) -> Vec<Recording> {
    let mut ordered = recordings.to_vec();
    ordered.sort_by(|a, b| {
        a.created_at_ms
            .cmp(&b.created_at_ms)
            .then_with(|| a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()))
            .then_with(|| a.file_name.cmp(&b.file_name))
            // Subfolders can hold takes with the same name; the path keeps
            // numbering stable from one scan to the next.
            .then_with(|| a.path.cmp(&b.path))
    });
    ordered
}

/// Groups recordings into sessions. A new session starts whenever the gap between
/// two consecutive recordings (by Date Created) is larger than the configured gap.
pub fn group_into_sessions(recordings: &[Recording], gap_minutes: u32) -> Vec<Session> {
    let ordered = sort_recordings(recordings);
    let gap_ms = i64::from(gap_minutes) * 60_000;
    let mut sessions: Vec<Session> = Vec::new();

    for recording in ordered {
        match sessions.last_mut() {
            Some(current) if recording.created_at_ms - current.end_ms <= gap_ms => {
                let created = recording.created_at_ms;
                current.recordings.push(recording);
                current.end_ms = current.end_ms.max(created);
            }
            _ => {
                let start = recording.created_at_ms;
                sessions.push(Session { index: sessions.len(), start_ms: start, end_ms: start, recordings: vec![recording] });
            }
        }
    }

    sessions
}

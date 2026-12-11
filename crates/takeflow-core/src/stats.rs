//! Totals for the open library, so the window can say what the folder holds
//! without walking it again.

use crate::model::Recording;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LibraryStats {
    pub takes: usize,
    pub bytes: u64,
    pub duration_sec: f64,
}

/// One count, one byte total and one duration total over every take that has
/// metadata. A take whose probe failed still counts as a take, but contributes
/// only its size.
pub fn summarize(recordings: &[Recording]) -> LibraryStats {
    let mut stats = LibraryStats { takes: recordings.len(), ..Default::default() };
    for recording in recordings {
        stats.bytes = stats.bytes.saturating_add(recording.size_bytes);
        if let Some(duration) = recording.media.as_ref().and_then(|media| media.duration_sec).filter(|value| value.is_finite() && *value > 0.0) {
            stats.duration_sec += duration;
        }
    }
    stats
}

#[cfg(test)]
mod tests {
    use super::summarize;
    use crate::model::{MediaInfo, Recording};

    fn take(size: u64, duration: Option<f64>) -> Recording {
        Recording {
            path: format!("F:/clips/{size}.mp4"),
            file_name: format!("{size}.mp4"),
            ext: ".mp4".to_string(),
            size_bytes: size,
            created_at_ms: 0,
            modified_at_ms: 0,
            media: Some(MediaInfo { duration_sec: duration, ..Default::default() }),
            probe_error: None,
            app: None,
            title: None,
        }
    }

    #[test]
    fn totals_add_every_take_and_skip_missing_durations() {
        let stats = summarize(&[take(1_000, Some(30.0)), take(2_000, Some(12.5)), take(4_000, None)]);
        assert_eq!(stats.takes, 3);
        assert_eq!(stats.bytes, 7_000);
        assert!((stats.duration_sec - 42.5).abs() < 1e-9);
    }

    #[test]
    fn an_empty_folder_is_zero_not_a_special_case() {
        assert_eq!(summarize(&[]), Default::default());
    }
}

//! Takes that look like the same recording.
//!
//! A copied take has the same byte count and reports the same duration, which is
//! enough to flag it without opening either file. Hashing is deliberately not
//! part of a scan: a folder of hundreds of takes must stay cheap to list, and a
//! size-and-length match is already strong evidence for the copy case this is for.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::Recording;

/// How far apart two durations may be and still describe the same recording.
/// Recorders round their headers differently by a few milliseconds.
pub const DURATION_TOLERANCE_MS: i64 = 100;

#[derive(Clone, Debug, PartialEq)]
pub struct DuplicateGroup {
    pub size_bytes: u64,
    /// The shortest duration the group describes, in milliseconds.
    pub duration_ms: i64,
    pub recordings: Vec<Recording>,
}

pub fn duration_ms(recording: &Recording) -> Option<i64> {
    recording.media.as_ref()?.duration_sec.filter(|value| value.is_finite() && *value > 0.0).map(|value| (value * 1000.0).round() as i64)
}

/// Groups takes whose size matches exactly and whose length matches within the
/// tolerance. A take with no duration is never called a duplicate: without a
/// length there is nothing to compare a copy against.
pub fn find_duplicates(recordings: &[Recording]) -> Vec<DuplicateGroup> {
    let mut buckets: BTreeMap<(u64, i64), Vec<Recording>> = BTreeMap::new();
    for recording in recordings {
        let Some(duration) = duration_ms(recording) else {
            continue;
        };
        buckets.entry((recording.size_bytes, duration / DURATION_TOLERANCE_MS.max(1))).or_default().push(recording.clone());
    }

    let mut groups: Vec<DuplicateGroup> = buckets
        .into_iter()
        .filter(|(_, takes)| takes.len() > 1)
        .map(|((size_bytes, slot), recordings)| DuplicateGroup { size_bytes, duration_ms: slot * DURATION_TOLERANCE_MS, recordings })
        .collect();
    groups.sort_by(|left, right| right.recordings.len().cmp(&left.recordings.len()).then(left.duration_ms.cmp(&right.duration_ms)));
    groups
}

/// Every path that sits in a duplicate group, so a row can say so without
/// re-running the grouping on each frame.
pub fn duplicate_paths(recordings: &[Recording]) -> BTreeSet<String> {
    find_duplicates(recordings).into_iter().flat_map(|group| group.recordings.into_iter().map(|recording| recording.path)).collect()
}

#[cfg(test)]
mod tests {
    use super::{duplicate_paths, find_duplicates, DURATION_TOLERANCE_MS};
    use crate::model::{MediaInfo, Recording};

    fn take(name: &str, size: u64, duration: Option<f64>) -> Recording {
        Recording {
            path: format!("F:/clips/{name}"),
            file_name: name.to_string(),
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
    fn a_copy_is_a_duplicate_of_its_original() {
        let recordings = vec![take("a.mp4", 10_000, Some(60.0)), take("a (1).mp4", 10_000, Some(60.0)), take("b.mp4", 20_000, Some(60.0))];
        let groups = find_duplicates(&recordings);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].recordings.len(), 2);
        assert_eq!(groups[0].duration_ms, 60_000);
        assert_eq!(duplicate_paths(&recordings).len(), 2);
    }

    #[test]
    fn a_different_length_is_a_different_take() {
        let recordings = vec![take("a.mp4", 10_000, Some(60.0)), take("b.mp4", 10_000, Some(61.0))];
        assert!(find_duplicates(&recordings).is_empty());
    }

    #[test]
    fn a_take_with_no_duration_is_never_called_a_copy() {
        let recordings = vec![take("a.mp4", 10_000, None), take("b.mp4", 10_000, None)];
        assert!(find_duplicates(&recordings).is_empty(), "nothing to compare means nothing is claimed");
    }

    #[test]
    fn durations_inside_the_tolerance_still_group() {
        let recordings = vec![take("a.mp4", 10_000, Some(30.0)), take("b.mp4", 10_000, Some(30.0 + DURATION_TOLERANCE_MS as f64 / 2000.0))];
        assert_eq!(find_duplicates(&recordings).len(), 1);
    }
}

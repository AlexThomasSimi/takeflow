//! Suggesting the session gap a folder's own timestamps imply.
//!
//! The gap is the one setting a new folder makes people guess at. A folder of
//! takes recorded in runs has two scales of gap: a few seconds or minutes
//! between takes of a run, and hours between runs. When the largest gap is
//! clearly larger than the typical one, that break is the boundary the user
//! means, and the nearest offered choice is worth suggesting.

use crate::model::{Recording, GAP_CHOICES};

/// Below this, a "gap" is just takes recorded back to back.
const MIN_SUGGESTION_MINUTES: f64 = 2.0;
/// How much larger than the typical gap a break has to be before it is read as
/// the boundary between runs rather than noise within one.
const BREAK_RATIO: f64 = 3.0;

fn median(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    let middle = sorted.len() / 2;
    Some(if sorted.len().is_multiple_of(2) { (sorted[middle - 1] + sorted[middle]) / 2.0 } else { sorted[middle] })
}

/// The gap choice nearest to the break the folder shows, or `None` when the
/// takes look like one continuous run (or there are too few to tell).
pub fn suggest_gap(recordings: &[Recording]) -> Option<u32> {
    let mut starts: Vec<i64> = recordings.iter().map(|recording| recording.created_at_ms).filter(|start| *start > 0).collect();
    starts.sort_unstable();
    starts.dedup();
    if starts.len() < 3 {
        return None;
    }

    let gaps: Vec<f64> = starts.windows(2).map(|pair| (pair[1] - pair[0]) as f64 / 60_000.0).filter(|minutes| *minutes > 0.0).collect();
    if gaps.len() < 2 {
        return None;
    }
    let typical = median(&gaps)?;
    let largest = gaps.iter().copied().fold(f64::MIN, f64::max);
    if typical <= 0.0 || largest < MIN_SUGGESTION_MINUTES || largest < typical * BREAK_RATIO {
        return None;
    }

    GAP_CHOICES
        .iter()
        .copied()
        .min_by(|left, right| (f64::from(*left) - largest).abs().partial_cmp(&(f64::from(*right) - largest).abs()).unwrap_or(std::cmp::Ordering::Equal))
}

#[cfg(test)]
mod tests {
    use super::suggest_gap;
    use crate::model::{Recording, GAP_CHOICES};

    const MINUTE_MS: i64 = 60_000;

    fn take(minute: i64) -> Recording {
        Recording {
            path: format!("F:/clips/{minute}.mp4"),
            file_name: format!("{minute}.mp4"),
            ext: ".mp4".to_string(),
            size_bytes: 1,
            created_at_ms: minute * MINUTE_MS,
            modified_at_ms: 0,
            media: None,
            probe_error: None,
            app: None,
            title: None,
        }
    }

    #[test]
    fn two_runs_a_day_apart_suggest_the_break_between_them() {
        let takes: Vec<Recording> = [0, 2, 4, 6, 20, 22, 24].iter().map(|minute| take(*minute)).collect();
        assert_eq!(suggest_gap(&takes), Some(15), "14 minutes is nearest the 15-minute choice");
    }

    #[test]
    fn one_continuous_run_suggests_nothing() {
        let takes: Vec<Recording> = (0..8).map(|index| take(index * 3)).collect();
        assert_eq!(suggest_gap(&takes), None, "even spacing has no break to find");
    }

    #[test]
    fn too_few_takes_are_not_evidence() {
        assert_eq!(suggest_gap(&[take(0), take(30)]), None);
        assert_eq!(suggest_gap(&[]), None);
    }

    #[test]
    fn the_suggestion_is_always_a_choice_the_window_offers() {
        let takes: Vec<Recording> = [0, 1, 2, 400, 401, 402].iter().map(|minute| take(*minute)).collect();
        let suggested = suggest_gap(&takes).expect("a suggestion");
        assert!(GAP_CHOICES.contains(&suggested));
    }
}

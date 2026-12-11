//! Noticing takes that land in the open folder after it was read.
//!
//! Watching is a hint, never an action: a poll compares a cheap listing (paths,
//! sizes and stamps — no `ffprobe`, no rename) against the folder as the last
//! scan saw it, and the window offers a fresh plan. Nothing here moves a file.
//!
//! A take is only offered once it has stopped being written: a recorder writes its
//! file for the whole length of the recording, so a growing file would otherwise
//! be planned with the length it happened to have at that moment.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::model::Recording;
use crate::scan::find_videos;

/// How long a file has to sit unchanged before it counts as a finished take.
pub const SETTLE_MS: i64 = 5_000;

/// A take as the filesystem alone describes it, which is all a poll needs to
/// tell a new or rewritten file from one the scan already answered for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakeStamp {
    pub path: String,
    pub size_bytes: u64,
    pub modified_at_ms: i64,
}

/// Milliseconds since the Unix epoch, the clock the rest of the core stamps with.
pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_millis() as i64).unwrap_or(0)
}

/// The takes the folder holds right now, without probing any of them.
pub fn list_takes(folder: &Path) -> Result<Vec<TakeStamp>, String> {
    let (found, _) = find_videos(folder)?;
    Ok(found
        .into_iter()
        .map(|file| TakeStamp { path: file.path.to_string_lossy().to_string(), size_bytes: file.size_bytes, modified_at_ms: file.modified_ms })
        .collect())
}

/// The same listing taken from a finished scan, so the watch knows what it has
/// already been shown.
pub fn stamps_of(recordings: &[Recording]) -> Vec<TakeStamp> {
    recordings
        .iter()
        .map(|recording| TakeStamp { path: recording.path.clone(), size_bytes: recording.size_bytes, modified_at_ms: recording.modified_at_ms })
        .collect()
}

/// What one poll found: takes that landed since the scan, and takes the scan knew
/// that the folder no longer holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WatchReport {
    pub new_takes: Vec<String>,
    pub missing: Vec<String>,
}

/// Takes the scan knew that the folder no longer holds.
///
/// A path has to be gone on two polls in a row before it is reported, and the set
/// of paths found gone is carried in `witnessed` between polls. Takeflow's own
/// rename briefly moves files out of the names the watch knows; a single poll
/// would otherwise report a rename as a deletion while the rescan that follows it
/// is still running.
pub fn settled_missing(known: &[TakeStamp], current: &[TakeStamp], witnessed: &mut BTreeSet<String>) -> Vec<String> {
    let missing: BTreeSet<String> = known.iter().filter(|seen| !current.iter().any(|take| take.path == seen.path)).map(|seen| seen.path.clone()).collect();
    let confirmed = missing.intersection(witnessed).cloned().collect();
    *witnessed = missing;
    confirmed
}

/// Takes that are not in `known` — or whose size or stamp changed since the scan —
/// and that have not been written to for [`SETTLE_MS`].
///
/// Sorted and deduplicated by path so the window's count and wording stay put
/// between polls. A file that was already read and has not changed is never
/// offered: a rename or an untouched folder produces an empty list.
pub fn settled_new_takes(known: &[TakeStamp], current: &[TakeStamp], now: i64) -> Vec<String> {
    let fresh: BTreeSet<String> = current
        .iter()
        .filter(|take| now - take.modified_at_ms >= SETTLE_MS)
        .filter(|take| !known.iter().any(|seen| seen.path == take.path && seen.size_bytes == take.size_bytes && seen.modified_at_ms == take.modified_at_ms))
        .map(|take| take.path.clone())
        .collect();
    fresh.into_iter().collect()
}

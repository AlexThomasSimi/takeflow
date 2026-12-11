//! Undoing renames, one run at a time.
//!
//! A rename is recorded next to the settings once it has actually moved files,
//! so the app can offer to put those names back. The last few runs are kept, so
//! a wrong first pass can still be walked back after later ones have moved; each
//! undo takes the newest run and leaves the ones before it. Undo keeps the same
//! guarantee as the rename itself: every file is checked before the first one
//! moves, and a name that has been taken again by something else aborts the
//! whole undo rather than overwriting it.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::journal::sidecar_of;
use crate::model::{RenameFailure, RenameReport, RenamedPair};
use crate::rename::{path_exists, temp_path_for};
use crate::settings::config_dir;

/// The history file, beside `config.json`.
pub const HISTORY_FILE: &str = "rename-history.json";
/// Where the single record lived before history existed. It is read once, folded
/// in, and removed, so an undone run cannot come back from the old file.
pub const LEGACY_FILE: &str = "last-rename.json";
/// How many finished renames stay undoable. The newest is undone first.
pub const HISTORY_LIMIT: usize = 10;

/// What one rename did, in the order it did it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoRecord {
    pub folder: String,
    pub pairs: Vec<RenamedPair>,
    pub finished_at_ms: i64,
}

/// Finished renames that can still be undone, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameHistory {
    #[serde(default)]
    pub runs: Vec<UndoRecord>,
}

impl RenameHistory {
    pub fn newest(&self) -> Option<&UndoRecord> {
        self.runs.last()
    }

    pub fn len(&self) -> usize {
        self.runs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    fn push(&mut self, record: UndoRecord) {
        self.runs.push(record);
        let extra = self.runs.len().saturating_sub(HISTORY_LIMIT);
        self.runs.drain(..extra);
    }

    /// Runs that cannot be undone are not worth keeping: an empty pair list or a
    /// blank folder would only make the next undo fail.
    fn tidy(mut self) -> Self {
        self.runs.retain(|run| !run.pairs.is_empty() && !run.folder.trim().is_empty());
        let extra = self.runs.len().saturating_sub(HISTORY_LIMIT);
        self.runs.drain(..extra);
        self
    }
}

pub fn history_path() -> PathBuf {
    config_dir().join(HISTORY_FILE)
}

/// Records a completed rename. A run that moved nothing leaves the history
/// alone, because the last thing that changed names is still the last thing that
/// can be undone.
pub fn save_history_to(path: &Path, folder: &Path, report: &RenameReport) -> Result<(), String> {
    if report.renamed.is_empty() {
        return Ok(());
    }

    let mut history = load_history_from(path);
    history.push(UndoRecord { folder: folder.to_string_lossy().to_string(), pairs: report.renamed.clone(), finished_at_ms: report.finished_at_ms });
    write_history_to(path, &history)
}

pub fn load_history_from(path: &Path) -> RenameHistory {
    if let Ok(raw) = fs::read_to_string(path) {
        if let Ok(history) = serde_json::from_str::<RenameHistory>(&raw) {
            return history.tidy();
        }
    }

    // Before history existed, one run lived beside it. Read it rather than
    // dropping the way back from a rename the last build recorded.
    legacy_record(path).map(|record| RenameHistory { runs: vec![record] }).map(RenameHistory::tidy).unwrap_or_default()
}

/// The newest run, which is what the window offers to undo.
pub fn load_undo_from(path: &Path) -> Option<UndoRecord> {
    load_history_from(path).newest().cloned()
}

/// Forgets every recorded run, including one left by an older build.
pub fn clear_undo_at(path: &Path) {
    let _ = fs::remove_file(path);
    remove_legacy(path);
}

fn legacy_path(path: &Path) -> Option<PathBuf> {
    path.parent().map(|dir| dir.join(LEGACY_FILE))
}

fn legacy_record(path: &Path) -> Option<UndoRecord> {
    let raw = fs::read_to_string(legacy_path(path)?).ok()?;
    let parsed: UndoRecord = serde_json::from_str(&raw).ok()?;
    if parsed.pairs.is_empty() || parsed.folder.trim().is_empty() {
        return None;
    }
    Some(parsed)
}

fn remove_legacy(path: &Path) {
    if let Some(legacy) = legacy_path(path) {
        let _ = fs::remove_file(legacy);
    }
}

fn write_history_to(path: &Path, history: &RenameHistory) -> Result<(), String> {
    if history.runs.is_empty() {
        clear_undo_at(path);
        return Ok(());
    }

    let json = serde_json::to_string_pretty(history).map_err(|error| error.to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temp, format!("{json}\n")).map_err(|error| error.to_string())?;
    fs::rename(&temp, path).map_err(|error| error.to_string())?;
    // The history now owns what the single-record file held.
    remove_legacy(path);
    Ok(())
}

/// Whether two paths are the same file as far as a case-insensitive filesystem
/// is concerned, which is what a case-only rename looks like before it happens.
fn same_ignoring_case(left: &Path, right: &Path) -> bool {
    left.to_string_lossy().to_lowercase() == right.to_string_lossy().to_lowercase()
}

/// Where a renamed file is now: the path the rename recorded, or the scanned
/// folder plus the new name for records written before paths were stored.
fn current_file(folder: &Path, pair: &RenamedPair) -> PathBuf {
    if pair.path.is_empty() {
        folder.join(&pair.to)
    } else {
        PathBuf::from(&pair.path)
    }
}

/// The recorded original name, back in the folder the take lives in.
fn original_file(current: &Path, pair: &RenamedPair) -> PathBuf {
    current.parent().unwrap_or_else(|| Path::new(".")).join(&pair.from)
}

/// One staged sidecar: where it was after the rename, its temporary name, and the
/// name its take is going back to.
struct StagedSidecar {
    current: PathBuf,
    temp: PathBuf,
    target: PathBuf,
}

/// Moves a sidecar out of the way as part of the same restore. A sidecar whose
/// original name is already held by something else is left where it is: notes are
/// never overwritten to make an undo tidy.
fn stage_sidecar(current_video: &Path, original_video: &Path) -> Option<StagedSidecar> {
    let current = sidecar_of(current_video);
    if !current.is_file() {
        return None;
    }
    let target = sidecar_of(original_video);
    if path_exists(&target) {
        return None;
    }
    let temp = temp_path_for(&current);
    fs::rename(&current, &temp).ok()?;
    Some(StagedSidecar { current, temp, target })
}

fn restore_sidecar(sidecar: &StagedSidecar) {
    if sidecar.temp.is_file() && !path_exists(&sidecar.current) {
        let _ = fs::rename(&sidecar.temp, &sidecar.current);
    }
}

/// Puts the newest recorded names back, all or nothing, and keeps the runs that
/// came before it available.
pub fn undo_from(path: &Path, confirmed: bool) -> Result<RenameReport, String> {
    if !confirmed {
        return Err("Undoing a rename requires explicit confirmation.".to_string());
    }

    let mut history = load_history_from(path);
    let record = history.runs.pop().ok_or_else(|| "There is no rename to undo.".to_string())?;
    let folder = PathBuf::from(&record.folder);

    // Preflight: every renamed file still has to be there under its new name,
    // and no original name may have been taken by something else.
    for pair in &record.pairs {
        if pair.from == pair.to {
            continue;
        }
        let current = current_file(&folder, pair);
        let metadata = fs::metadata(&current).map_err(|_| format!("{} is no longer in the folder; nothing was undone.", pair.to))?;
        if !metadata.is_file() {
            return Err(format!("{} is no longer a file; nothing was undone.", pair.to));
        }

        let original = original_file(&current, pair);
        if path_exists(&original) && !same_ignoring_case(&current, &original) {
            return Err(format!("{} is taken again; nothing was undone.", pair.from));
        }
    }

    let started = Instant::now();
    let mut report = RenameReport { renamed: Vec::new(), unchanged: 0, failed: Vec::new(), finished_at_ms: 0, duration_ms: 0 };

    // Phase 1: out of the new names, into temporary ones, so a case-only restore
    // or a swap cannot collide with itself. The sidecar follows its take.
    let mut staged: Vec<(&RenamedPair, PathBuf, Option<StagedSidecar>)> = Vec::new();
    for pair in &record.pairs {
        if pair.from == pair.to {
            continue;
        }
        let current = current_file(&folder, pair);
        let temp = temp_path_for(&current);
        match fs::rename(&current, &temp) {
            Ok(()) => {
                let sidecar = stage_sidecar(&current, &original_file(&current, pair));
                staged.push((pair, temp, sidecar));
            }
            Err(error) => {
                report.failed.push(RenameFailure { path: current.to_string_lossy().to_string(), file_name: pair.to.clone(), error: error.to_string() })
            }
        }
    }

    // Phase 2: temporary names back to the originals.
    for (pair, temp, sidecar) in staged {
        let target = original_file(&current_file(&folder, pair), pair);
        match fs::rename(&temp, &target) {
            Ok(()) => {
                if let Some(sidecar) = &sidecar {
                    let _ = fs::rename(&sidecar.temp, &sidecar.target);
                }
                report.renamed.push(RenamedPair { from: pair.to.clone(), to: pair.from.clone(), path: target.to_string_lossy().to_string() });
            }
            Err(error) => {
                let _ = fs::rename(&temp, current_file(&folder, pair));
                if let Some(sidecar) = &sidecar {
                    restore_sidecar(sidecar);
                }
                report.failed.push(RenameFailure { path: target.to_string_lossy().to_string(), file_name: pair.from.clone(), error: error.to_string() });
            }
        }
    }

    report.finished_at_ms = chrono::Utc::now().timestamp_millis();
    report.duration_ms = started.elapsed().as_millis() as i64;

    // A refused or partly failed undo keeps its run: the history on disk still
    // describes the names that were moved, so it can be retried.
    if report.failed.is_empty() {
        write_history_to(path, &history)?;
    }
    Ok(report)
}

/// The app's undo, reading the newest run the last rename left behind.
pub fn undo_last_rename(confirmed: bool) -> Result<RenameReport, String> {
    undo_from(&history_path(), confirmed)
}

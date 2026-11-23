//! Undoing the last rename.
//!
//! A rename is recorded next to the settings once it has actually moved files,
//! so the app can offer to put those names back. Undo keeps the same guarantee
//! as the rename itself: every file is checked before the first one moves, and a
//! name that has been taken again by something else aborts the whole undo rather
//! than overwriting it.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::model::{RenameFailure, RenameReport, RenamedPair};
use crate::rename::{path_exists, temp_path_for};
use crate::settings::config_dir;

pub const UNDO_FILE: &str = "last-rename.json";

/// What the rename did, in the order it did it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoRecord {
    pub folder: String,
    pub pairs: Vec<RenamedPair>,
    pub finished_at_ms: i64,
}

pub fn undo_path() -> PathBuf {
    config_dir().join(UNDO_FILE)
}

/// Records a completed rename. A run that moved nothing leaves the previous
/// record alone, because the last thing that changed names is still the last
/// thing that can be undone.
pub fn save_undo_to(path: &Path, folder: &Path, report: &RenameReport) -> Result<(), String> {
    if report.renamed.is_empty() {
        return Ok(());
    }

    let record = UndoRecord { folder: folder.to_string_lossy().to_string(), pairs: report.renamed.clone(), finished_at_ms: report.finished_at_ms };
    let json = serde_json::to_string_pretty(&record).map_err(|error| error.to_string())?;

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temp, format!("{json}\n")).map_err(|error| error.to_string())?;
    fs::rename(&temp, path).map_err(|error| error.to_string())
}

pub fn load_undo_from(path: &Path) -> Option<UndoRecord> {
    let raw = fs::read_to_string(path).ok()?;
    let parsed: UndoRecord = serde_json::from_str(&raw).ok()?;
    if parsed.pairs.is_empty() || parsed.folder.trim().is_empty() {
        return None;
    }
    Some(parsed)
}

pub fn clear_undo_at(path: &Path) {
    let _ = fs::remove_file(path);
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

/// Puts the recorded names back, all or nothing.
pub fn undo_from(path: &Path, confirmed: bool) -> Result<RenameReport, String> {
    if !confirmed {
        return Err("Undoing a rename requires explicit confirmation.".to_string());
    }

    let record = load_undo_from(path).ok_or_else(|| "There is no rename to undo.".to_string())?;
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
    // or a swap cannot collide with itself.
    let mut staged: Vec<(&RenamedPair, PathBuf)> = Vec::new();
    for pair in &record.pairs {
        if pair.from == pair.to {
            continue;
        }
        let current = current_file(&folder, pair);
        let temp = temp_path_for(&current);
        match fs::rename(&current, &temp) {
            Ok(()) => staged.push((pair, temp)),
            Err(error) => {
                report.failed.push(RenameFailure { path: current.to_string_lossy().to_string(), file_name: pair.to.clone(), error: error.to_string() })
            }
        }
    }

    // Phase 2: temporary names back to the originals.
    for (pair, temp) in staged {
        let target = original_file(&current_file(&folder, pair), pair);
        match fs::rename(&temp, &target) {
            Ok(()) => report.renamed.push(RenamedPair { from: pair.to.clone(), to: pair.from.clone(), path: target.to_string_lossy().to_string() }),
            Err(error) => {
                let _ = fs::rename(&temp, current_file(&folder, pair));
                report.failed.push(RenameFailure { path: target.to_string_lossy().to_string(), file_name: pair.from.clone(), error: error.to_string() });
            }
        }
    }

    report.finished_at_ms = chrono::Utc::now().timestamp_millis();
    report.duration_ms = started.elapsed().as_millis() as i64;

    if report.failed.is_empty() {
        clear_undo_at(path);
    }
    Ok(report)
}

/// The app's undo, reading the record the last rename left behind.
pub fn undo_last_rename(confirmed: bool) -> Result<RenameReport, String> {
    undo_from(&undo_path(), confirmed)
}

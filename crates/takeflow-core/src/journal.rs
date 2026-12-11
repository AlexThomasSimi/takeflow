//! The write-ahead journal for a rename.
//!
//! A rename moves every file through a temporary name, so a process that dies
//! half way leaves files under names nothing else knows about. The plan is
//! written here before the first file moves, including the temporary name each
//! file passes through, so the next start can find those files and put their
//! names back.
//!
//! Restoring keeps the same guarantee as the rename and the undo: every file is
//! located and every original name is checked before the first one moves, and a
//! name taken again aborts the whole restore rather than overwriting it.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::model::{RenameFailure, RenameReport, RenamedPair};
use crate::rename::{path_exists, temp_path_for};
use crate::settings::config_dir;

pub const JOURNAL_FILE: &str = "rename-journal.json";

/// One file a rename was moving: the names either side, where it ends up, and the
/// temporary name it passes through on the way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalEntry {
    pub from: String,
    pub to: String,
    /// The full path the file has once the rename finishes.
    pub path: String,
    /// The temporary name in between, which is what an interrupted run leaves on
    /// disk.
    pub temp: String,
    /// The `.txt` written beside the take, when it had one: notes follow the name
    /// they belong to, so a restore has to move them too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidecar: Option<JournalSidecar>,
}

/// The sidecar of one take: where it is now, where it should end up, and the
/// temporary name it passes through with the video.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalSidecar {
    pub from: String,
    pub to: String,
    pub temp: String,
}

/// The text file written beside a take, by convention `<take>.txt`.
pub fn sidecar_of(video: &Path) -> PathBuf {
    video.with_extension("txt")
}

/// What a rename was about to do, written down before it did any of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameJournal {
    pub folder: String,
    pub entries: Vec<JournalEntry>,
    pub started_at_ms: i64,
}

pub fn journal_path() -> PathBuf {
    config_dir().join(JOURNAL_FILE)
}

/// Writes the journal before the rename starts. A failure here is the rename's
/// failure too: moving files without a record is what this exists to prevent.
pub fn save_journal_to(path: &Path, folder: &Path, entries: &[JournalEntry]) -> Result<(), String> {
    if entries.is_empty() {
        return Ok(());
    }

    let journal =
        RenameJournal { folder: folder.to_string_lossy().to_string(), entries: entries.to_vec(), started_at_ms: chrono::Utc::now().timestamp_millis() };
    let json = serde_json::to_string_pretty(&journal).map_err(|error| error.to_string())?;

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temp, format!("{json}\n")).map_err(|error| error.to_string())?;
    fs::rename(&temp, path).map_err(|error| error.to_string())
}

pub fn load_journal_from(path: &Path) -> Option<RenameJournal> {
    let raw = fs::read_to_string(path).ok()?;
    let parsed: RenameJournal = serde_json::from_str(&raw).ok()?;
    if parsed.entries.is_empty() || parsed.folder.trim().is_empty() {
        return None;
    }
    Some(parsed)
}

pub fn clear_journal_at(path: &Path) {
    let _ = fs::remove_file(path);
}

/// Whether two paths are the same file as far as a case-insensitive filesystem
/// is concerned, which is what a case-only rename looks like before it happens.
fn same_ignoring_case(left: &Path, right: &Path) -> bool {
    left.to_string_lossy().to_lowercase() == right.to_string_lossy().to_lowercase()
}

/// The name the take had before the interrupted rename.
fn original_of(entry: &JournalEntry) -> PathBuf {
    Path::new(&entry.path).parent().unwrap_or_else(|| Path::new(".")).join(&entry.from)
}

/// Where the file a journal names is right now: still under its temporary name,
/// already at its new name, or back at the name it started with.
fn placed(entry: &JournalEntry) -> Option<PathBuf> {
    let temp = PathBuf::from(&entry.temp);
    if path_exists(&temp) {
        return Some(temp);
    }
    let target = PathBuf::from(&entry.path);
    if path_exists(&target) {
        return Some(target);
    }
    let original = original_of(entry);
    path_exists(&original).then_some(original)
}

/// The names a restore would put back, for the card that asks about it. An error
/// here is exactly what would stop the restore, worded for the window.
pub fn preview_recovery(journal: &RenameJournal) -> Result<Vec<RenamedPair>, String> {
    let mut restore: Vec<RenamedPair> = Vec::new();
    for entry in &journal.entries {
        let original = original_of(entry);
        let Some(current) = placed(entry) else {
            return Err(format!("{} could not be found; nothing can be restored.", entry.from));
        };
        if same_ignoring_case(&current, &original) {
            continue;
        }
        if path_exists(&original) {
            return Err(format!("{} is taken again; nothing can be restored.", entry.from));
        }
        restore.push(RenamedPair { from: entry.to.clone(), to: entry.from.clone(), path: original.to_string_lossy().to_string() });
    }
    Ok(restore)
}

/// Puts back the names an interrupted rename was moving, all or nothing.
pub fn recover_from(path: &Path, confirmed: bool) -> Result<RenameReport, String> {
    if !confirmed {
        return Err("Restoring an interrupted rename requires explicit confirmation.".to_string());
    }

    let journal = load_journal_from(path).ok_or_else(|| "There is no interrupted rename to restore.".to_string())?;

    // Preflight: find every file and make sure no original name is held by
    // something else before the first one moves.
    let mut restore: Vec<(JournalEntry, PathBuf)> = Vec::new();
    let mut unchanged: usize = 0;
    for entry in &journal.entries {
        let original = original_of(entry);
        let Some(current) = placed(entry) else {
            return Err(format!("{} could not be found; nothing was restored.", entry.from));
        };
        if same_ignoring_case(&current, &original) {
            unchanged += 1;
            continue;
        }
        if path_exists(&original) {
            return Err(format!("{} is taken again; nothing was restored.", entry.from));
        }
        restore.push((entry.clone(), current));
    }

    let started = Instant::now();
    let mut report = RenameReport { renamed: Vec::new(), unchanged, failed: Vec::new(), finished_at_ms: 0, duration_ms: 0 };

    // Phase 1: out of whatever name the file has now, into a temporary one, so a
    // case-only restore or a swap cannot collide with itself.
    let mut staged: Vec<(JournalEntry, PathBuf, PathBuf, PathBuf)> = Vec::new();
    for (entry, current) in &restore {
        let temp = temp_path_for(current);
        match fs::rename(current, &temp) {
            Ok(()) => staged.push((entry.clone(), temp, original_of(entry), current.clone())),
            Err(error) => {
                report.failed.push(RenameFailure { path: current.to_string_lossy().to_string(), file_name: entry.to.clone(), error: error.to_string() })
            }
        }
    }

    // Phase 2: temporary names back to the names the takes had before.
    for (entry, temp, target, current) in staged {
        match fs::rename(&temp, &target) {
            Ok(()) => report.renamed.push(RenamedPair { from: entry.to.clone(), to: entry.from.clone(), path: target.to_string_lossy().to_string() }),
            Err(error) => {
                let _ = fs::rename(&temp, &current);
                report.failed.push(RenameFailure { path: target.to_string_lossy().to_string(), file_name: entry.from.clone(), error: error.to_string() });
            }
        }
    }

    report.finished_at_ms = chrono::Utc::now().timestamp_millis();
    report.duration_ms = started.elapsed().as_millis() as i64;

    // Sidecars follow best-effort: a note file is never deleted or overwritten,
    // and a name taken again is not worth failing the video restore over.
    for entry in &journal.entries {
        if let Some(sidecar) = &entry.sidecar {
            restore_sidecar(sidecar);
        }
    }

    // A restore that finished has nothing left for the next start to find; one
    // that failed keeps its journal so it can be tried again.
    if report.failed.is_empty() {
        clear_journal_at(path);
    }
    Ok(report)
}

/// Puts a sidecar back where its take's original name expects it, from either the
/// temporary name or the new one, without overwriting anything.
fn restore_sidecar(sidecar: &JournalSidecar) {
    let original = PathBuf::from(&sidecar.from);
    let named = PathBuf::from(&sidecar.to);
    for candidate in [&sidecar.temp, &sidecar.to] {
        let current = PathBuf::from(candidate);
        if !current.is_file() {
            continue;
        }
        if !path_exists(&original) {
            let _ = fs::rename(&current, &original);
        } else if current != named && !path_exists(&named) {
            let _ = fs::rename(&current, &named);
        }
        return;
    }
}

/// The app's restore, reading the journal the last rename left behind.
pub fn recover_interrupted_rename(confirmed: bool) -> Result<RenameReport, String> {
    recover_from(&journal_path(), confirmed)
}

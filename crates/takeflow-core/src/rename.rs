use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::journal::{clear_journal_at, load_journal_from, save_journal_to, sidecar_of, JournalEntry, JournalSidecar};
use crate::model::{
    is_video_extension, path_is_too_long, path_length_units, PlanConflict, PlanEntry, RenameFailure, RenameReport, RenamedPair, MAX_PATH_UNITS,
};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn path_exists(target: &Path) -> bool {
    fs::metadata(target).is_ok()
}

fn extension_with_dot(path: &Path) -> String {
    path.extension().map(|value| format!(".{}", value.to_string_lossy().to_lowercase())).unwrap_or_default()
}

pub fn temp_path_for(target: &Path) -> PathBuf {
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let extension = extension_with_dot(target);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|duration| duration.as_nanos()).unwrap_or(0);
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(".takeflow-tmp-{:x}{:x}{}", nanos, counter, extension))
}

fn file_name_of(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default()
}

/// Where an entry's file ends up: its own folder, under the planned name.
fn target_of(entry: &PlanEntry) -> PathBuf {
    let from = PathBuf::from(&entry.path);
    from.parent().unwrap_or_else(|| Path::new(".")).join(&entry.to)
}

/// The journal record for one entry, including the temporary name phase 1 will
/// use, so an interrupted run can be found and put back — and the take's `.txt`
/// sidecar, because notes have to follow the name they belong to.
fn journal_entry(entry: &PlanEntry) -> JournalEntry {
    let from = PathBuf::from(&entry.path);
    let target = target_of(entry);
    let source_sidecar = sidecar_of(&from);
    let sidecar = source_sidecar.is_file().then(|| JournalSidecar {
        from: source_sidecar.to_string_lossy().to_string(),
        to: sidecar_of(&target).to_string_lossy().to_string(),
        temp: temp_path_for(&source_sidecar).to_string_lossy().to_string(),
    });

    JournalEntry {
        from: entry.from.clone(),
        to: entry.to.clone(),
        path: target.to_string_lossy().to_string(),
        temp: temp_path_for(&from).to_string_lossy().to_string(),
        sidecar,
    }
}

/// Moves a take's sidecar to the temporary name the journal recorded. A failure
/// puts the video back too, so the entry moves nothing rather than leaving notes
/// beside a name that no longer exists.
fn stage_sidecar(sidecar: &JournalSidecar, video_temp: &Path, video_from: &Path) -> Result<(), String> {
    let from = PathBuf::from(&sidecar.from);
    if !from.is_file() {
        return Ok(());
    }
    match fs::rename(&from, PathBuf::from(&sidecar.temp)) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = fs::rename(video_temp, video_from);
            Err(format!("could not move its notes: {error}"))
        }
    }
}

/// Puts the sidecar under the take's new name. When that name is already taken,
/// the notes go back beside the old name instead of overwriting anything.
fn finish_sidecar(sidecar: &JournalSidecar) {
    let temp = PathBuf::from(&sidecar.temp);
    if !temp.is_file() {
        return;
    }
    let target = PathBuf::from(&sidecar.to);
    if path_exists(&target) {
        let _ = fs::rename(&temp, PathBuf::from(&sidecar.from));
    } else {
        let _ = fs::rename(&temp, &target);
    }
}

/// Puts a sidecar back beside the name its take had before the rename.
fn restore_sidecar(sidecar: &JournalSidecar) {
    for candidate in [&sidecar.temp, &sidecar.to] {
        let current = PathBuf::from(candidate);
        if current.is_file() {
            let _ = fs::rename(&current, PathBuf::from(&sidecar.from));
            return;
        }
    }
}

/// Renames files through temporary names so swaps and case-only changes cannot
/// collide. Only file names change: contents are never opened for writing.
/// Nothing that is not in the confirmed plan is touched.
///
/// A take's `<take>.txt` sidecar moves with it, because that file is where a
/// title lives and a rename that left it behind would silently orphan the title.
///
/// The journal goes to disk before the first file moves, and is cleared once
/// every file has reached its new name or gone back to its old one. A run that
/// is killed in between leaves the journal behind, which is what lets the next
/// start restore the names.
pub fn apply_rename_plan(journal: &Path, folder: &Path, entries: &[PlanEntry], confirmed: bool) -> Result<RenameReport, String> {
    if !confirmed {
        return Err("Renaming was not confirmed.".to_string());
    }
    // A journal on disk describes names that still have to be put back; renaming
    // on top of it would lose them.
    if load_journal_from(journal).is_some() {
        return Err("An earlier rename was interrupted. Restore its names before renaming again.".to_string());
    }

    let started = Instant::now();
    let actionable: Vec<&PlanEntry> = entries.iter().filter(|entry| entry.conflict == PlanConflict::None && entry.to != entry.from).collect();

    let mut report = RenameReport { renamed: Vec::new(), unchanged: entries.len() - actionable.len(), failed: Vec::new(), finished_at_ms: 0, duration_ms: 0 };

    let planned: Vec<JournalEntry> = actionable.iter().map(|entry| journal_entry(entry)).collect();
    if !planned.is_empty() {
        save_journal_to(journal, folder, &planned).map_err(|error| format!("Could not record the rename on disk ({error}); nothing was renamed."))?;
    }

    let mut staged: Vec<(&PlanEntry, &JournalEntry, PathBuf)> = Vec::new();

    // Phase 1: move every source to its recorded temporary name in the same
    // folder, sidecar included.
    for (entry, plan) in actionable.iter().zip(&planned) {
        let from = Path::new(&entry.path);
        let temp = PathBuf::from(&plan.temp);
        let outcome: Result<(), String> = (|| {
            if !is_video_extension(&extension_with_dot(from)) {
                return Err("Not a supported video file.".to_string());
            }
            let metadata = fs::metadata(from).map_err(|error| error.to_string())?;
            if !metadata.is_file() {
                return Err("Source is no longer a file.".to_string());
            }
            if file_name_of(from) != entry.from {
                return Err("Source name does not match the plan.".to_string());
            }
            fs::rename(from, &temp).map_err(|error| error.to_string())?;
            if let Some(sidecar) = &plan.sidecar {
                stage_sidecar(sidecar, &temp, from)?;
            }
            Ok(())
        })();

        match outcome {
            Ok(()) => staged.push((entry, plan, temp)),
            Err(error) => report.failed.push(RenameFailure { path: entry.path.clone(), file_name: entry.from.clone(), error }),
        }
    }

    // Phase 2: move each temporary name to its final name.
    for (entry, plan, temp) in staged {
        let from = PathBuf::from(&entry.path);
        let target = target_of(entry);

        let outcome: Result<(), String> = (|| {
            // The preview marks these too, but a plan can arrive from an agent or
            // a dialog opened before the folder moved, so the limit is enforced
            // again where it actually matters.
            if path_is_too_long(&target) {
                return Err(format!(
                    "The full path would be {} characters; Windows allows {}; kept the original name.",
                    path_length_units(&target),
                    MAX_PATH_UNITS - 1
                ));
            }
            if path_exists(&target) {
                // Roll back to the original name rather than overwrite anything.
                return Err(format!("{} already exists; kept the original name.", entry.to));
            }
            fs::rename(&temp, &target).map_err(|error| error.to_string())
        })();

        match outcome {
            Ok(()) => {
                if let Some(sidecar) = &plan.sidecar {
                    finish_sidecar(sidecar);
                }
                report.renamed.push(RenamedPair { from: entry.from.clone(), to: entry.to.clone(), path: target.to_string_lossy().to_string() });
            }
            Err(error) => {
                let _ = fs::rename(&temp, &from);
                if let Some(sidecar) = &plan.sidecar {
                    restore_sidecar(sidecar);
                }
                report.failed.push(RenameFailure { path: entry.path.clone(), file_name: entry.from.clone(), error });
            }
        }
    }

    report.finished_at_ms = chrono::Utc::now().timestamp_millis();
    report.duration_ms = started.elapsed().as_millis() as i64;

    // Every file is either renamed or back under its old name, so the next start
    // has nothing to restore.
    if !planned.is_empty() {
        clear_journal_at(journal);
    }
    Ok(report)
}

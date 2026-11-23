use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::model::{is_video_extension, PlanConflict, PlanEntry, RenameFailure, RenameReport, RenamedPair};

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

/// Renames files through temporary names so swaps and case-only changes cannot
/// collide. Only file names change: contents are never opened for writing.
/// Nothing that is not in the confirmed plan is touched.
pub fn apply_rename_plan(entries: &[PlanEntry], confirmed: bool) -> Result<RenameReport, String> {
    if !confirmed {
        return Err("Renaming was not confirmed.".to_string());
    }

    let started = Instant::now();
    let actionable: Vec<&PlanEntry> = entries.iter().filter(|entry| entry.conflict == PlanConflict::None && entry.to != entry.from).collect();

    let mut report = RenameReport { renamed: Vec::new(), unchanged: entries.len() - actionable.len(), failed: Vec::new(), finished_at_ms: 0, duration_ms: 0 };

    let mut staged: Vec<(&PlanEntry, PathBuf)> = Vec::new();

    // Phase 1: move every source to a unique temporary name in the same folder.
    for entry in &actionable {
        let from = Path::new(&entry.path);
        let outcome: Result<PathBuf, String> = (|| {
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
            let temp = temp_path_for(from);
            fs::rename(from, &temp).map_err(|error| error.to_string())?;
            Ok(temp)
        })();

        match outcome {
            Ok(temp) => staged.push((entry, temp)),
            Err(error) => report.failed.push(RenameFailure { path: entry.path.clone(), file_name: entry.from.clone(), error }),
        }
    }

    // Phase 2: move each temporary name to its final name.
    for (entry, temp) in staged {
        let from = PathBuf::from(&entry.path);
        let parent = from.parent().unwrap_or_else(|| Path::new("."));
        let target = parent.join(&entry.to);

        let outcome: Result<(), String> = (|| {
            if path_exists(&target) {
                // Roll back to the original name rather than overwrite anything.
                return Err(format!("{} already exists; kept the original name.", entry.to));
            }
            fs::rename(&temp, &target).map_err(|error| error.to_string())
        })();

        match outcome {
            Ok(()) => report.renamed.push(RenamedPair { from: entry.from.clone(), to: entry.to.clone(), path: target.to_string_lossy().to_string() }),
            Err(error) => {
                let _ = fs::rename(&temp, &from);
                report.failed.push(RenameFailure { path: entry.path.clone(), file_name: entry.from.clone(), error });
            }
        }
    }

    report.finished_at_ms = chrono::Utc::now().timestamp_millis();
    report.duration_ms = started.elapsed().as_millis() as i64;
    Ok(report)
}

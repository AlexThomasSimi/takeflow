use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Component, Path, PathBuf};

use crate::journal::journal_path;
use crate::model::{NumberingScope, PlanConflict, PlanEntry, Recording, RenamePlan, RenameReport};
use crate::naming::{build_plan, PreviewOptions};
use crate::rename::{apply_rename_plan, path_exists};

pub struct PlanOptions<'a> {
    pub template: &'a str,
    pub numbering: NumberingScope,
    pub gap_minutes: u32,
    pub only_paths: Option<Vec<String>>,
}

/// The scanned folder plus every folder a take lives in, so existing names are
/// read once per folder instead of once per take.
fn take_directories(folder: &Path, recordings: &[Recording]) -> BTreeSet<PathBuf> {
    std::iter::once(folder.to_path_buf())
        .chain(recordings.iter().filter_map(|recording| Path::new(&recording.path).parent()).map(Path::to_path_buf))
        .filter(|directory| directory.starts_with(folder))
        .collect()
}

pub fn preview_plan(folder: &Path, recordings: &[Recording], options: &PlanOptions<'_>) -> Result<RenamePlan, String> {
    if recordings.len() > 20_000 {
        return Err(format!("Too many recordings in one folder ({}).", recordings.len()));
    }

    let mut existing_names: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    for directory in take_directories(folder, recordings) {
        let names = std::fs::read_dir(&directory)
            .map_err(|error| format!("could not read {}: {error}", directory.display()))?
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        existing_names.insert(directory, names);
    }

    let only: Option<HashSet<String>> = options.only_paths.as_ref().map(|paths| paths.iter().cloned().collect());

    let mut plan = build_plan(
        recordings,
        &PreviewOptions {
            template: options.template,
            numbering: options.numbering,
            gap_minutes: options.gap_minutes,
            only_paths: only.as_ref(),
            existing_names: &existing_names,
        },
    );
    plan.folder = Some(folder.to_string_lossy().to_string());
    Ok(plan)
}

pub fn rename_with_plan(folder: &Path, recordings: &[Recording], options: &PlanOptions<'_>, confirmed: bool) -> Result<(RenamePlan, RenameReport), String> {
    if !confirmed {
        return Err("Renaming requires explicit confirmation.".to_string());
    }

    let plan = preview_plan(folder, recordings, options)?;
    if plan.conflicts > 0 {
        return Err(format!("Resolve {} filename conflict{} before renaming.", plan.conflicts, if plan.conflicts == 1 { "" } else { "s" }));
    }

    verify_entries(folder, &plan.entries)?;
    let report = apply_rename_plan(&journal_path(), folder, &plan.entries, true)?;
    Ok((plan, report))
}

/// Renames the entries of a plan that was already previewed, and leaves every
/// take with a conflict under the name it has now.
///
/// Nothing is rebuilt from the recordings, so the numbering the dialog showed is
/// the numbering that lands: a take that keeps its name does not shift the others.
/// `rename_with_plan` stays the strict path for callers that want the whole
/// folder refused while a single conflict exists.
pub fn rename_ready_entries(folder: &Path, plan: &RenamePlan, confirmed: bool) -> Result<RenameReport, String> {
    if !confirmed {
        return Err("Renaming requires explicit confirmation.".to_string());
    }
    if plan.folder.as_deref() != Some(folder.to_string_lossy().as_ref()) {
        return Err("Rename plan does not match the selected folder.".to_string());
    }
    let ready = plan.entries.iter().filter(|entry| entry.conflict == PlanConflict::None && entry.to != entry.from).count();
    if ready == 0 {
        return Err("Nothing to rename: every take has a conflict or already has its new name.".to_string());
    }

    verify_entries(folder, &plan.entries)?;
    apply_rename_plan(&journal_path(), folder, &plan.entries, true)
}

/// Re-checks every entry before anything moves: each one must still name its own
/// file inside the scanned folder — in it, or in a subfolder — and a take that
/// will move must still be there. The paths came from the scan, so this is
/// lexical; `..` is refused so a plan cannot climb out of the folder.
fn verify_entries<'a>(folder: &Path, entries: impl IntoIterator<Item = &'a PlanEntry>) -> Result<(), String> {
    for entry in entries {
        let path = Path::new(&entry.path);
        let inside = path.strip_prefix(folder).is_ok_and(|relative| !relative.components().any(|component| component == Component::ParentDir));
        let same_name = path.file_name().map(|name| name.to_string_lossy().to_string()).as_deref() == Some(entry.from.as_str());
        if !inside || !same_name {
            return Err("Rename plan does not match the selected folder.".to_string());
        }
        if entry.conflict != PlanConflict::None {
            continue;
        }
        if !path_exists(path) {
            return Err(format!("{} is no longer in the folder. Rescan and try again.", entry.from));
        }
    }
    Ok(())
}

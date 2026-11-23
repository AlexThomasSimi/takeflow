use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Component, Path, PathBuf};

use crate::model::{NumberingScope, PlanConflict, Recording, RenamePlan, RenameReport};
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

    // Re-verify every source still resolves inside the scanned folder — in it, or
    // in a subfolder — before touching it. The paths came from the scan, so this
    // is lexical; `..` is refused so a plan cannot climb out of the folder.
    for entry in &plan.entries {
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

    let report = apply_rename_plan(&plan.entries, true)?;
    Ok((plan, report))
}

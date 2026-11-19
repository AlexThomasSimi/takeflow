use std::collections::HashSet;
use std::path::Path;

use crate::model::{NumberingScope, PlanConflict, Recording, RenamePlan, RenameReport};
use crate::naming::{build_plan, PreviewOptions};
use crate::rename::{apply_rename_plan, path_exists};

pub struct PlanOptions<'a> {
    pub template: &'a str,
    pub numbering: NumberingScope,
    pub gap_minutes: u32,
    pub only_paths: Option<Vec<String>>,
}

pub fn preview_plan(folder: &Path, recordings: &[Recording], options: &PlanOptions<'_>) -> Result<RenamePlan, String> {
    if recordings.len() > 20_000 {
        return Err(format!("Too many recordings in one folder ({}).", recordings.len()));
    }

    let existing_names: Vec<String> = std::fs::read_dir(folder)
        .map_err(|error| format!("could not read {}: {error}", folder.display()))?
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();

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

    // Re-verify every source still resolves inside the scanned folder before touching it.
    for entry in &plan.entries {
        let path = Path::new(&entry.path);
        let same_parent = path.parent() == Some(folder);
        let same_name = path.file_name().map(|name| name.to_string_lossy().to_string()).as_deref() == Some(entry.from.as_str());
        if !same_parent || !same_name {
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

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Component, Path, PathBuf};

use crate::journal::journal_path;
use crate::model::{path_is_too_long, path_length_units, NumberingScope, PlanConflict, PlanEntry, Recording, RenamePlan, RenameReport, MAX_PATH_UNITS};
use crate::naming::{build_plan, sanitize_base_name, PreviewOptions};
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

/// Gives one take in an already-previewed plan a target name of its own, so a
/// take the template blocked can still move.
///
/// `base` is the name without the extension: a take keeps its own extension, so
/// pointing it at a name can never change what kind of file it is. The name has
/// to pass the same rules the plan builder applies — legal on Windows, short
/// enough for the folder it sits in, free on disk, and not claimed by another
/// entry of the plan — and nothing is changed when it does not.
pub fn retarget_entry(plan: &mut RenamePlan, path: &str, base: &str) -> Result<(), String> {
    let Some(folder) = plan.folder.clone() else {
        return Err("The plan does not name a folder.".to_string());
    };
    let folder = PathBuf::from(folder);
    let index = plan.entries.iter().position(|entry| entry.path == path).ok_or_else(|| "That take is not in this preview.".to_string())?;

    let ext = plan.entries[index].ext.clone();
    let typed = strip_extension(base.trim(), &ext);
    if typed.is_empty() {
        return Err("A name cannot be empty.".to_string());
    }
    if typed.chars().count() > 140 {
        return Err("That name is longer than 140 characters.".to_string());
    }
    // A typed name is taken as it is typed: sanitizing would silently rename the
    // take to something the user did not ask for.
    if sanitize_base_name(typed) != typed {
        return Err("Windows does not allow that name: avoid < > : \" / \\ | ? *, a trailing dot, and names like CON.".to_string());
    }

    let entry = &plan.entries[index];
    let to = format!("{typed}{ext}");
    let directory = Path::new(&entry.path).parent().map(Path::to_path_buf).unwrap_or_default();
    if !directory.starts_with(&folder) {
        return Err("Rename plan does not match the selected folder.".to_string());
    }
    let target = directory.join(&to);
    if path_is_too_long(&target) {
        return Err(format!("The full path would be {} characters; Windows allows {}.", path_length_units(&target), MAX_PATH_UNITS - 1));
    }

    // A case-only change names the same file, so the take's own name is not a
    // clash with itself.
    let target_key = to.to_lowercase();
    if target_key != entry.from.to_lowercase() {
        let names = std::fs::read_dir(&directory).map_err(|error| format!("could not read {}: {error}", directory.display()))?;
        for name in names.flatten() {
            if name.file_name().to_string_lossy().to_lowercase() == target_key {
                return Err(format!("{to} already exists."));
            }
        }
    }

    for other in plan.entries.iter() {
        if other.path == entry.path {
            continue;
        }
        if Path::new(&other.path).parent() == Some(directory.as_path()) && other.to.to_lowercase() == target_key {
            return Err(format!("{to} is already {}'s new name.", other.from));
        }
    }

    let entry = &mut plan.entries[index];
    entry.to = to;
    entry.conflict = if entry.to == entry.from { PlanConflict::Unchanged } else { PlanConflict::None };
    entry.detail = None;
    plan.conflicts =
        plan.entries.iter().filter(|entry| matches!(entry.conflict, PlanConflict::Exists | PlanConflict::Duplicate | PlanConflict::Invalid)).count();
    Ok(())
}

/// The first name at or after the one the template wanted that nothing else
/// claims: the name itself, then ` (2)`, ` (3)` and so on. This is the suggestion
/// the review opens on when a blocked take is clicked, so the common collision —
/// a take landing on a name the folder already holds — is one click instead of
/// typing. It suggests only: the name still goes through `retarget_entry`, which
/// re-checks it, and nothing moves without the dialog's confirmation.
pub fn free_variant(plan: &RenamePlan, path: &str) -> Result<String, String> {
    let Some(folder) = plan.folder.clone() else {
        return Err("The plan does not name a folder.".to_string());
    };
    let entry = plan.entries.iter().find(|entry| entry.path == path).ok_or_else(|| "That take is not in this preview.".to_string())?;
    let directory = Path::new(&entry.path).parent().map(Path::to_path_buf).unwrap_or_default();
    if !directory.starts_with(&folder) {
        return Err("Rename plan does not match the selected folder.".to_string());
    }

    let base = entry.to.strip_suffix(entry.ext.as_str()).unwrap_or(&entry.to);
    let taken: Vec<String> = std::fs::read_dir(&directory)
        .map_err(|error| format!("could not read {}: {error}", directory.display()))?
        .flatten()
        .map(|file| file.file_name().to_string_lossy().to_lowercase())
        .collect();
    let claimed: Vec<String> = plan
        .entries
        .iter()
        .filter(|other| other.path != entry.path && Path::new(&other.path).parent() == Some(directory.as_path()))
        .map(|other| other.to.to_lowercase())
        .collect();
    // The take's own current name is not in its own way: a case-only change is
    // the same file, which is also how `retarget_entry` reads it.
    let own = entry.from.to_lowercase();

    for suffix in 1..=99 {
        let candidate = if suffix == 1 { base.to_string() } else { format!("{base} ({suffix})") };
        let key = format!("{candidate}{}", entry.ext).to_lowercase();
        if (key != own && taken.contains(&key)) || claimed.contains(&key) || path_is_too_long(&directory.join(format!("{candidate}{}", entry.ext))) {
            continue;
        }
        return Ok(candidate);
    }
    Err("Every variant of that name is taken.".to_string())
}

/// Gives every take the plan still blocks its first free variant, so a folder
/// where most names collide does not need a click per take. Returns how many
/// takes were given a name; a take whose every variant is taken keeps its
/// conflict and is left for the user to name.
pub fn free_all_variants(plan: &mut RenamePlan) -> usize {
    let blocked: Vec<String> = plan
        .entries
        .iter()
        .filter(|entry| matches!(entry.conflict, PlanConflict::Exists | PlanConflict::Duplicate | PlanConflict::Invalid))
        .map(|entry| entry.path.clone())
        .collect();

    let mut resolved = 0;
    for path in blocked {
        if let Ok(base) = free_variant(plan, &path) {
            if retarget_entry(plan, &path, &base).is_ok() {
                resolved += 1;
            }
        }
    }
    resolved
}

/// The name without the take's extension, so typing `clip.mkv` back in does not
/// leave the take called `clip.mkv.mkv`.
fn strip_extension<'a>(name: &'a str, ext: &str) -> &'a str {
    match name.len().checked_sub(ext.len()) {
        Some(keep) if keep > 0 && name[keep..].eq_ignore_ascii_case(ext) => &name[..keep],
        _ => name,
    }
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

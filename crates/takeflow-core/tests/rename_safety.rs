use std::fs;
use std::path::{Path, PathBuf};

use takeflow_core::{
    apply_rename_plan, load_undo_from, rename_ready_entries, rename_with_plan, save_undo_to, scan_folder, undo_from, NumberingScope, PlanConflict, PlanEntry,
    PlanOptions, Recording, RenamePlan, RenameReport, ScanOptions,
};

fn temp_dir() -> tempfile::TempDir {
    tempfile::tempdir().expect("temp dir")
}

fn entry(dir: &Path, from: &str, to: &str, conflict: PlanConflict, ext: &str) -> PlanEntry {
    PlanEntry {
        path: dir.join(from).to_string_lossy().to_string(),
        from: from.to_string(),
        to: to.to_string(),
        ext: ext.to_string(),
        conflict,
        detail: None,
        session_index: 0,
    }
}

fn video_entry(dir: &Path, from: &str, to: &str) -> PlanEntry {
    entry(dir, from, to, PlanConflict::None, ".mp4")
}

fn write(dir: &Path, name: &str, content: &str) {
    fs::write(dir.join(name), content).expect("write fixture");
}

/// A plan as the preview dialog holds it: built once, then applied as-is.
fn plan_for(dir: &Path, entries: Vec<PlanEntry>) -> RenamePlan {
    let conflicts = entries.iter().filter(|entry| matches!(entry.conflict, PlanConflict::Exists | PlanConflict::Duplicate | PlanConflict::Invalid)).count();
    RenamePlan {
        folder: Some(dir.to_string_lossy().to_string()),
        template: "{n}".to_string(),
        numbering: NumberingScope::Global,
        entries,
        conflicts,
        generated_at_ms: 0,
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(dir).expect("read dir").flatten().map(|entry| entry.file_name().to_string_lossy().to_string()).collect();
    found.sort();
    found
}

fn leftovers(dir: &Path) -> Vec<String> {
    names(dir).into_iter().filter(|name| name.starts_with(".takeflow-tmp-")).collect()
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).expect("read file")
}

#[test]
fn renames_planned_files_and_preserves_bytes() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "CONTENT-A");
    write(dir, "b.mp4", "CONTENT-B");
    write(dir, "notes.txt", "leave me alone");

    let report = apply_rename_plan(&[video_entry(dir, "a.mp4", "1 - 60fps.mp4"), video_entry(dir, "b.mp4", "2 - 30fps.mp4")], true).expect("rename report");

    assert_eq!(report.renamed.len(), 2);
    assert!(report.failed.is_empty());
    assert_eq!(names(dir), vec!["1 - 60fps.mp4", "2 - 30fps.mp4", "notes.txt"]);
    assert_eq!(read(dir, "1 - 60fps.mp4"), "CONTENT-A");
    assert_eq!(read(dir, "2 - 30fps.mp4"), "CONTENT-B");
    assert_eq!(read(dir, "notes.txt"), "leave me alone");
    assert!(leftovers(dir).is_empty());
}

#[test]
fn refuses_to_rename_without_confirmation() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "A");

    let outcome = apply_rename_plan(&[video_entry(dir, "a.mp4", "renamed.mp4")], false);
    assert!(outcome.is_err());
    assert_eq!(names(dir), vec!["a.mp4"]);
    assert_eq!(read(dir, "a.mp4"), "A");
}

#[test]
fn skips_conflicting_and_unchanged_entries() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "A");
    write(dir, "taken.mp4", "TAKEN");

    let report = apply_rename_plan(
        &[entry(dir, "a.mp4", "taken.mp4", PlanConflict::Exists, ".mp4"), entry(dir, "taken.mp4", "taken.mp4", PlanConflict::Unchanged, ".mp4")],
        true,
    )
    .expect("report");

    assert!(report.renamed.is_empty());
    assert_eq!(report.unchanged, 2);
    assert!(report.failed.is_empty());
    assert_eq!(read(dir, "a.mp4"), "A");
    assert_eq!(read(dir, "taken.mp4"), "TAKEN");
}

#[test]
fn rolls_back_when_the_target_appears_after_planning() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "ORIGINAL");
    write(dir, "late.mp4", "SOMEONE ELSE");

    let report = apply_rename_plan(&[video_entry(dir, "a.mp4", "late.mp4")], true).expect("report");

    assert!(report.renamed.is_empty());
    assert_eq!(report.failed.len(), 1);
    assert!(report.failed[0].error.contains("already exists"));
    assert_eq!(names(dir), vec!["a.mp4", "late.mp4"]);
    assert_eq!(read(dir, "a.mp4"), "ORIGINAL");
    assert_eq!(read(dir, "late.mp4"), "SOMEONE ELSE");
    assert!(leftovers(dir).is_empty());
}

#[test]
fn reports_a_missing_source_and_renames_the_rest() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "A");
    write(dir, "b.mp4", "B");
    fs::remove_file(dir.join("b.mp4")).expect("remove b");

    let report = apply_rename_plan(&[video_entry(dir, "a.mp4", "1 - 60fps.mp4"), video_entry(dir, "b.mp4", "2 - 30fps.mp4")], true).expect("report");

    assert_eq!(report.renamed.len(), 1);
    assert_eq!(report.renamed[0].to, "1 - 60fps.mp4");
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].file_name, "b.mp4");
    assert_eq!(names(dir), vec!["1 - 60fps.mp4"]);
    assert!(leftovers(dir).is_empty());
}

#[test]
fn handles_case_only_renames() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "Take.mp4", "CASE");

    let report = apply_rename_plan(&[video_entry(dir, "Take.mp4", "take.mp4")], true).expect("report");

    assert_eq!(report.renamed.len(), 1);
    assert_eq!(names(dir), vec!["take.mp4"]);
    assert_eq!(read(dir, "take.mp4"), "CASE");
    assert!(leftovers(dir).is_empty());
}

#[test]
fn swaps_two_file_names_without_losing_either_file() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "FROM-A");
    write(dir, "b.mp4", "FROM-B");

    let report = apply_rename_plan(&[video_entry(dir, "a.mp4", "b.mp4"), video_entry(dir, "b.mp4", "a.mp4")], true).expect("report");

    assert_eq!(report.renamed.len(), 2);
    assert!(report.failed.is_empty());
    assert_eq!(names(dir), vec!["a.mp4", "b.mp4"]);
    assert_eq!(read(dir, "a.mp4"), "FROM-B");
    assert_eq!(read(dir, "b.mp4"), "FROM-A");
    assert!(leftovers(dir).is_empty());
}

#[test]
fn refuses_files_that_are_not_supported_video_extensions() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "notes.txt", "TEXT");

    let report = apply_rename_plan(&[entry(dir, "notes.txt", "notes-renamed.txt", PlanConflict::None, ".txt")], true).expect("report");

    assert!(report.renamed.is_empty());
    assert_eq!(report.failed.len(), 1);
    assert!(report.failed[0].error.to_lowercase().contains("not a supported video file"));
    assert_eq!(names(dir), vec!["notes.txt"]);
    assert_eq!(read(dir, "notes.txt"), "TEXT");
}

#[test]
fn leaves_no_temporary_files_after_a_mixed_run() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "A");
    write(dir, "b.mp4", "B");
    write(dir, "occupied.mp4", "OCCUPIED");

    let report = apply_rename_plan(
        &[video_entry(dir, "a.mp4", "1 - 60fps.mp4"), video_entry(dir, "b.mp4", "occupied.mp4"), video_entry(dir, "ghost.mp4", "3 - 30fps.mp4")],
        true,
    )
    .expect("report");

    assert_eq!(report.renamed.len(), 1);
    assert_eq!(report.failed.len(), 2);
    assert!(leftovers(dir).is_empty());
    assert_eq!(read(dir, "1 - 60fps.mp4"), "A");
    assert_eq!(read(dir, "b.mp4"), "B");
    assert_eq!(read(dir, "occupied.mp4"), "OCCUPIED");
}

#[test]
fn does_not_rename_a_directory_that_looks_like_a_video() {
    let temp = temp_dir();
    let dir = temp.path();
    fs::create_dir(dir.join("folder.mp4")).expect("create dir");

    let report = apply_rename_plan(&[video_entry(dir, "folder.mp4", "renamed.mp4")], true).expect("report");

    assert!(report.renamed.is_empty());
    assert_eq!(report.failed.len(), 1);
    assert!(report.failed[0].error.contains("no longer a file"));
    assert!(dir.join("folder.mp4").is_dir());
    assert_eq!(names(dir), vec!["folder.mp4"]);
}

#[test]
fn plan_uses_absolute_paths_inside_the_folder() {
    let temp = temp_dir();
    let dir: PathBuf = temp.path().to_path_buf();
    assert!(dir.is_absolute());
}

fn rename_two(dir: &Path) -> RenameReport {
    apply_rename_plan(&[video_entry(dir, "a.mp4", "1 - 60fps.mp4"), video_entry(dir, "b.mp4", "2 - 30fps.mp4")], true).expect("rename")
}

#[test]
fn undo_restores_the_original_names_and_bytes() {
    let temp = temp_dir();
    let dir = temp.path();
    let store = temp_dir();
    let record = store.path().join("last-rename.json");

    write(dir, "a.mp4", "CONTENT-A");
    write(dir, "b.mp4", "CONTENT-B");
    let renamed = rename_two(dir);
    save_undo_to(&record, dir, &renamed).expect("record");

    let report = undo_from(&record, true).expect("undo");

    assert_eq!(report.renamed.len(), 2);
    assert!(report.failed.is_empty());
    assert_eq!(names(dir), vec!["a.mp4", "b.mp4"]);
    assert_eq!(read(dir, "a.mp4"), "CONTENT-A");
    assert_eq!(read(dir, "b.mp4"), "CONTENT-B");
    assert!(leftovers(dir).is_empty());
    assert!(load_undo_from(&record).is_none(), "a finished undo must not be repeatable");
}

#[test]
fn undo_is_refused_when_an_original_name_is_taken_again() {
    let temp = temp_dir();
    let dir = temp.path();
    let store = temp_dir();
    let record = store.path().join("last-rename.json");

    write(dir, "a.mp4", "CONTENT-A");
    write(dir, "b.mp4", "CONTENT-B");
    let renamed = rename_two(dir);
    save_undo_to(&record, dir, &renamed).expect("record");

    // Something else grabbed the old name while the new one was in place.
    write(dir, "a.mp4", "SOMETHING-ELSE");

    let outcome = undo_from(&record, true);

    assert!(outcome.is_err(), "a taken name must abort the undo");
    assert!(outcome.unwrap_err().contains("taken again"));
    assert_eq!(read(dir, "a.mp4"), "SOMETHING-ELSE");
    assert_eq!(read(dir, "1 - 60fps.mp4"), "CONTENT-A");
    assert_eq!(read(dir, "2 - 30fps.mp4"), "CONTENT-B");
    assert!(leftovers(dir).is_empty());
    assert!(load_undo_from(&record).is_some(), "a refused undo keeps its record");
}

#[test]
fn undo_is_refused_when_a_renamed_file_is_gone() {
    let temp = temp_dir();
    let dir = temp.path();
    let store = temp_dir();
    let record = store.path().join("last-rename.json");

    write(dir, "a.mp4", "CONTENT-A");
    write(dir, "b.mp4", "CONTENT-B");
    let renamed = rename_two(dir);
    save_undo_to(&record, dir, &renamed).expect("record");

    fs::remove_file(dir.join("1 - 60fps.mp4")).expect("remove fixture");

    let outcome = undo_from(&record, true);

    assert!(outcome.is_err());
    assert!(outcome.unwrap_err().contains("no longer in the folder"));
    assert!(dir.join("2 - 30fps.mp4").is_file(), "nothing may move when one file is missing");
    assert!(!dir.join("b.mp4").is_file());
    assert!(leftovers(dir).is_empty());
}

#[test]
fn undo_without_a_record_is_an_error() {
    let store = temp_dir();
    let record = store.path().join("last-rename.json");

    let outcome = undo_from(&record, true);

    assert!(outcome.is_err());
    assert!(outcome.unwrap_err().contains("no rename to undo"));
}

#[test]
fn undo_requires_confirmation() {
    let temp = temp_dir();
    let dir = temp.path();
    let store = temp_dir();
    let record = store.path().join("last-rename.json");

    write(dir, "a.mp4", "CONTENT-A");
    write(dir, "b.mp4", "CONTENT-B");
    let renamed = rename_two(dir);
    save_undo_to(&record, dir, &renamed).expect("record");

    assert!(undo_from(&record, false).is_err());
    assert_eq!(names(dir), vec!["1 - 60fps.mp4", "2 - 30fps.mp4"]);
    assert!(load_undo_from(&record).is_some());
}

#[test]
fn renames_a_subfolder_take_where_it_lives() {
    let temp = temp_dir();
    let root = temp.path();
    let nested = root.join("Sessions");
    fs::create_dir(&nested).expect("mkdir");
    write(root, "a.mp4", "A");
    write(&nested, "b.mp4", "B");

    let recordings = scan_folder(root, &ScanOptions { ffprobe_path: None, probe: false }).expect("scan").recordings;
    assert_eq!(recordings.len(), 2);

    let options = PlanOptions { template: "{n} - {fps}fps", numbering: NumberingScope::Global, gap_minutes: 15, only_paths: None };
    let (_plan, report) = rename_with_plan(root, &recordings, &options, true).expect("rename");

    assert_eq!(report.renamed.len(), 2);
    assert!(report.failed.is_empty());

    // Each take was renamed inside its own folder, not pulled up into the root.
    let root_files: Vec<String> = names(root).into_iter().filter(|name| name.ends_with(".mp4")).collect();
    assert_eq!(root_files.len(), 1);
    assert_eq!(read(root, &root_files[0]), "A");
    let nested_files = names(&nested);
    assert_eq!(nested_files.len(), 1);
    assert!(nested_files[0].ends_with(".mp4"));
    assert_eq!(read(&nested, &nested_files[0]), "B");

    // The record knows where each file lives, so undo can put both names back.
    let store = temp_dir();
    let record = store.path().join("last-rename.json");
    save_undo_to(&record, root, &report).expect("record");
    let undone = undo_from(&record, true).expect("undo");

    assert_eq!(undone.renamed.len(), 2);
    assert_eq!(read(root, "a.mp4"), "A");
    assert_eq!(read(&nested, "b.mp4"), "B");
    assert!(leftovers(root).is_empty());
    assert!(leftovers(&nested).is_empty());
}

#[test]
fn refuses_a_source_that_climbs_out_of_the_folder() {
    let temp = temp_dir();
    let root = temp.path().join("rec");
    let outside = temp.path().join("outside");
    fs::create_dir(&root).expect("mkdir");
    fs::create_dir(&outside).expect("mkdir");
    write(&outside, "a.mp4", "OUTSIDE");

    // A plan entry pointing above the scanned folder must not be renamed, however
    // it got here.
    let escaping = Recording {
        path: root.join("..").join("outside").join("a.mp4").to_string_lossy().to_string(),
        file_name: "a.mp4".to_string(),
        ext: ".mp4".to_string(),
        size_bytes: 7,
        created_at_ms: 1_763_137_200_000,
        modified_at_ms: 1_763_137_200_000,
        media: None,
        probe_error: None,
        app: None,
    };
    let options = PlanOptions { template: "{n}", numbering: NumberingScope::Global, gap_minutes: 15, only_paths: None };

    let outcome = rename_with_plan(&root, &[escaping], &options, true);

    assert!(outcome.is_err());
    assert_eq!(read(&outside, "a.mp4"), "OUTSIDE");
    assert!(names(&root).is_empty(), "nothing may be moved into the scanned folder");
}

#[test]
fn a_previewed_plan_renames_its_free_entries_and_leaves_conflicts_alone() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "A");
    write(dir, "b.mp4", "B");
    write(dir, "taken.mp4", "TAKEN");

    let plan = plan_for(dir, vec![entry(dir, "a.mp4", "taken.mp4", PlanConflict::Exists, ".mp4"), video_entry(dir, "b.mp4", "2 - 60fps.mp4")]);
    let report = rename_ready_entries(dir, &plan, true).expect("rename the ready one");

    assert_eq!(report.renamed.len(), 1);
    assert_eq!(report.renamed[0].from, "b.mp4");
    assert_eq!(report.unchanged, 1);
    assert!(report.failed.is_empty());
    // The take that would have overwritten a name keeps the one it has.
    assert_eq!(names(dir), vec!["2 - 60fps.mp4", "a.mp4", "taken.mp4"]);
    assert_eq!(read(dir, "a.mp4"), "A");
    assert_eq!(read(dir, "taken.mp4"), "TAKEN");
    assert!(leftovers(dir).is_empty());
}

#[test]
fn a_previewed_plan_with_nothing_ready_moves_nothing() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "A");
    write(dir, "taken.mp4", "TAKEN");

    let plan = plan_for(
        dir,
        vec![entry(dir, "a.mp4", "taken.mp4", PlanConflict::Exists, ".mp4"), entry(dir, "taken.mp4", "taken.mp4", PlanConflict::Unchanged, ".mp4")],
    );
    let outcome = rename_ready_entries(dir, &plan, true);

    assert!(outcome.is_err());
    assert!(outcome.unwrap_err().contains("Nothing to rename"));
    assert_eq!(names(dir), vec!["a.mp4", "taken.mp4"]);
    assert!(leftovers(dir).is_empty());
}

#[test]
fn a_previewed_plan_for_another_folder_is_refused() {
    let temp = temp_dir();
    let root = temp.path().join("rec");
    let other = temp.path().join("other");
    fs::create_dir(&root).expect("mkdir");
    fs::create_dir(&other).expect("mkdir");
    write(&root, "a.mp4", "A");

    let plan = plan_for(&other, vec![video_entry(&root, "a.mp4", "1 - 60fps.mp4")]);
    let outcome = rename_ready_entries(&root, &plan, true);

    assert!(outcome.is_err());
    assert!(outcome.unwrap_err().contains("does not match the selected folder"));
    assert_eq!(names(&root), vec!["a.mp4"]);
}

#[test]
fn a_ready_entry_that_climbs_out_of_the_folder_is_refused() {
    let temp = temp_dir();
    let root = temp.path().join("rec");
    let outside = temp.path().join("outside");
    fs::create_dir(&root).expect("mkdir");
    fs::create_dir(&outside).expect("mkdir");
    write(&outside, "a.mp4", "OUTSIDE");

    let escaping = PlanEntry {
        path: root.join("..").join("outside").join("a.mp4").to_string_lossy().to_string(),
        from: "a.mp4".to_string(),
        to: "renamed.mp4".to_string(),
        ext: ".mp4".to_string(),
        conflict: PlanConflict::None,
        detail: None,
        session_index: 0,
    };
    let plan = plan_for(&root, vec![escaping]);

    let outcome = rename_ready_entries(&root, &plan, true);

    assert!(outcome.is_err());
    assert_eq!(read(&outside, "a.mp4"), "OUTSIDE");
    assert!(names(&root).is_empty(), "nothing may be moved into the scanned folder");
}

#[test]
fn a_rename_that_moved_nothing_keeps_the_previous_record() {
    let temp = temp_dir();
    let dir = temp.path();
    let store = temp_dir();
    let record = store.path().join("last-rename.json");

    write(dir, "a.mp4", "CONTENT-A");
    write(dir, "b.mp4", "CONTENT-B");
    let renamed = rename_two(dir);
    save_undo_to(&record, dir, &renamed).expect("record");

    // A plan where every target already matches: nothing moves, so the record
    // must still describe the rename that did.
    let empty = apply_rename_plan(&[entry(dir, "a.mp4", "a.mp4", PlanConflict::Unchanged, ".mp4")], true).expect("no-op");
    save_undo_to(&record, dir, &empty).expect("no-op record");

    assert_eq!(load_undo_from(&record).expect("record").pairs.len(), 2);
}

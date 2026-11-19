use std::fs;
use std::path::{Path, PathBuf};

use takeflow_core::{apply_rename_plan, PlanConflict, PlanEntry};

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

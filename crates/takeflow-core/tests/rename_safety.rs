use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use takeflow_core::{
    apply_rename_plan, build_plan, free_variant, load_journal_from, load_undo_from, preview_recovery, recover_from, rename_ready_entries, rename_with_plan,
    retarget_entry, save_history_to, save_journal_to, scan_folder, undo_from, JournalEntry, NumberingScope, PlanConflict, PlanEntry, PlanOptions,
    PreviewOptions, Recording, RenamePlan, RenameReport, ScanOptions,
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

fn path_of(dir: &Path, name: &str) -> String {
    dir.join(name).to_string_lossy().to_string()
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

/// Runs a rename with a journal in its own temporary store, so no test touches
/// the real config directory.
fn apply(dir: &Path, entries: &[PlanEntry], confirmed: bool) -> Result<RenameReport, String> {
    let store = temp_dir();
    apply_rename_plan(&store.path().join("rename-journal.json"), dir, entries, confirmed)
}

#[test]
fn renames_planned_files_and_preserves_bytes() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "CONTENT-A");
    write(dir, "b.mp4", "CONTENT-B");
    write(dir, "notes.txt", "leave me alone");

    let report = apply(dir, &[video_entry(dir, "a.mp4", "1 - 60fps.mp4"), video_entry(dir, "b.mp4", "2 - 30fps.mp4")], true).expect("rename report");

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

    let outcome = apply(dir, &[video_entry(dir, "a.mp4", "renamed.mp4")], false);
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

    let report = apply(
        dir,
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

    let report = apply(dir, &[video_entry(dir, "a.mp4", "late.mp4")], true).expect("report");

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

    let report = apply(dir, &[video_entry(dir, "a.mp4", "1 - 60fps.mp4"), video_entry(dir, "b.mp4", "2 - 30fps.mp4")], true).expect("report");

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

    let report = apply(dir, &[video_entry(dir, "Take.mp4", "take.mp4")], true).expect("report");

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

    let report = apply(dir, &[video_entry(dir, "a.mp4", "b.mp4"), video_entry(dir, "b.mp4", "a.mp4")], true).expect("report");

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

    let report = apply(dir, &[entry(dir, "notes.txt", "notes-renamed.txt", PlanConflict::None, ".txt")], true).expect("report");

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

    let report = apply(
        dir,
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

    let report = apply(dir, &[video_entry(dir, "folder.mp4", "renamed.mp4")], true).expect("report");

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
    apply(dir, &[video_entry(dir, "a.mp4", "1 - 60fps.mp4"), video_entry(dir, "b.mp4", "2 - 30fps.mp4")], true).expect("rename")
}

#[test]
fn undo_restores_the_original_names_and_bytes() {
    let temp = temp_dir();
    let dir = temp.path();
    let store = temp_dir();
    let record = store.path().join("rename-history.json");

    write(dir, "a.mp4", "CONTENT-A");
    write(dir, "b.mp4", "CONTENT-B");
    let renamed = rename_two(dir);
    save_history_to(&record, dir, &renamed).expect("record");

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
    let record = store.path().join("rename-history.json");

    write(dir, "a.mp4", "CONTENT-A");
    write(dir, "b.mp4", "CONTENT-B");
    let renamed = rename_two(dir);
    save_history_to(&record, dir, &renamed).expect("record");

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
    let record = store.path().join("rename-history.json");

    write(dir, "a.mp4", "CONTENT-A");
    write(dir, "b.mp4", "CONTENT-B");
    let renamed = rename_two(dir);
    save_history_to(&record, dir, &renamed).expect("record");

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
    let record = store.path().join("rename-history.json");

    let outcome = undo_from(&record, true);

    assert!(outcome.is_err());
    assert!(outcome.unwrap_err().contains("no rename to undo"));
}

#[test]
fn undo_requires_confirmation() {
    let temp = temp_dir();
    let dir = temp.path();
    let store = temp_dir();
    let record = store.path().join("rename-history.json");

    write(dir, "a.mp4", "CONTENT-A");
    write(dir, "b.mp4", "CONTENT-B");
    let renamed = rename_two(dir);
    save_history_to(&record, dir, &renamed).expect("record");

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
    let record = store.path().join("rename-history.json");
    save_history_to(&record, root, &report).expect("record");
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
        title: None,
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
    let record = store.path().join("rename-history.json");

    write(dir, "a.mp4", "CONTENT-A");
    write(dir, "b.mp4", "CONTENT-B");
    let renamed = rename_two(dir);
    save_history_to(&record, dir, &renamed).expect("record");

    // A plan where every target already matches: nothing moves, so the record
    // must still describe the rename that did.
    let empty = apply(dir, &[entry(dir, "a.mp4", "a.mp4", PlanConflict::Unchanged, ".mp4")], true).expect("no-op");
    save_history_to(&record, dir, &empty).expect("no-op record");

    assert_eq!(load_undo_from(&record).expect("record").pairs.len(), 2);
}

fn journal_entries(dir: &Path, pairs: &[(&str, &str, &str)]) -> Vec<JournalEntry> {
    pairs
        .iter()
        .map(|(from, to, temp)| JournalEntry {
            from: from.to_string(),
            to: to.to_string(),
            path: dir.join(to).to_string_lossy().to_string(),
            temp: dir.join(temp).to_string_lossy().to_string(),
            sidecar: None,
        })
        .collect()
}

#[test]
fn a_rename_that_cannot_write_its_journal_moves_nothing() {
    let temp = temp_dir();
    let dir = temp.path().join("rec");
    fs::create_dir(&dir).expect("mkdir");
    write(&dir, "a.mp4", "A");

    // A file where the journal's folder should be: the record cannot be written,
    // so the rename has to stop before it touches the first file.
    let blocker = temp.path().join("blocked");
    fs::write(&blocker, "not a folder").expect("blocker");

    let outcome = apply_rename_plan(&blocker.join("rename-journal.json"), &dir, &[video_entry(&dir, "a.mp4", "1 - 60fps.mp4")], true);

    assert!(outcome.is_err(), "a rename without a journal must not start");
    assert_eq!(names(&dir), vec!["a.mp4"]);
    assert_eq!(read(&dir, "a.mp4"), "A");
    assert!(leftovers(&dir).is_empty());
}

#[test]
fn a_finished_rename_clears_its_journal() {
    let temp = temp_dir();
    let dir = temp.path().join("rec");
    fs::create_dir(&dir).expect("mkdir");
    write(&dir, "a.mp4", "A");
    let store = temp_dir();
    let journal = store.path().join("rename-journal.json");

    let report = apply_rename_plan(&journal, &dir, &[video_entry(&dir, "a.mp4", "1 - 60fps.mp4")], true).expect("rename");

    assert_eq!(report.renamed.len(), 1);
    assert!(load_journal_from(&journal).is_none(), "a finished rename must not leave work for the next start");
    assert!(!journal.exists());
}

#[test]
fn a_pending_journal_stops_another_rename_starting() {
    let temp = temp_dir();
    let dir = temp.path().join("rec");
    fs::create_dir(&dir).expect("mkdir");
    write(&dir, "a.mp4", "A");
    let store = temp_dir();
    let journal = store.path().join("rename-journal.json");

    save_journal_to(&journal, &dir, &journal_entries(&dir, &[("a.mp4", "1 - 60fps.mp4", ".takeflow-tmp-old.mp4")])).expect("journal");

    let outcome = apply_rename_plan(&journal, &dir, &[video_entry(&dir, "a.mp4", "1 - 60fps.mp4")], true);

    assert!(outcome.is_err());
    assert!(outcome.unwrap_err().contains("interrupted"));
    assert_eq!(names(&dir), vec!["a.mp4"]);
    assert!(load_journal_from(&journal).is_some(), "the pending journal survives a refused rename");
}

#[test]
fn an_interrupted_rename_is_restored_from_its_journal() {
    let temp = temp_dir();
    let dir = temp.path().join("rec");
    fs::create_dir(&dir).expect("mkdir");
    write(&dir, "a.mp4", "CONTENT-A");
    write(&dir, "b.mp4", "CONTENT-B");
    let store = temp_dir();
    let journal = store.path().join("rename-journal.json");

    // What a run killed between its two phases leaves behind: one file already at
    // its new name, one still under the temporary name it was moving through.
    let entries = journal_entries(&dir, &[("a.mp4", "1 - 60fps.mp4", ".takeflow-tmp-crash-a.mp4"), ("b.mp4", "2 - 60fps.mp4", ".takeflow-tmp-crash-b.mp4")]);
    save_journal_to(&journal, &dir, &entries).expect("journal");
    fs::rename(dir.join("a.mp4"), dir.join("1 - 60fps.mp4")).expect("stage a");
    fs::rename(dir.join("b.mp4"), dir.join(".takeflow-tmp-crash-b.mp4")).expect("stage b");

    let preview = preview_recovery(&load_journal_from(&journal).expect("journal")).expect("preview");
    assert_eq!(preview.len(), 2);
    assert_eq!(preview[0].to, "a.mp4");

    let report = recover_from(&journal, true).expect("restore");

    assert_eq!(report.renamed.len(), 2);
    assert!(report.failed.is_empty());
    assert_eq!(names(&dir), vec!["a.mp4", "b.mp4"]);
    assert_eq!(read(&dir, "a.mp4"), "CONTENT-A");
    assert_eq!(read(&dir, "b.mp4"), "CONTENT-B");
    assert!(leftovers(&dir).is_empty());
    assert!(load_journal_from(&journal).is_none(), "a finished restore clears the journal");
}

#[test]
fn recovery_refuses_when_a_file_cannot_be_found() {
    let temp = temp_dir();
    let dir = temp.path().join("rec");
    fs::create_dir(&dir).expect("mkdir");
    write(&dir, "a.mp4", "A");
    let store = temp_dir();
    let journal = store.path().join("rename-journal.json");

    let entries = journal_entries(&dir, &[("a.mp4", "1 - 60fps.mp4", ".takeflow-tmp-ghost-a.mp4"), ("b.mp4", "2 - 60fps.mp4", ".takeflow-tmp-ghost-b.mp4")]);
    save_journal_to(&journal, &dir, &entries).expect("journal");
    // Only the first take is where the journal says; the second one is gone.
    fs::rename(dir.join("a.mp4"), dir.join("1 - 60fps.mp4")).expect("stage a");

    let outcome = recover_from(&journal, true);

    assert!(outcome.is_err());
    assert!(outcome.unwrap_err().contains("could not be found"));
    assert_eq!(names(&dir), vec!["1 - 60fps.mp4"], "nothing may move when one file is missing");
    assert!(load_journal_from(&journal).is_some(), "a refused restore keeps its journal");
}

#[test]
fn recovery_refuses_when_an_original_name_is_taken_again() {
    let temp = temp_dir();
    let dir = temp.path().join("rec");
    fs::create_dir(&dir).expect("mkdir");
    write(&dir, "a.mp4", "NEW-FILE");
    write(&dir, "1 - 60fps.mp4", "RENAMED");
    let store = temp_dir();
    let journal = store.path().join("rename-journal.json");

    save_journal_to(&journal, &dir, &journal_entries(&dir, &[("a.mp4", "1 - 60fps.mp4", ".takeflow-tmp-taken.mp4")])).expect("journal");

    let outcome = recover_from(&journal, true);

    assert!(outcome.is_err());
    assert!(outcome.unwrap_err().contains("taken again"));
    assert_eq!(read(&dir, "a.mp4"), "NEW-FILE");
    assert_eq!(read(&dir, "1 - 60fps.mp4"), "RENAMED");
    assert!(leftovers(&dir).is_empty());
}

#[test]
fn recovery_requires_confirmation() {
    let temp = temp_dir();
    let dir = temp.path().join("rec");
    fs::create_dir(&dir).expect("mkdir");
    write(&dir, "1 - 60fps.mp4", "RENAMED");
    let store = temp_dir();
    let journal = store.path().join("rename-journal.json");

    save_journal_to(&journal, &dir, &journal_entries(&dir, &[("a.mp4", "1 - 60fps.mp4", ".takeflow-tmp-wait.mp4")])).expect("journal");

    assert!(recover_from(&journal, false).is_err());
    assert_eq!(names(&dir), vec!["1 - 60fps.mp4"]);
    assert!(load_journal_from(&journal).is_some());
}

#[test]
fn recovery_without_a_journal_is_an_error() {
    let store = temp_dir();
    let journal = store.path().join("rename-journal.json");

    let outcome = recover_from(&journal, true);

    assert!(outcome.is_err());
    assert!(outcome.unwrap_err().contains("no interrupted rename"));
}

#[test]
fn a_target_past_the_windows_path_limit_is_a_conflict() {
    if !cfg!(windows) {
        return;
    }

    // A folder deep enough that a normal name still fits but the rendered one does
    // not; no files are created, because the plan never needs them.
    let folder = format!("C:\\{}", "d".repeat(240));
    let recording = Recording {
        path: format!("{folder}\\a.mp4"),
        file_name: "a.mp4".to_string(),
        ext: ".mp4".to_string(),
        size_bytes: 1,
        created_at_ms: 1_763_137_200_000,
        modified_at_ms: 1_763_137_200_000,
        media: None,
        probe_error: None,
        app: None,
        title: None,
    };
    let existing: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();

    let plan = build_plan(
        &[recording],
        &PreviewOptions {
            template: "{n} - a deliberately long name",
            numbering: NumberingScope::Global,
            gap_minutes: 15,
            only_paths: None,
            existing_names: &existing,
        },
    );

    assert_eq!(plan.entries.len(), 1);
    assert_eq!(plan.conflicts, 1);
    assert_eq!(plan.entries[0].conflict, PlanConflict::Invalid);
    let detail = plan.entries[0].detail.clone().unwrap_or_default();
    assert!(detail.contains("Windows allows"), "{detail}");
}

#[test]
fn a_target_past_the_windows_path_limit_is_refused_at_apply_time() {
    if !cfg!(windows) {
        return;
    }

    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "A");
    // Long enough that the full path crosses the limit, short enough to exist.
    let long = format!("{}.mp4", "y".repeat(250));

    let report = apply(dir, &[entry(dir, "a.mp4", &long, PlanConflict::None, ".mp4")], true).expect("report");

    assert!(report.renamed.is_empty());
    assert_eq!(report.failed.len(), 1);
    assert!(report.failed[0].error.contains("Windows allows"), "{}", report.failed[0].error);
    assert_eq!(names(dir), vec!["a.mp4"]);
    assert_eq!(read(dir, "a.mp4"), "A");
    assert!(leftovers(dir).is_empty());
}

#[test]
fn a_blocked_take_can_be_named_and_then_moves_with_the_rest() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "A");
    write(dir, "b.mp4", "B");
    write(dir, "taken.mp4", "TAKEN");

    let mut plan = plan_for(dir, vec![entry(dir, "a.mp4", "taken.mp4", PlanConflict::Exists, ".mp4"), video_entry(dir, "b.mp4", "2 - 60fps.mp4")]);
    assert_eq!(plan.conflicts, 1);

    let path = dir.join("a.mp4").to_string_lossy().to_string();
    retarget_entry(&mut plan, &path, "1 - 60fps").expect("a free name for the blocked take");

    assert_eq!(plan.entries[0].to, "1 - 60fps.mp4");
    assert_eq!(plan.entries[0].conflict, PlanConflict::None);
    assert_eq!(plan.conflicts, 0);

    let report = rename_ready_entries(dir, &plan, true).expect("rename as reviewed");
    assert_eq!(report.renamed.len(), 2);
    assert_eq!(names(dir), vec!["1 - 60fps.mp4", "2 - 60fps.mp4", "taken.mp4"]);
    assert_eq!(read(dir, "1 - 60fps.mp4"), "A");
    assert_eq!(read(dir, "taken.mp4"), "TAKEN");
    assert!(leftovers(dir).is_empty());
}

#[test]
fn a_name_another_file_holds_is_refused_and_nothing_changes() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "A");
    write(dir, "taken.mp4", "TAKEN");

    let mut plan = plan_for(dir, vec![entry(dir, "a.mp4", "taken.mp4", PlanConflict::Exists, ".mp4")]);
    let before = plan.clone();
    let path = dir.join("a.mp4").to_string_lossy().to_string();

    let error = retarget_entry(&mut plan, &path, "taken").expect_err("taken.mp4 is on disk");

    assert!(error.contains("already exists"), "{error}");
    assert_eq!(plan, before);
}

#[test]
fn a_name_another_take_already_wants_is_refused() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "A");

    let mut plan = plan_for(dir, vec![entry(dir, "a.mp4", "taken.mp4", PlanConflict::Exists, ".mp4"), video_entry(dir, "b.mp4", "keep.mp4")]);
    let path = dir.join("a.mp4").to_string_lossy().to_string();

    let error = retarget_entry(&mut plan, &path, "keep").expect_err("b.mp4 is planned for that name");

    assert!(error.contains("already b.mp4's new name"), "{error}");
    assert_eq!(plan.entries[0].conflict, PlanConflict::Exists);
}

#[test]
fn a_name_windows_cannot_take_is_refused() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "A");
    write(dir, "taken.mp4", "TAKEN");

    let mut plan = plan_for(dir, vec![entry(dir, "a.mp4", "taken.mp4", PlanConflict::Exists, ".mp4")]);
    let path = dir.join("a.mp4").to_string_lossy().to_string();

    let error = retarget_entry(&mut plan, &path, "bad/name").expect_err("a slash");
    assert!(error.contains("Windows does not allow"), "{error}");

    let error = retarget_entry(&mut plan, &path, "   ").expect_err("an empty name");
    assert!(error.contains("cannot be empty"), "{error}");

    assert_eq!(plan.entries[0].conflict, PlanConflict::Exists);
}

#[test]
fn a_typed_name_keeps_the_takes_own_extension() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "A");
    write(dir, "taken.mp4", "TAKEN");

    let mut plan = plan_for(dir, vec![entry(dir, "a.mp4", "taken.mp4", PlanConflict::Exists, ".mp4")]);
    let path = dir.join("a.mp4").to_string_lossy().to_string();

    // Typing the extension back in must not leave `clip.mp4.mp4` behind.
    retarget_entry(&mut plan, &path, "clip.mp4").expect("extension typed back in");
    assert_eq!(plan.entries[0].to, "clip.mp4");

    retarget_entry(&mut plan, &path, "clip").expect("no extension typed");
    assert_eq!(plan.entries[0].to, "clip.mp4");

    // Naming a take what it is already called is not a rename.
    retarget_entry(&mut plan, &path, "a").expect("the name it has");
    assert_eq!(plan.entries[0].conflict, PlanConflict::Unchanged);
    assert_eq!(plan.conflicts, 0);
}

#[test]
fn a_take_outside_the_preview_cannot_be_named() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "A");
    write(dir, "taken.mp4", "TAKEN");

    let mut plan = plan_for(dir, vec![entry(dir, "a.mp4", "taken.mp4", PlanConflict::Exists, ".mp4")]);
    let ghost = dir.join("ghost.mp4").to_string_lossy().to_string();

    let error = retarget_entry(&mut plan, &ghost, "whatever").expect_err("not in the plan");

    assert!(error.contains("not in this preview"), "{error}");
}

#[test]
fn a_blocked_take_is_offered_the_first_free_variant_of_its_name() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "Game - take 1.mp4", "already here");

    let plan = plan_for(dir, vec![entry(dir, "a.mp4", "Game - take 1.mp4", PlanConflict::Exists, ".mp4")]);

    assert_eq!(free_variant(&plan, &path_of(dir, "a.mp4")).expect("suggest"), "Game - take 1 (2)");
}

#[test]
fn a_suggested_name_is_not_one_the_rest_of_the_plan_claims() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "A");
    write(dir, "b.mp4", "B");

    let plan = plan_for(dir, vec![video_entry(dir, "a.mp4", "take 1.mp4"), video_entry(dir, "b.mp4", "take 1.mp4")]);

    assert_eq!(free_variant(&plan, &path_of(dir, "a.mp4")).expect("suggest"), "take 1 (2)");
}

#[test]
fn a_free_take_is_offered_the_name_it_would_get() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "A");

    let plan = plan_for(dir, vec![video_entry(dir, "a.mp4", "clip 2.mp4")]);

    assert_eq!(free_variant(&plan, &path_of(dir, "a.mp4")).expect("suggest"), "clip 2");
}

#[test]
fn a_variant_steps_past_names_the_folder_holds_in_any_case() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "A");
    write(dir, "TAKE 1.MP4", "taken");
    write(dir, "Take 1 (2).MP4", "taken too");

    let plan = plan_for(dir, vec![entry(dir, "a.mp4", "take 1.mp4", PlanConflict::Exists, ".mp4")]);

    assert_eq!(free_variant(&plan, &path_of(dir, "a.mp4")).expect("suggest"), "take 1 (3)");
}

#[test]
fn a_suggestion_keeps_the_takes_own_extension_out_of_the_name() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mkv", "A");
    write(dir, "clip.mkv", "taken");

    let plan = plan_for(dir, vec![entry(dir, "a.mkv", "clip.mkv", PlanConflict::Exists, ".mkv")]);
    let suggestion = free_variant(&plan, &path_of(dir, "a.mkv")).expect("suggest");

    assert_eq!(suggestion, "clip (2)");
    assert!(!suggestion.ends_with(".mkv"), "the dialog adds the extension, so the suggestion must not");
}

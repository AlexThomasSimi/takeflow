//! A take's `.txt` notes move with it, come back with an undo, and never
//! overwrite someone else's notes. The bulk conflict fix is covered here too,
//! because it is the same "give this take a free name" rule applied in a loop.

use std::fs;
use std::path::Path;

use takeflow_core::{
    apply_rename_plan, free_all_variants, recover_from, save_history_to, save_journal_to, undo_from, JournalEntry, JournalSidecar, NumberingScope,
    PlanConflict, PlanEntry, RenamePlan, RenameReport,
};

fn temp_dir() -> tempfile::TempDir {
    tempfile::tempdir().expect("temp dir")
}

fn write(dir: &Path, name: &str, content: &str) {
    fs::write(dir.join(name), content).expect("write fixture");
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).expect("read fixture")
}

fn names(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(dir).expect("read dir").flatten().map(|entry| entry.file_name().to_string_lossy().to_string()).collect();
    found.sort();
    found
}

fn entry(dir: &Path, from: &str, to: &str) -> PlanEntry {
    PlanEntry {
        path: dir.join(from).to_string_lossy().to_string(),
        from: from.to_string(),
        to: to.to_string(),
        ext: Path::new(from).extension().map(|ext| format!(".{}", ext.to_string_lossy())).unwrap_or_default(),
        conflict: PlanConflict::None,
        detail: None,
        session_index: 0,
    }
}

fn apply(dir: &Path, entries: &[PlanEntry]) -> RenameReport {
    let store = temp_dir();
    apply_rename_plan(&store.path().join("rename-journal.json"), dir, entries, true).expect("rename")
}

fn plan(dir: &Path, entries: Vec<PlanEntry>) -> RenamePlan {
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

#[test]
fn a_sidecar_moves_with_its_take_and_comes_back_on_undo() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "CONTENT-A");
    write(dir, "a.txt", "Boss fight, phase two");

    let report = apply(dir, &[entry(dir, "a.mp4", "1 - 60fps.mp4")]);
    assert_eq!(names(dir), vec!["1 - 60fps.mp4", "1 - 60fps.txt"], "the notes follow the name");
    assert_eq!(read(dir, "1 - 60fps.txt"), "Boss fight, phase two");
    assert_eq!(report.renamed.len(), 1);

    let store = temp_dir();
    let history = store.path().join("rename-history.json");
    save_history_to(&history, dir, &report).expect("history");
    undo_from(&history, true).expect("undo");
    assert_eq!(names(dir), vec!["a.mp4", "a.txt"], "undo brings the notes back too");
    assert_eq!(read(dir, "a.txt"), "Boss fight, phase two");
}

#[test]
fn a_sidecar_name_that_is_taken_is_left_alone_rather_than_overwritten() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "A");
    write(dir, "a.txt", "A's notes");
    write(dir, "c.txt", "someone else's notes");

    apply(dir, &[entry(dir, "a.mp4", "c.mp4")]);
    assert_eq!(read(dir, "a.txt"), "A's notes", "the notes stay beside their old name rather than being lost");
    assert_eq!(read(dir, "c.txt"), "someone else's notes", "an existing file is never overwritten");
    assert_eq!(read(dir, "c.mp4"), "A");
}

#[test]
fn a_take_without_notes_renames_exactly_as_before() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "A");

    apply(dir, &[entry(dir, "a.mp4", "1.mp4")]);
    assert_eq!(names(dir), vec!["1.mp4"]);
}

#[test]
fn an_interrupted_rename_puts_the_notes_back_with_the_name() {
    let temp = temp_dir();
    let dir = temp.path();
    // A run killed between its two phases: the take and its notes are both under
    // the temporary names the journal recorded, and the original names are free.
    write(dir, ".takeflow-tmp-a.mp4", "CONTENT-A");
    write(dir, ".takeflow-tmp-a.txt", "Boss fight");

    let entry = JournalEntry {
        from: "a.mp4".to_string(),
        to: "1.mp4".to_string(),
        path: dir.join("1.mp4").to_string_lossy().to_string(),
        temp: dir.join(".takeflow-tmp-a.mp4").to_string_lossy().to_string(),
        sidecar: Some(JournalSidecar {
            from: dir.join("a.txt").to_string_lossy().to_string(),
            to: dir.join("1.txt").to_string_lossy().to_string(),
            temp: dir.join(".takeflow-tmp-a.txt").to_string_lossy().to_string(),
        }),
    };
    let journal = dir.join("rename-journal.json");
    save_journal_to(&journal, dir, &[entry]).expect("journal");

    recover_from(&journal, true).expect("recover");
    assert_eq!(names(dir), vec!["a.mp4", "a.txt"]);
    assert_eq!(read(dir, "a.txt"), "Boss fight");
    assert!(!journal.exists(), "a finished restore clears its journal");
}

#[test]
fn one_call_gives_every_blocked_take_a_free_name() {
    let temp = temp_dir();
    let dir = temp.path();
    write(dir, "a.mp4", "A");
    write(dir, "b.mp4", "B");
    write(dir, "1.mp4", "taken");
    write(dir, "2.mp4", "taken");

    let mut blocked = entry(dir, "a.mp4", "1.mp4");
    blocked.conflict = PlanConflict::Exists;
    let mut also_blocked = entry(dir, "b.mp4", "2.mp4");
    also_blocked.conflict = PlanConflict::Exists;
    let mut plan = plan(dir, vec![blocked, also_blocked]);

    assert_eq!(free_all_variants(&mut plan), 2);
    assert_eq!(plan.conflicts, 0);
    assert_eq!(plan.entries[0].to, "1 (2).mp4");
    assert_eq!(plan.entries[1].to, "2 (2).mp4");
}

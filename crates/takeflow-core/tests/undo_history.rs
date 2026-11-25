use std::fs;
use std::path::{Path, PathBuf};

use takeflow_core::{
    load_history_from, load_undo_from, save_history_to, undo_from, RenameReport, RenamedPair, UndoRecord, HISTORY_FILE, HISTORY_LIMIT, LEGACY_FILE,
};

fn temp_dir() -> tempfile::TempDir {
    tempfile::tempdir().expect("temp dir")
}

fn write(dir: &Path, name: &str, content: &str) {
    fs::write(dir.join(name), content).expect("write fixture");
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).expect("read file")
}

fn names(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(dir).expect("read dir").flatten().map(|entry| entry.file_name().to_string_lossy().to_string()).collect();
    found.sort();
    found
}

fn store() -> (tempfile::TempDir, PathBuf) {
    let dir = temp_dir();
    let path = dir.path().join(HISTORY_FILE);
    (dir, path)
}

/// Moves the files and returns the report a rename would have written.
fn run(dir: &Path, moves: &[(&str, &str)], finished_at_ms: i64) -> RenameReport {
    let mut renamed = Vec::new();
    for (from, to) in moves {
        fs::rename(dir.join(from), dir.join(to)).expect("fixture rename");
        renamed.push(RenamedPair { from: from.to_string(), to: to.to_string(), path: dir.join(to).to_string_lossy().to_string() });
    }
    RenameReport { renamed, unchanged: 0, failed: Vec::new(), finished_at_ms, duration_ms: 0 }
}

#[test]
fn the_history_keeps_the_last_few_runs_oldest_first() {
    let temp = temp_dir();
    let dir = temp.path();
    let (_store, path) = store();

    for index in 0..HISTORY_LIMIT + 2 {
        let from = format!("take-{index}.mp4");
        let to = format!("{index} - 60fps.mp4");
        write(dir, &from, "x");
        save_history_to(&path, dir, &run(dir, &[(&from, &to)], index as i64)).expect("record");
    }

    let history = load_history_from(&path);
    assert_eq!(history.len(), HISTORY_LIMIT);
    assert_eq!(history.newest().map(|record| record.finished_at_ms), Some((HISTORY_LIMIT + 1) as i64));
    // The two oldest runs were dropped, so the next undo restores take-2, not take-0.
    assert_eq!(history.runs.first().map(|record| record.pairs[0].from.as_str()), Some("take-2.mp4"));
}

#[test]
fn undo_walks_back_one_run_at_a_time() {
    let temp = temp_dir();
    let dir = temp.path();
    let (_store, path) = store();

    write(dir, "a.mp4", "A");
    write(dir, "b.mp4", "B");
    save_history_to(&path, dir, &run(dir, &[("a.mp4", "1.mp4")], 1)).expect("first run");
    save_history_to(&path, dir, &run(dir, &[("b.mp4", "2.mp4")], 2)).expect("second run");
    assert_eq!(load_history_from(&path).len(), 2);

    let second = undo_from(&path, true).expect("undo the newest run");
    assert_eq!(second.renamed.len(), 1);
    assert_eq!(names(dir), vec!["1.mp4", "b.mp4"]);
    assert_eq!(read(dir, "b.mp4"), "B");
    assert_eq!(load_history_from(&path).len(), 1);
    assert_eq!(load_undo_from(&path).map(|record| record.finished_at_ms), Some(1));

    let first = undo_from(&path, true).expect("undo the run before it");
    assert_eq!(first.renamed.len(), 1);
    assert_eq!(names(dir), vec!["a.mp4", "b.mp4"]);
    assert_eq!(read(dir, "a.mp4"), "A");
    assert!(load_history_from(&path).is_empty());
    assert!(load_undo_from(&path).is_none());
    assert!(undo_from(&path, true).is_err(), "nothing is left to undo once the history is empty");
}

#[test]
fn a_refused_undo_keeps_every_run() {
    let temp = temp_dir();
    let dir = temp.path();
    let (_store, path) = store();

    write(dir, "a.mp4", "A");
    write(dir, "b.mp4", "B");
    save_history_to(&path, dir, &run(dir, &[("a.mp4", "1.mp4")], 1)).expect("first run");
    save_history_to(&path, dir, &run(dir, &[("b.mp4", "2.mp4")], 2)).expect("second run");

    // Something else took the original name the newest run would restore.
    write(dir, "b.mp4", "SOMETHING-ELSE");

    let outcome = undo_from(&path, true);

    assert!(outcome.is_err(), "a taken name must abort the undo");
    assert!(outcome.unwrap_err().contains("taken again"));
    assert_eq!(read(dir, "1.mp4"), "A");
    assert_eq!(read(dir, "2.mp4"), "B");
    let history = load_history_from(&path);
    assert_eq!(history.len(), 2, "a refused undo keeps the run and the ones before it");
    assert_eq!(history.newest().map(|record| record.finished_at_ms), Some(2));
}

#[test]
fn a_run_that_moved_nothing_is_not_history() {
    let temp = temp_dir();
    let dir = temp.path();
    let (_store, path) = store();

    let report = RenameReport { renamed: Vec::new(), unchanged: 3, failed: Vec::new(), finished_at_ms: 4, duration_ms: 1 };
    save_history_to(&path, dir, &report).expect("a no-op run is not an error");

    assert!(load_history_from(&path).is_empty());
    assert!(!path.exists(), "nothing was recorded, so there is no history file");
}

#[test]
fn a_record_from_before_the_history_is_still_undoable() {
    let temp = temp_dir();
    let dir = temp.path();
    let store_dir = temp_dir();
    let path = store_dir.path().join(HISTORY_FILE);

    write(dir, "a.mp4", "A");
    fs::rename(dir.join("a.mp4"), dir.join("1.mp4")).expect("fixture rename");
    let legacy = UndoRecord {
        folder: dir.to_string_lossy().to_string(),
        pairs: vec![RenamedPair { from: "a.mp4".to_string(), to: "1.mp4".to_string(), path: dir.join("1.mp4").to_string_lossy().to_string() }],
        finished_at_ms: 7,
    };
    fs::write(store_dir.path().join(LEGACY_FILE), serde_json::to_string_pretty(&legacy).expect("legacy json")).expect("legacy record");

    assert_eq!(load_history_from(&path).len(), 1, "the old single record is read as the newest run");
    undo_from(&path, true).expect("undo the old record");

    assert_eq!(read(dir, "a.mp4"), "A");
    assert!(load_history_from(&path).is_empty(), "an undone legacy run must not come back");
}

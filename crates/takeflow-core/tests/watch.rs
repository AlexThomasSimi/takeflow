//! The folder watch: a cheap listing, and the offer of takes that landed after
//! the scan. Nothing here renames; it only says which paths the window should
//! offer a plan for.

use std::collections::BTreeSet;
use std::fs;

use takeflow_core::{list_takes, now_ms, scan_folder, settled_missing, settled_new_takes, stamps_of, ScanOptions, TakeStamp, SETTLE_MS};

fn stamp(path: &str, size_bytes: u64, modified_at_ms: i64) -> TakeStamp {
    TakeStamp { path: path.to_string(), size_bytes, modified_at_ms }
}

fn names(folder: &std::path::Path) -> Vec<String> {
    list_takes(folder).expect("list").into_iter().map(|take| take.path).collect()
}

#[test]
fn the_watch_lists_exactly_what_a_scan_would() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path();
    fs::create_dir(root.join("Sessions")).expect("mkdir");
    fs::write(root.join("a.mp4"), b"a").expect("write");
    fs::write(root.join("Sessions").join("b.MKV"), b"b").expect("write");
    fs::write(root.join("notes.txt"), b"notes").expect("write");

    let mut listed = names(root);
    listed.sort();
    let scanned = scan_folder(root, &ScanOptions { ffprobe_path: None, probe: false }).expect("scan");
    let mut scanned: Vec<String> = scanned.recordings.into_iter().map(|recording| recording.path).collect();
    scanned.sort();

    assert_eq!(listed, scanned, "the watch must accept the same files a scan does");
    assert_eq!(listed.len(), 2);
}

#[test]
fn a_take_that_just_landed_is_offered_once_it_settles() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path();
    fs::write(root.join("take.mp4"), b"take").expect("write");
    let current = list_takes(root).expect("list");

    // OBS is still writing it, so its stamp is seconds old and no plan is offered.
    assert_eq!(settled_new_takes(&[], &current, now_ms()), Vec::<String>::new());
    // Once it has not been touched for the settle window, it is a finished take.
    let offered = settled_new_takes(&[], &current, now_ms() + SETTLE_MS + 1_000);
    assert_eq!(offered, vec![root.join("take.mp4").to_string_lossy().to_string()]);
}

#[test]
fn a_take_the_scan_already_read_is_never_offered() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path();
    fs::write(root.join("a.mp4"), b"a").expect("write");
    fs::write(root.join("b.mkv"), b"b").expect("write");

    let scanned = scan_folder(root, &ScanOptions { ffprobe_path: None, probe: false }).expect("scan");
    let known = stamps_of(&scanned.recordings);
    let current = list_takes(root).expect("list");

    assert_eq!(settled_new_takes(&known, &current, now_ms() + 60_000), Vec::<String>::new(), "an unchanged folder offers nothing");
}

#[test]
fn a_take_written_to_after_the_scan_is_offered_again() {
    let temp = tempfile::tempdir().expect("temp dir");
    let path = temp.path().join("take.mp4");
    fs::write(&path, b"short").expect("write");
    let known = list_takes(temp.path()).expect("list");

    // The take grew after it was read, so its length and stamp no longer match
    // what the scan answered for.
    fs::write(&path, b"a much longer take").expect("rewrite");

    let current = list_takes(temp.path()).expect("list");
    let offered = settled_new_takes(&known, &current, now_ms() + 60_000);
    assert_eq!(offered, vec![path.to_string_lossy().to_string()]);
}

#[test]
fn the_settle_window_is_measured_from_the_modification_stamp() {
    let known: Vec<TakeStamp> = Vec::new();
    let current = vec![stamp("C:\\rec\\a.mp4", 10, 1_000)];

    // One millisecond short of the window is still a file being written.
    assert!(settled_new_takes(&known, &current, 1_000 + SETTLE_MS - 1).is_empty());
    assert_eq!(settled_new_takes(&known, &current, 1_000 + SETTLE_MS), vec!["C:\\rec\\a.mp4".to_string()]);
}

#[test]
fn an_offer_is_sorted_and_names_each_take_once() {
    let known: Vec<TakeStamp> = Vec::new();
    let current = vec![stamp("C:\\rec\\b.mp4", 20, 0), stamp("C:\\rec\\a.mp4", 10, 0), stamp("C:\\rec\\b.mp4", 20, 0)];

    assert_eq!(settled_new_takes(&known, &current, 60_000), vec!["C:\\rec\\a.mp4".to_string(), "C:\\rec\\b.mp4".to_string()]);
}

#[test]
fn a_take_that_keeps_its_size_and_stamp_is_left_alone() {
    let known = vec![stamp("C:\\rec\\a.mp4", 10, 1_000)];
    let current = vec![stamp("C:\\rec\\a.mp4", 10, 1_000)];

    assert!(settled_new_takes(&known, &current, 60_000).is_empty(), "a rename or a rescan must not re-offer a take");
}

#[test]
fn a_missing_folder_is_an_error_rather_than_an_offer() {
    let temp = tempfile::tempdir().expect("temp dir");
    assert!(list_takes(&temp.path().join("nope")).is_err());
}

#[test]
fn a_take_that_left_the_folder_is_reported_once_it_is_confirmed_gone() {
    let known = vec![stamp("C:\\rec\\a.mp4", 10, 1_000), stamp("C:\\rec\\b.mp4", 10, 1_000)];
    let current = vec![stamp("C:\\rec\\b.mp4", 10, 1_000)];
    let mut witnessed = BTreeSet::new();

    // One poll is not enough: Takeflow's own rename passes through names the scan
    // no longer has, and the rescan that follows is a second or two away.
    assert!(settled_missing(&known, &current, &mut witnessed).is_empty());
    assert_eq!(settled_missing(&known, &current, &mut witnessed), vec!["C:\\rec\\a.mp4".to_string()]);
}

#[test]
fn a_take_that_comes_back_is_not_reported_as_gone() {
    let known = vec![stamp("C:\\rec\\a.mp4", 10, 1_000)];
    let mut witnessed = BTreeSet::new();

    assert!(settled_missing(&known, &[], &mut witnessed).is_empty());
    assert!(settled_missing(&known, &known, &mut witnessed).is_empty(), "it was renamed and renamed back");
    // The next disappearance has to wait again.
    assert!(settled_missing(&known, &[], &mut witnessed).is_empty());
    assert_eq!(settled_missing(&known, &[], &mut witnessed).len(), 1);
}

#[test]
fn a_take_written_to_after_the_scan_is_not_missing() {
    let known = vec![stamp("C:\\rec\\a.mp4", 10, 1_000)];
    let current = vec![stamp("C:\\rec\\a.mp4", 20, 2_000)];
    let mut witnessed = BTreeSet::new();

    assert!(settled_missing(&known, &current, &mut witnessed).is_empty());
    assert!(settled_missing(&known, &current, &mut witnessed).is_empty());
}

#[test]
fn an_unchanged_folder_reports_nothing() {
    let known = vec![stamp("C:\\rec\\a.mp4", 10, 1_000)];
    let mut witnessed = BTreeSet::new();

    assert!(settled_missing(&known, &known, &mut witnessed).is_empty());
    assert!(settled_missing(&known, &known, &mut witnessed).is_empty());
}

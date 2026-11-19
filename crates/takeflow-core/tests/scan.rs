use std::fs;

use takeflow_core::{is_video_extension, scan_folder, ScanOptions};

#[test]
fn only_supported_video_files_are_listed() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    fs::write(dir.join("a.mp4"), b"a").expect("write");
    fs::write(dir.join("b.MKV"), b"b").expect("write");
    fs::write(dir.join("c.mov"), b"c").expect("write");
    fs::write(dir.join("notes.txt"), b"notes").expect("write");
    fs::create_dir(dir.join("subfolder")).expect("mkdir");
    fs::create_dir(dir.join("folder.mp4")).expect("mkdir");

    let output = scan_folder(dir, &ScanOptions { ffprobe_path: None, probe: false }).expect("scan");

    let mut names: Vec<String> = output.recordings.iter().map(|recording| recording.file_name.clone()).collect();
    names.sort();
    assert_eq!(names, vec!["a.mp4", "b.MKV", "c.mov"]);
    assert_eq!(output.skipped_files, 3);
    assert!(output.recordings.iter().all(|recording| recording.ext == recording.ext.to_lowercase()));
    assert!(output.recordings.iter().all(|recording| recording.size_bytes > 0));
}

#[test]
fn a_missing_folder_is_an_error() {
    let temp = tempfile::tempdir().expect("temp dir");
    let missing = temp.path().join("nope");
    assert!(scan_folder(&missing, &ScanOptions { ffprobe_path: None, probe: false }).is_err());
}

#[test]
fn extension_matching_is_case_insensitive() {
    assert!(is_video_extension(".MP4"));
    assert!(is_video_extension(".WebM"));
    assert!(is_video_extension(".m4v"));
    assert!(!is_video_extension(".txt"));
    assert!(!is_video_extension(".mp"));
}

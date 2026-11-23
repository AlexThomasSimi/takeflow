use std::fs;

use takeflow_core::{capture_time_ms, is_video_extension, scan_folder, video_extensions_phrase, ScanOptions, VIDEO_EXTENSIONS};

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

#[test]
fn obs_and_legacy_containers_are_listed() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    for name in ["a.ts", "b.FLV", "c.wmv", "d.mpg", "e.mts"] {
        fs::write(dir.join(name), b"take").expect("write");
    }
    fs::write(dir.join("notes.txt"), b"notes").expect("write");

    let output = scan_folder(dir, &ScanOptions { ffprobe_path: None, probe: false }).expect("scan");

    let mut names: Vec<String> = output.recordings.iter().map(|recording| recording.file_name.clone()).collect();
    names.sort();
    assert_eq!(names, vec!["a.ts", "b.FLV", "c.wmv", "d.mpg", "e.mts"]);
    assert_eq!(output.skipped_files, 1);
    assert!(is_video_extension(".ts"));
    assert!(is_video_extension(".flv"));
    assert!(is_video_extension(".wmv"));
    assert!(is_video_extension(".mpg"));
    assert!(is_video_extension(".mts"));
}

#[test]
fn the_extension_sentence_names_every_extension() {
    let phrase = video_extensions_phrase();
    for extension in VIDEO_EXTENSIONS {
        assert!(phrase.contains(extension), "{extension} missing from: {phrase}");
    }
    assert!(phrase.ends_with("and .mts"), "unexpected ending: {phrase}");
}

#[test]
fn a_copied_file_keeps_its_recording_time() {
    const RECORDED: i64 = 1_763_137_200_000;
    const COPIED: i64 = 1_763_140_800_000;
    const RECORDED_END: i64 = RECORDED + 120_000;

    // A copy keeps the content's modification time but gets a new creation time,
    // so the older stamp is the one that still belongs to the recording.
    assert_eq!(capture_time_ms(COPIED, RECORDED_END), RECORDED_END);
    // A file written in place is unaffected: creation comes first anyway.
    assert_eq!(capture_time_ms(RECORDED, RECORDED_END), RECORDED);
    // Filesystems that do not report one of the two still get a usable answer.
    assert_eq!(capture_time_ms(0, RECORDED), RECORDED);
    assert_eq!(capture_time_ms(RECORDED, 0), RECORDED);
    assert_eq!(capture_time_ms(0, 0), 0);
}

#[test]
fn a_scan_reports_the_earlier_of_created_and_modified() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    let path = dir.join("take.mp4");
    fs::write(&path, b"take").expect("write");

    let metadata = fs::metadata(&path).expect("metadata");
    let stamp = |time: std::io::Result<std::time::SystemTime>| {
        time.ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map(|elapsed| elapsed.as_millis() as i64).unwrap_or(0)
    };
    let expected = capture_time_ms(stamp(metadata.created()), stamp(metadata.modified()));

    let output = scan_folder(dir, &ScanOptions { ffprobe_path: None, probe: false }).expect("scan");

    assert_eq!(output.recordings[0].created_at_ms, expected);
    assert!(output.recordings[0].created_at_ms <= output.recordings[0].modified_at_ms);
}

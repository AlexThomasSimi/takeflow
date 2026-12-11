use std::fs;
use std::path::Path;

use std::sync::Mutex;

use takeflow_core::{
    capture_time_ms, gap_choices_phrase, is_video_extension, read_library_streamed, recording_start_ms, refine_capture_times, relative_folder, scan_folder,
    sidecar_title, video_extensions_phrase, MediaInfo, Recording, ScanOptions, ScanResult, GAP_CHOICES, VIDEO_EXTENSIONS,
};

const BASE: i64 = 1_763_137_200_000;
const MINUTE: i64 = 60_000;

fn take(name: &str, created_at_ms: i64, modified_at_ms: i64, duration_sec: Option<f64>) -> Recording {
    Recording {
        path: format!("C:\\rec\\{name}"),
        file_name: name.to_string(),
        ext: ".mp4".to_string(),
        size_bytes: 1024,
        created_at_ms,
        modified_at_ms,
        media: duration_sec.map(|duration_sec| MediaInfo { duration_sec: Some(duration_sec), ..MediaInfo::default() }),
        probe_error: None,
        app: None,
        title: None,
    }
}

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
    // Folders are walked rather than skipped; only the non-video file counts.
    assert_eq!(output.skipped_files, 1);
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
fn the_gap_sentence_names_every_choice() {
    let phrase = gap_choices_phrase();
    for minutes in GAP_CHOICES {
        assert!(phrase.contains(&minutes.to_string()), "{minutes} missing from: {phrase}");
    }
    assert!(phrase.contains("and 120"), "unexpected gap list: {phrase}");
    assert!(phrase.contains("(or 0 for no session grouping)"), "the no-gap choice is missing from: {phrase}");
}

#[test]
fn subfolders_are_scanned_too() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path();
    fs::create_dir_all(root.join("Sessions").join("2026-11-22")).expect("mkdir");
    fs::write(root.join("a.mp4"), b"a").expect("write");
    fs::write(root.join("Sessions").join("b.mkv"), b"b").expect("write");
    fs::write(root.join("Sessions").join("2026-11-22").join("c.ts"), b"c").expect("write");
    fs::write(root.join("notes.txt"), b"notes").expect("write");
    fs::write(root.join("Sessions").join("2026-11-22").join("notes.txt"), b"notes").expect("write");

    let output = scan_folder(root, &ScanOptions { ffprobe_path: None, probe: false }).expect("scan");

    let mut names: Vec<String> = output.recordings.iter().map(|recording| recording.file_name.clone()).collect();
    names.sort();
    assert_eq!(names, vec!["a.mp4", "b.mkv", "c.ts"]);
    assert_eq!(output.skipped_files, 2);
    for recording in &output.recordings {
        let path = Path::new(&recording.path);
        assert!(path.starts_with(root), "{} escaped the scanned folder", recording.path);
        assert!(path.is_file());
    }
}

#[test]
fn the_same_name_in_two_folders_is_two_takes() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path();
    fs::create_dir(root.join("one")).expect("mkdir");
    fs::create_dir(root.join("two")).expect("mkdir");
    fs::write(root.join("one").join("take.mp4"), b"one").expect("write");
    fs::write(root.join("two").join("take.mp4"), b"two").expect("write");

    let output = scan_folder(root, &ScanOptions { ffprobe_path: None, probe: false }).expect("scan");

    assert_eq!(output.recordings.len(), 2);
    let folders: Vec<String> =
        output.recordings.iter().filter_map(|recording| Path::new(&recording.path).parent().map(|parent| parent.to_string_lossy().to_string())).collect();
    assert_eq!(folders.len(), 2);
    assert_ne!(folders[0], folders[1]);
}

#[test]
fn a_takes_folder_is_relative_to_the_scanned_folder() {
    // The folder string keeps the separators it was given, and a forward slash
    // is a separator on every platform.
    // Directly in the scanned folder: there is no folder worth repeating.
    assert_eq!(relative_folder("C:/rec/a.mp4", "C:/rec"), None);
    assert_eq!(relative_folder("C:/rec/Sessions/b.mp4", "C:/rec").as_deref(), Some("Sessions"));
    assert_eq!(relative_folder("C:/rec/Sessions/2026-11-22/c.mp4", "C:/rec"), Some("Sessions/2026-11-22".to_string()));
    // Outside the scanned folder there is nothing to name.
    assert_eq!(relative_folder("D:/elsewhere/d.mp4", "C:/rec"), None);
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
fn a_takes_start_time_comes_from_its_duration() {
    const END: i64 = BASE + 120 * MINUTE;

    assert_eq!(recording_start_ms(END, Some(120.0)), Some(END - 2 * MINUTE));
    assert_eq!(recording_start_ms(END, Some(0.0)), None);
    assert_eq!(recording_start_ms(END, Some(f64::NAN)), None);
    assert_eq!(recording_start_ms(END, None), None);
    assert_eq!(recording_start_ms(0, Some(120.0)), None);
    // A duration longer than the stamp itself says nothing trustworthy.
    assert_eq!(recording_start_ms(5_000, Some(120.0)), None);
}

#[test]
fn probing_turns_modification_times_back_into_start_times() {
    const START: i64 = BASE;
    const END: i64 = BASE + 2 * MINUTE;
    const COPIED: i64 = BASE + 10 * MINUTE;

    // Copied: creation is the copy, modification is the end of the take.
    let mut copied = take("copied.mp4", COPIED, END, Some(120.0));
    // Recorded in place: creation is the start, modification is the end.
    let mut in_place = take("in_place.mp4", START, END, Some(120.0));

    refine_capture_times(std::slice::from_mut(&mut copied));
    refine_capture_times(std::slice::from_mut(&mut in_place));

    assert_eq!(copied.created_at_ms, START, "a copy must move back to the take's start");
    assert_eq!(in_place.created_at_ms, START, "an in-place take keeps its creation stamp");
}

#[test]
fn durations_restore_the_order_of_copied_takes() {
    // Both copied at the same moment, so the metadata alone cannot order them;
    // their end stamps plus their lengths can.
    const COPIED: i64 = BASE + 600 * MINUTE;
    let mut recordings = vec![
        take("late.mp4", COPIED, BASE + 42 * MINUTE, Some(120.0)),
        take("early.mp4", COPIED, BASE + 2 * MINUTE, Some(120.0)),
        take("middle.mp4", COPIED, BASE + 22 * MINUTE, Some(120.0)),
    ];

    refine_capture_times(&mut recordings);

    let names: Vec<&str> = recordings.iter().map(|recording| recording.file_name.as_str()).collect();
    assert_eq!(names, vec!["early.mp4", "middle.mp4", "late.mp4"]);
    assert_eq!(recordings[0].created_at_ms, BASE, "the start is the end minus the length");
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

#[test]
fn a_title_written_beside_a_take_is_read() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    fs::write(dir.join("take.mp4"), b"take").expect("write");
    // An editor wrote a title in the usual place, with a byte order mark and
    // blank lines in front of it.
    fs::write(dir.join("take.txt"), "\u{feff}\n  Ranked grind  \nsecond line").expect("write");
    fs::write(dir.join("other.mp4"), b"other").expect("write");

    let output = scan_folder(dir, &ScanOptions { ffprobe_path: None, probe: false }).expect("scan");
    let title = |name: &str| output.recordings.iter().find(|recording| recording.file_name == name).and_then(|recording| recording.title.clone());

    assert_eq!(title("take.mp4").as_deref(), Some("Ranked grind"));
    assert_eq!(title("other.mp4"), None, "a take with no sidecar has no title");
    assert_eq!(output.skipped_files, 1, "the sidecar is still a non-video file");
}

#[test]
fn a_sidecar_without_a_line_is_no_title() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    fs::write(dir.join("take.mp4"), b"take").expect("write");
    fs::write(dir.join("take.txt"), "   \n\n\t\n").expect("write");

    assert_eq!(sidecar_title(&dir.join("take.mp4")), None);
    assert_eq!(sidecar_title(&dir.join("nothing.mp4")), None, "a missing sidecar is not an error");
}

#[test]
fn a_read_hands_the_listing_over_before_the_probes() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    fs::write(dir.join("a.mp4"), b"a").expect("write");
    fs::write(dir.join("b.mkv"), b"b").expect("write");

    let listings = Mutex::new(Vec::new());
    let result = read_library_streamed(dir, None, true, &|scan: ScanResult| listings.lock().expect("lock").push(scan), &|_| {}).expect("read");

    let listings = listings.into_inner().expect("lock");
    assert_eq!(listings.len(), 1, "the listing is handed over once");
    let listing = &listings[0];
    assert_eq!(listing.recordings.len(), 2, "every row is there before any probe returns");
    assert!(
        listing.recordings.iter().all(|recording| recording.media.is_none() && recording.probe_error.is_none()),
        "the listing is what the walk found, not metadata"
    );
    // There is no ffprobe here, so the finished read records why each take has none.
    assert_eq!(result.recordings.len(), 2);
    assert!(result.recordings.iter().all(|recording| recording.probe_error.is_some()));
}

#[test]
fn a_read_with_nothing_to_probe_has_no_listing_step() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    fs::write(dir.join("a.mp4"), b"a").expect("write");

    let listings = Mutex::new(Vec::new());
    let result = read_library_streamed(dir, None, false, &|scan: ScanResult| listings.lock().expect("lock").push(scan), &|_| {}).expect("read");

    assert!(listings.into_inner().expect("lock").is_empty(), "there is nothing to fill in, so the result is the listing");
    assert_eq!(result.recordings.len(), 1);
}

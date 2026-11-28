use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use takeflow_core::{is_ffprobe_executable, resolve_ffprobe};

fn ffprobe_name() -> &'static str {
    if cfg!(windows) {
        "ffprobe.exe"
    } else {
        "ffprobe"
    }
}

fn make_dir(parent: &Path, name: &str) -> PathBuf {
    let dir = parent.join(name);
    fs::create_dir_all(&dir).expect("mkdir");
    dir
}

fn touch(dir: &Path) -> PathBuf {
    let path = dir.join(ffprobe_name());
    fs::write(&path, b"not a real binary").expect("write");
    path
}

fn join(dirs: &[&PathBuf]) -> OsString {
    std::env::join_paths(dirs.iter().map(|dir| dir.as_path())).expect("join paths")
}

#[test]
fn the_copy_beside_the_app_wins_over_path() {
    let temp = tempfile::tempdir().expect("temp dir");
    let app = make_dir(temp.path(), "app");
    let first = make_dir(temp.path(), "path-one");
    let second = make_dir(temp.path(), "path-two");
    touch(&first);
    touch(&second);
    let beside = touch(&app);

    let found = resolve_ffprobe(None, Some(&app), Some(&join(&[&first, &second])));

    assert_eq!(found, Some(beside));
}

#[test]
fn path_is_searched_in_order_when_the_app_folder_has_none() {
    let temp = tempfile::tempdir().expect("temp dir");
    let app = make_dir(temp.path(), "app");
    let first = make_dir(temp.path(), "path-one");
    let second = make_dir(temp.path(), "path-two");
    let in_second = touch(&second);

    let found = resolve_ffprobe(None, Some(&app), Some(&join(&[&first, &second])));
    assert_eq!(found, Some(in_second));

    let in_first = touch(&first);
    let found = resolve_ffprobe(None, Some(&app), Some(&join(&[&first, &second])));
    assert_eq!(found, Some(in_first));
}

#[test]
fn an_explicit_setting_beats_the_copy_beside_the_app() {
    let temp = tempfile::tempdir().expect("temp dir");
    let app = make_dir(temp.path(), "app");
    touch(&app);
    let chosen_dir = make_dir(temp.path(), "chosen");
    let chosen = touch(&chosen_dir);

    let found = resolve_ffprobe(Some(chosen.to_str().expect("utf-8")), Some(&app), None);

    assert_eq!(found, Some(chosen));
}

#[test]
fn an_explicit_setting_that_is_not_ffprobe_is_never_run() {
    let temp = tempfile::tempdir().expect("temp dir");
    let chosen = make_dir(temp.path(), "chosen");
    let other = chosen.join("cmd.exe");
    fs::write(&other, b"not ffprobe").expect("write");

    let found = resolve_ffprobe(Some(other.to_str().expect("utf-8")), None, None);

    assert_eq!(found, None, "a program that is not ffprobe must not be used");
    assert!(!is_ffprobe_executable(&other));
    assert!(is_ffprobe_executable(Path::new("C:\\ffmpeg\\bin").join(ffprobe_name()).as_path()));
}

#[test]
fn a_missing_binary_reports_nothing_instead_of_a_stale_path() {
    let temp = tempfile::tempdir().expect("temp dir");
    let app = make_dir(temp.path(), "app");
    let empty = make_dir(temp.path(), "empty");

    let found = resolve_ffprobe(None, Some(&app), Some(&join(&[&empty])));

    assert_eq!(found, None);
}

#[test]
fn a_directory_named_like_the_binary_is_not_mistaken_for_one() {
    let temp = tempfile::tempdir().expect("temp dir");
    let app = make_dir(temp.path(), "app");
    fs::create_dir_all(app.join(ffprobe_name())).expect("mkdir");

    let found = resolve_ffprobe(None, Some(&app), None);

    assert_eq!(found, None);
}

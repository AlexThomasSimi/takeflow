use takeflow_core::settings::{apply_patch, load_from, normalize, save_to, SettingsPatch};
use takeflow_core::{NumberingScope, Settings};

fn custom() -> Settings {
    Settings {
        folder: Some("C:\\recordings".to_string()),
        gap_minutes: 30,
        name_template: "{session}.{n} - {fps}fps".to_string(),
        numbering: NumberingScope::Session,
        ffprobe_path: Some("C:\\ffmpeg\\bin\\ffprobe.exe".to_string()),
    }
}

#[test]
fn missing_fields_fall_back_to_defaults() {
    let settings = normalize(Settings {
        folder: Some("   ".to_string()),
        gap_minutes: 7,
        name_template: "no token".to_string(),
        numbering: NumberingScope::Global,
        ffprobe_path: Some(String::new()),
    });
    assert_eq!(settings.folder, None);
    assert_eq!(settings.gap_minutes, 15);
    assert_eq!(settings.name_template, "{n} - {fps}fps");
    assert_eq!(settings.ffprobe_path, None);
}

#[test]
fn a_partial_patch_keeps_the_other_settings() {
    let patched = apply_patch(custom(), SettingsPatch { name_template: Some("{n} - {resolution}".to_string()), ..Default::default() });
    assert_eq!(patched.folder.as_deref(), Some("C:\\recordings"));
    assert_eq!(patched.gap_minutes, 30);
    assert_eq!(patched.numbering, NumberingScope::Session);
    assert_eq!(patched.name_template, "{n} - {resolution}");
}

#[test]
fn an_invalid_gap_or_template_is_ignored_by_a_patch() {
    let patched = apply_patch(custom(), SettingsPatch { gap_minutes: Some(7), name_template: Some("no token".to_string()), ..Default::default() });
    assert_eq!(patched.gap_minutes, 30);
    assert_eq!(patched.name_template, "{session}.{n} - {fps}fps");
}

#[test]
fn settings_round_trip_through_disk() {
    let temp = tempfile::tempdir().expect("temp dir");
    let path = temp.path().join("nested").join("config.json");
    let settings = custom();
    save_to(&path, &settings).expect("save");
    let loaded = load_from(&path).expect("load");
    assert_eq!(loaded, settings);
}

#[test]
fn load_returns_none_for_missing_or_broken_files() {
    let temp = tempfile::tempdir().expect("temp dir");
    assert!(load_from(&temp.path().join("missing.json")).is_none());
    let broken = temp.path().join("broken.json");
    std::fs::write(&broken, "{ not json").expect("write");
    assert!(load_from(&broken).is_none());
}

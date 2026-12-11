use std::fs;

use takeflow_core::settings::{
    apply_patch, apply_patch_in_scope, effective_gap, effective_numbering, effective_template, folder_key, load_checked_from, load_from, normalize, preset_for,
    preset_sets_more_than_names, save_to, with_gap, with_numbering, with_preset, SettingsPatch,
};
use takeflow_core::{NumberingScope, Settings, GAP_NONE};

fn custom() -> Settings {
    Settings {
        folder: Some("C:/recordings".to_string()),
        gap_minutes: 30,
        name_template: "{session}.{n} - {fps}fps".to_string(),
        numbering: NumberingScope::Session,
        ffprobe_path: Some("C:/ffmpeg/bin/ffprobe.exe".to_string()),
        reduce_motion: false,
        recent_folders: vec!["C:/recordings".to_string()],
        presets: Default::default(),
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
        reduce_motion: false,
        recent_folders: Default::default(),
        presets: Default::default(),
    });
    assert_eq!(settings.folder, None);
    assert_eq!(settings.gap_minutes, 15);
    assert_eq!(settings.name_template, "{n} - {fps}fps");
    assert_eq!(settings.ffprobe_path, None);
}

#[test]
fn a_program_that_is_not_ffprobe_is_never_stored_or_run() {
    let patched = apply_patch(custom(), SettingsPatch { ffprobe_path: Some(r"C:\Windows\System32\cmd.exe".to_string()), ..Default::default() });
    assert_eq!(patched.ffprobe_path, None, "only ffprobe itself may be run");

    let loaded = normalize(Settings { ffprobe_path: Some(r"C:\Windows\System32\cmd.exe".to_string()), ..custom() });
    assert_eq!(loaded.ffprobe_path, None, "a hand-edited config is cleared too");
}

#[test]
fn a_partial_patch_keeps_the_other_settings() {
    let patched = apply_patch(custom(), SettingsPatch { name_template: Some("{n} - {resolution}".to_string()), ..Default::default() });
    assert_eq!(patched.folder.as_deref(), Some("C:/recordings"));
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
fn a_config_takeflow_cannot_read_is_reported_instead_of_silently_reset() {
    let temp = tempfile::tempdir().expect("temp dir");
    let path = temp.path().join("config.json");
    fs::write(&path, "{\"folder\": \"C:/clips\", ").expect("write");

    let loaded = load_checked_from(&path);
    assert!(loaded.problem.is_some(), "a broken settings file has to be visible to the window");
    assert_eq!(loaded.settings, Settings::default(), "the app still runs, but it says so");
}

#[test]
fn a_folder_takeflow_has_never_saved_is_not_a_problem() {
    let temp = tempfile::tempdir().expect("temp dir");

    let loaded = load_checked_from(&temp.path().join("config.json"));
    assert_eq!(loaded.problem, None);
    assert_eq!(loaded.settings, Settings::default());
}

#[test]
fn a_config_that_omits_fields_keeps_the_defaults_for_them() {
    let temp = tempfile::tempdir().expect("temp dir");
    let path = temp.path().join("config.json");
    fs::write(&path, "{\"folder\": \"C:/clips\"}").expect("write");

    let loaded = load_checked_from(&path);
    assert_eq!(loaded.problem, None);
    assert_eq!(loaded.settings.folder.as_deref(), Some("C:/clips"));
    assert_eq!(loaded.settings.gap_minutes, 15);
    assert_eq!(loaded.settings.name_template, "{n} - {fps}fps");
}

#[test]
fn a_config_that_cannot_be_read_is_never_written_over() {
    let temp = tempfile::tempdir().expect("temp dir");
    let path = temp.path().join("config.json");
    let broken = "{\"folder\": \"C:/clips\", }";
    fs::write(&path, broken).expect("write");

    let error = save_to(&path, &custom()).expect_err("a broken file has to be left alone");
    assert!(error.contains("left untouched"), "{error}");
    assert_eq!(fs::read_to_string(&path).expect("read back"), broken, "the bytes are still there to be fixed");
}

#[test]
fn a_config_that_reads_is_still_replaced() {
    let temp = tempfile::tempdir().expect("temp dir");
    let path = temp.path().join("config.json");
    save_to(&path, &Settings::default()).expect("first save");
    save_to(&path, &custom()).expect("second save");

    assert_eq!(load_from(&path).expect("load"), custom());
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
fn a_preset_overrides_the_global_template_for_its_folder_only() {
    let settings = with_preset(custom(), "C:\\recordings", Some("{n} - {fps}fps"));

    assert_eq!(effective_template(&settings, Some("C:\\recordings")), "{n} - {fps}fps");
    assert_eq!(effective_template(&settings, Some("D:\\other")), "{session}.{n} - {fps}fps");
    assert_eq!(effective_template(&settings, None), "{session}.{n} - {fps}fps");
}

#[test]
fn a_folder_without_a_preset_falls_back_to_the_global_template() {
    let settings = custom();

    assert!(preset_for(&settings, "C:\\recordings").is_none());
    assert_eq!(effective_template(&settings, Some("C:\\recordings")), settings.name_template);
    assert_eq!(effective_template(&settings, Some("D:\\other")), settings.name_template);
}

#[test]
fn folder_keys_ignore_trailing_separators() {
    assert_eq!(folder_key("C:\\Recordings"), folder_key("C:\\Recordings\\"));
    assert_eq!(folder_key("/home/me/clips/"), "/home/me/clips");
    #[cfg(windows)]
    {
        assert_eq!(folder_key("C:\\Recordings"), folder_key("c:\\recordings"));
        assert_eq!(folder_key("C:\\Recordings\\"), "c:\\recordings");
    }
}

#[test]
fn a_preset_can_be_replaced_and_cleared() {
    let settings = with_preset(custom(), "C:\\recordings", Some("{n} - {date}"));
    let settings = with_preset(settings, "C:\\recordings\\", Some("{date} - {n}"));
    assert_eq!(settings.presets.len(), 1, "a folder has one preset, not one per spelling");
    assert_eq!(effective_template(&settings, Some("C:\\recordings")), "{date} - {n}");

    let cleared = with_preset(settings, "C:\\recordings", None);
    assert!(cleared.presets.is_empty());
    assert_eq!(effective_template(&cleared, Some("C:\\recordings")), "{session}.{n} - {fps}fps");
}

#[test]
fn a_preset_that_cannot_number_takes_is_refused() {
    let settings = with_preset(custom(), "C:\\recordings", Some("{date} - {fps}"));
    assert!(settings.presets.is_empty());
}

#[test]
fn a_folder_can_pin_its_own_gap_and_numbering() {
    let settings = with_gap(custom(), Some("C:\\recordings"), 5);
    let settings = with_numbering(settings, Some("C:\\recordings"), NumberingScope::Global);

    assert_eq!(effective_gap(&settings, Some("C:\\recordings")), 5);
    assert_eq!(effective_numbering(&settings, Some("C:\\recordings")), NumberingScope::Global);
    // Every other folder, and the app with none open, keeps the global scope.
    assert_eq!(effective_gap(&settings, Some("D:\\other")), 30);
    assert_eq!(effective_numbering(&settings, Some("D:\\other")), NumberingScope::Session);
    assert_eq!(effective_gap(&settings, None), 30);
    assert_eq!(effective_numbering(&settings, None), NumberingScope::Session);
}

#[test]
fn pinning_a_gap_does_not_pin_the_folder_s_names() {
    let settings = with_gap(custom(), Some("C:\\recordings"), 5);

    assert_eq!(preset_for(&settings, "C:\\recordings").and_then(|preset| preset.name_template.as_deref()), None);
    assert_eq!(effective_template(&settings, Some("C:\\recordings")), "{session}.{n} - {fps}fps", "the names still follow the global template");
}

#[test]
fn naming_a_folder_and_choosing_its_gap_share_one_preset() {
    let settings = with_gap(custom(), Some("C:\\recordings"), 60);
    let settings = with_preset(settings, "C:\\recordings", Some("{n} - {date}"));

    assert_eq!(settings.presets.len(), 1, "a folder has one scope, not one per setting");
    assert_eq!(effective_gap(&settings, Some("C:\\recordings")), 60, "naming the folder must not drop the gap it saved");
    assert_eq!(effective_template(&settings, Some("C:\\recordings")), "{n} - {date}");
}

#[test]
fn clearing_a_folder_s_preset_returns_its_gap_and_numbering_to_the_globals() {
    let settings = with_gap(custom(), Some("C:\\recordings"), 5);
    let settings = with_numbering(settings, Some("C:\\recordings"), NumberingScope::Global);
    let cleared = with_preset(settings, "C:\\recordings", None);

    assert!(cleared.presets.is_empty());
    assert_eq!(effective_gap(&cleared, Some("C:\\recordings")), 30);
    assert_eq!(effective_numbering(&cleared, Some("C:\\recordings")), NumberingScope::Session);
}

#[test]
fn no_gap_is_a_choice_a_folder_can_pin() {
    let settings = with_gap(custom(), Some("C:\\recordings"), GAP_NONE);

    assert_eq!(effective_gap(&settings, Some("C:\\recordings")), GAP_NONE, "the folder groups nothing");
    assert_eq!(effective_gap(&settings, Some("D:\\other")), 30, "the other folders keep their gap");
}

#[test]
fn a_gap_the_app_does_not_offer_is_not_stored_for_a_folder() {
    let settings = with_gap(custom(), Some("C:\\recordings"), 7);

    assert!(settings.presets.is_empty(), "a gap no chip offers would group by a number the window cannot show");
    assert_eq!(effective_gap(&settings, Some("C:\\recordings")), 30);
}

#[test]
fn with_no_folder_open_a_gap_or_numbering_choice_is_the_global_one() {
    let settings = with_numbering(with_gap(custom(), None, 45), None, NumberingScope::Global);

    assert!(settings.presets.is_empty(), "there is no folder to attach a preset to");
    assert_eq!(settings.gap_minutes, 45);
    assert_eq!(settings.numbering, NumberingScope::Global);
    assert_eq!(effective_gap(&settings, Some("C:\\recordings")), 45);
}

#[test]
fn a_preset_from_before_folder_gaps_still_loads() {
    let temp = tempfile::tempdir().expect("temp dir");
    let path = temp.path().join("config.json");
    fs::write(
        &path,
        &r#"{"folder":null,"gapMinutes":30,"nameTemplate":"{n}","numbering":"session","ffprobePath":null,"presets":{"KEY":{"nameTemplate":"{date} - {n}"}}}"#
            .replace("KEY", &folder_key("C:/recordings")),
    )
    .expect("write");

    let loaded = load_from(&path).expect("load");

    assert_eq!(effective_template(&loaded, Some("C:/recordings")), "{date} - {n}");
    assert_eq!(effective_gap(&loaded, Some("C:/recordings")), 30, "an older preset follows the global gap");
    assert_eq!(effective_numbering(&loaded, Some("C:/recordings")), NumberingScope::Session);
}

#[test]
fn a_stored_gap_the_app_does_not_offer_falls_back_without_losing_the_names() {
    let temp = tempfile::tempdir().expect("temp dir");
    let path = temp.path().join("config.json");
    fs::write(
        &path,
        &r#"{"folder":null,"gapMinutes":30,"nameTemplate":"{n}","numbering":"global","ffprobePath":null,"presets":{"KEY":{"nameTemplate":"{date} - {n}","gapMinutes":7}}}"#
            .replace("KEY", &folder_key("C:/recordings")),
    )
    .expect("write");

    let loaded = load_from(&path).expect("load");

    assert_eq!(effective_gap(&loaded, Some("C:/recordings")), 30, "the bad field falls back on its own");
    assert_eq!(effective_template(&loaded, Some("C:/recordings")), "{date} - {n}", "the folder keeps the names it saved");
}

#[test]
fn a_folder_s_gap_and_numbering_round_trip_through_disk() {
    let temp = tempfile::tempdir().expect("temp dir");
    let path = temp.path().join("config.json");
    let settings = with_gap(custom(), Some("C:\\recordings"), 45);
    let settings = with_numbering(settings, Some("C:\\recordings"), NumberingScope::Global);

    save_to(&path, &settings).expect("save");
    let loaded = load_from(&path).expect("load");

    assert_eq!(loaded, settings);
    assert_eq!(effective_gap(&loaded, Some("C:\\recordings")), 45);
    assert_eq!(effective_numbering(&loaded, Some("C:\\recordings")), NumberingScope::Global);
}

#[test]
fn a_settings_file_from_before_presets_still_loads() {
    let temp = tempfile::tempdir().expect("temp dir");
    let path = temp.path().join("config.json");
    std::fs::write(&path, r#"{"folder":"C:\\recordings","gapMinutes":30,"nameTemplate":"{session}.{n} - {fps}fps","numbering":"session","ffprobePath":null}"#)
        .expect("write legacy file");

    let loaded = load_from(&path).expect("legacy settings must load");

    assert_eq!(loaded.folder.as_deref(), Some("C:\\recordings"));
    assert_eq!(loaded.gap_minutes, 30);
    assert_eq!(loaded.name_template, "{session}.{n} - {fps}fps");
    assert_eq!(loaded.numbering, NumberingScope::Session);
    assert!(loaded.presets.is_empty());
    assert_eq!(effective_template(&loaded, Some("C:\\recordings")), "{session}.{n} - {fps}fps");
}

#[test]
fn presets_round_trip_through_disk() {
    let temp = tempfile::tempdir().expect("temp dir");
    let path = temp.path().join("config.json");
    let settings = with_preset(custom(), "C:\\recordings", Some("{n} - {date}"));

    save_to(&path, &settings).expect("save");
    let loaded = load_from(&path).expect("load");

    assert_eq!(loaded, settings);
    assert_eq!(effective_template(&loaded, Some("C:\\recordings")), "{n} - {date}");
}

#[test]
fn a_patch_for_a_named_folder_puts_its_gap_and_numbering_in_that_folder() {
    let patched = apply_patch_in_scope(
        custom(),
        SettingsPatch {
            folder: Some("D:\\takes".to_string()),
            gap_minutes: Some(5),
            numbering: Some(NumberingScope::Global),
            name_template: Some("{n} - {app}".to_string()),
            ..Default::default()
        },
        Some("D:\\takes"),
    );

    assert_eq!(patched.folder.as_deref(), Some("D:\\takes"));
    assert_eq!(patched.gap_minutes, 30, "the global gap is left alone");
    assert_eq!(patched.numbering, NumberingScope::Session, "and so is the global numbering");
    assert_eq!(effective_gap(&patched, Some("D:\\takes")), 5);
    assert_eq!(effective_numbering(&patched, Some("D:\\takes")), NumberingScope::Global);
    assert_eq!(patched.name_template, "{n} - {app}", "a template in the patch stays global");
    assert_eq!(effective_template(&patched, Some("D:\\takes")), "{n} - {app}");
}

#[test]
fn a_patch_without_a_named_folder_keeps_the_gap_and_numbering_global() {
    let patched = apply_patch_in_scope(custom(), SettingsPatch { gap_minutes: Some(5), numbering: Some(NumberingScope::Global), ..Default::default() }, None);

    assert_eq!(patched.gap_minutes, 5);
    assert_eq!(patched.numbering, NumberingScope::Global);
    assert!(patched.presets.is_empty(), "no preset is created for the open folder");
}

#[test]
fn only_a_preset_that_pins_a_gap_or_numbering_warns_about_use_global() {
    let names_only = with_preset(custom(), "C:\\recordings", Some("{n} - {date}"));
    assert!(!preset_sets_more_than_names(&names_only, "C:\\recordings"));
    assert!(!preset_sets_more_than_names(&names_only, "C:\\elsewhere"), "a folder with no preset has nothing to clear");

    let with_gap = with_gap(names_only, Some("C:\\recordings"), 45);
    assert!(preset_sets_more_than_names(&with_gap, "C:\\recordings"));

    let with_numbering = with_numbering(custom(), Some("C:\\recordings"), NumberingScope::Session);
    assert!(preset_sets_more_than_names(&with_numbering, "C:\\recordings"));
}

#[test]
fn a_stored_preset_that_cannot_number_takes_is_dropped_on_load() {
    let temp = tempfile::tempdir().expect("temp dir");
    let path = temp.path().join("config.json");
    std::fs::write(
        &path,
        &r#"{"folder":null,"gapMinutes":15,"nameTemplate":"{n}","numbering":"global","ffprobePath":null,"presets":{"KEY":{"nameTemplate":"no token"}}}"#
            .replace("KEY", &folder_key("C:/recordings")),
    )
    .expect("write");

    let loaded = load_from(&path).expect("load");

    assert!(loaded.presets.is_empty());
    assert_eq!(effective_template(&loaded, Some("C:/recordings")), "{n}");
}

#[test]
fn load_returns_none_for_missing_or_broken_files() {
    let temp = tempfile::tempdir().expect("temp dir");
    assert!(load_from(&temp.path().join("missing.json")).is_none());
    let broken = temp.path().join("broken.json");
    std::fs::write(&broken, "{ not json").expect("write");
    assert!(load_from(&broken).is_none());
}

#[test]
fn reduced_motion_is_saved_and_an_older_file_keeps_full_motion() {
    let temp = tempfile::tempdir().expect("temp dir");
    let path = temp.path().join("config.json");
    // A settings file written before the switch existed has no key for it.
    fs::write(&path, "{\"folder\": \"C:/clips\"}").expect("write");
    assert!(!load_checked_from(&path).settings.reduce_motion, "an older file keeps its transitions");

    let patched = apply_patch(custom(), SettingsPatch { reduce_motion: Some(true), ..Default::default() });
    assert!(patched.reduce_motion, "the patch turns transitions off");
    assert_eq!(patched.gap_minutes, 30, "and leaves the rest of the settings alone");

    save_to(&path, &patched).expect("save");
    assert!(load_from(&path).expect("load").reduce_motion, "the switch survives a restart");
}

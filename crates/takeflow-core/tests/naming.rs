use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use takeflow_core::naming::{build_plan, format_duration, format_fps, format_resolution, render_template, sanitize_base_name, PreviewOptions, TemplateContext};
use takeflow_core::{MediaInfo, NumberingScope, PlanConflict, Recording};

const BASE: i64 = 1_763_137_200_000; // 2025-11-14 16:00 UTC-ish
const MINUTE: i64 = 60_000;

fn media() -> MediaInfo {
    MediaInfo { fps: Some(60.0), width: Some(1920), height: Some(1080), codec: Some("h264".to_string()), duration_sec: Some(65.0), title: None }
}

fn recording(name: &str, offset_minutes: i64, info: Option<MediaInfo>) -> Recording {
    let created = BASE + offset_minutes * MINUTE;
    let ext = match name.rfind('.') {
        Some(index) => name[index..].to_lowercase(),
        None => String::new(),
    };
    Recording {
        path: format!("C:\\rec\\{}", name),
        file_name: name.to_string(),
        ext,
        size_bytes: 2048,
        created_at_ms: created,
        modified_at_ms: created,
        media: info,
        probe_error: None,
        app: None,
        title: None,
    }
}

fn plain(name: &str, offset: i64) -> Recording {
    recording(name, offset, Some(media()))
}

fn nested(name: &str, folder: &str, offset: i64) -> Recording {
    let mut take = plain(name, offset);
    take.path = format!("C:\\rec\\{folder}\\{name}");
    take
}

fn names_in(folder: &str, names: &[&str]) -> BTreeMap<PathBuf, Vec<String>> {
    let mut existing = BTreeMap::new();
    existing.insert(Path::new(folder).to_path_buf(), names.iter().map(|name| (*name).to_string()).collect());
    existing
}

fn plan(recordings: &[Recording], template: &str, numbering: NumberingScope) -> takeflow_core::RenamePlan {
    build_plan(recordings, &PreviewOptions { template, numbering, gap_minutes: 15, only_paths: None, existing_names: &BTreeMap::new() })
}

#[test]
fn the_app_token_names_the_detected_game() {
    let mut take = plain("Valorant 2026-11-22 12-19-34.mp4", 0);
    take.app = takeflow_core::detect_app(&take.file_name, None);
    let planned = plan(&[take], "{app} {n}", NumberingScope::Global);
    assert_eq!(planned.entries[0].to, "Valorant 1.mp4");
}

#[test]
fn the_game_token_is_the_app_token() {
    let mut take = plain("Valorant 2026-11-22 12-19-34.mp4", 0);
    take.app = takeflow_core::detect_app(&take.file_name, None);
    let with_game = plan(&[take.clone()], "{game} {n}", NumberingScope::Global);
    let with_app = plan(&[take], "{app} {n}", NumberingScope::Global);
    assert_eq!(with_game.entries[0].to, "Valorant 1.mp4");
    assert_eq!(with_game.entries[0].to, with_app.entries[0].to);
}

#[test]
fn frame_rates_render_naturally() {
    assert_eq!(format_fps(Some(60.0)), "60");
    assert_eq!(format_fps(Some(59.94)), "59.94");
    assert_eq!(format_fps(Some(29.97)), "29.97");
    assert_eq!(format_fps(Some(23.976)), "23.98");
    assert_eq!(format_fps(None), "unknown");
    assert_eq!(format_fps(Some(0.0)), "unknown");
    assert_eq!(format_fps(Some(f64::NAN)), "unknown");
}

#[test]
fn resolutions_and_durations_are_filename_friendly() {
    assert_eq!(format_resolution(Some(&media())), "1920x1080");
    assert_eq!(format_resolution(None), "unknown");
    assert_eq!(format_duration(Some(42.0)), "42s");
    assert_eq!(format_duration(Some(65.0)), "1m05s");
    assert_eq!(format_duration(Some(0.0)), "0s");
    assert_eq!(format_duration(None), "unknown");
}

#[test]
fn unsafe_windows_characters_are_replaced() {
    assert_eq!(sanitize_base_name("a<b>c:d\"e/f\\g|h?i*j"), "a-b-c-d-e-f-g-h-i-j");
    assert_eq!(sanitize_base_name("  spaced   name  "), "spaced name");
    assert_eq!(sanitize_base_name("control\u{7}char"), "control-char");
}

#[test]
fn trailing_dots_reserved_names_and_empty_names_are_handled() {
    assert_eq!(sanitize_base_name("take."), "take");
    assert_eq!(sanitize_base_name("take . . "), "take");
    assert_eq!(sanitize_base_name("CON"), "_CON");
    assert_eq!(sanitize_base_name("com1"), "_com1");
    assert_eq!(sanitize_base_name("   "), "untitled");
}

#[test]
fn long_names_are_capped() {
    let capped = sanitize_base_name(&"x".repeat(400));
    assert!(capped.chars().count() <= 140, "got {}", capped.chars().count());
}

#[test]
fn every_template_token_renders() {
    let clip = plain("clip.mp4", 0);
    let rendered = render_template("{session}.{nn} - {resolution} {codec} {duration} {n}", &TemplateContext { n: 3, session_number: 2, recording: &clip });
    assert_eq!(rendered, "2.03 - 1920x1080 h264 1m05s 3");
}

#[test]
fn missing_metadata_renders_as_unknown() {
    let clip = recording("clip.mkv", 0, None);
    let rendered = render_template("{n} - {fps}fps {resolution} {codec} {duration}", &TemplateContext { n: 1, session_number: 1, recording: &clip });
    assert_eq!(rendered, "1 - unknownfps unknown unknown unknown");
}

#[test]
fn extension_is_preserved_from_the_source_file() {
    let plan = plan(&[recording("take.MOV", 0, Some(media()))], "{n} - {fps}fps", NumberingScope::Global);
    assert_eq!(plan.entries[0].to, "1 - 60fps.mov");
    assert_eq!(plan.entries[0].ext, ".mov");
}

#[test]
fn global_numbering_runs_across_sessions() {
    let plan = plan(&[plain("a.mp4", 0), plain("b.mp4", 1), plain("c.mp4", 200)], "{n} - {fps}fps", NumberingScope::Global);
    let targets: Vec<&str> = plan.entries.iter().map(|entry| entry.to.as_str()).collect();
    assert_eq!(targets, vec!["1 - 60fps.mp4", "2 - 60fps.mp4", "3 - 60fps.mp4"]);
    assert_eq!(plan.entries[2].session_index, 1);
}

#[test]
fn session_numbering_restarts_in_each_session() {
    let plan = plan(&[plain("a.mp4", 0), plain("b.mp4", 1), plain("c.mp4", 200)], "{session}.{n} - {fps}fps", NumberingScope::Session);
    let targets: Vec<&str> = plan.entries.iter().map(|entry| entry.to.as_str()).collect();
    assert_eq!(targets, vec!["1.1 - 60fps.mp4", "1.2 - 60fps.mp4", "2.1 - 60fps.mp4"]);
}

#[test]
fn an_existing_target_name_is_flagged() {
    let recordings = vec![plain("raw.mp4", 0)];
    let existing = names_in("C:\\rec", &["1 - 60fps.mp4"]);
    let plan = build_plan(
        &recordings,
        &PreviewOptions { template: "{n} - {fps}fps", numbering: NumberingScope::Global, gap_minutes: 15, only_paths: None, existing_names: &existing },
    );
    assert_eq!(plan.entries[0].conflict, PlanConflict::Exists);
    assert_eq!(plan.conflicts, 1);
}

#[test]
fn a_name_taken_above_the_take_is_not_its_conflict() {
    let take = nested("b.mp4", "Sessions", 1);
    // "2 - 60fps.mp4" exists in the scanned root, but the take is in Sessions.
    let existing = names_in("C:\\rec", &["2 - 60fps.mp4"]);
    let plan = build_plan(
        &[plain("a.mp4", 0), take],
        &PreviewOptions { template: "{n} - {fps}fps", numbering: NumberingScope::Global, gap_minutes: 15, only_paths: None, existing_names: &existing },
    );

    assert_eq!(plan.entries[1].to, "2 - 60fps.mp4");
    assert_eq!(plan.entries[1].conflict, PlanConflict::None);
}

#[test]
fn a_name_taken_in_the_takes_own_folder_is_a_conflict() {
    let existing = names_in("C:\\rec\\Sessions", &["2 - 60fps.mp4"]);
    let plan = build_plan(
        &[plain("a.mp4", 0), nested("b.mp4", "Sessions", 1)],
        &PreviewOptions { template: "{n} - {fps}fps", numbering: NumberingScope::Global, gap_minutes: 15, only_paths: None, existing_names: &existing },
    );

    assert_eq!(plan.entries[1].conflict, PlanConflict::Exists);
    assert_eq!(plan.conflicts, 1);
}

#[test]
fn existing_names_match_case_insensitively() {
    let recordings = vec![plain("raw.mp4", 0)];
    let existing = names_in("C:\\rec", &["1 - 60FPS.mp4"]);
    let plan = build_plan(
        &recordings,
        &PreviewOptions { template: "{n} - {fps}fps", numbering: NumberingScope::Global, gap_minutes: 15, only_paths: None, existing_names: &existing },
    );
    assert_eq!(plan.entries[0].conflict, PlanConflict::Exists);
}

#[test]
fn two_planned_files_cannot_share_a_target_name() {
    let plan = plan(&[plain("a.mp4", 0), plain("b.mp4", 200)], "{n} - {fps}fps", NumberingScope::Session);
    assert_eq!(plan.entries[0].conflict, PlanConflict::None);
    assert_eq!(plan.entries[1].conflict, PlanConflict::Duplicate);
    assert_eq!(plan.conflicts, 1);
}

#[test]
fn a_file_that_already_has_its_target_name_is_unchanged() {
    let recordings = vec![plain("1 - 60fps.mp4", 0)];
    let existing = names_in("C:\\rec", &["1 - 60fps.mp4"]);
    let plan = build_plan(
        &recordings,
        &PreviewOptions { template: "{n} - {fps}fps", numbering: NumberingScope::Global, gap_minutes: 15, only_paths: None, existing_names: &existing },
    );
    assert_eq!(plan.entries[0].conflict, PlanConflict::Unchanged);
    assert_eq!(plan.conflicts, 0);
}

#[test]
fn planning_a_subset_numbers_only_the_selected_files() {
    let first = plain("a.mp4", 0);
    let second = plain("b.mp4", 1);
    let mut only = HashSet::new();
    only.insert(second.path.clone());
    let plan = build_plan(
        &[first, second],
        &PreviewOptions {
            template: "{n} - {fps}fps",
            numbering: NumberingScope::Global,
            gap_minutes: 15,
            only_paths: Some(&only),
            existing_names: &BTreeMap::new(),
        },
    );
    assert_eq!(plan.entries.len(), 1);
    assert_eq!(plan.entries[0].to, "1 - 60fps.mp4");
}

#[test]
fn empty_input_produces_an_empty_plan() {
    let plan = build_plan(
        &[],
        &PreviewOptions {
            template: "{nn} - {fps}fps",
            numbering: NumberingScope::Session,
            gap_minutes: 30,
            only_paths: None,
            existing_names: &BTreeMap::new(),
        },
    );
    assert!(plan.entries.is_empty());
    assert_eq!(plan.template, "{nn} - {fps}fps");
    assert_eq!(plan.numbering, NumberingScope::Session);
    assert_eq!(plan.conflicts, 0);
}

#[test]
fn the_title_token_keeps_a_carried_title() {
    let mut take = plain("recording.mp4", 0);
    take.title = Some("Ranked grind".to_string());
    let planned = plan(&[take], "{title} - {n}", NumberingScope::Global);
    assert_eq!(planned.entries[0].to, "Ranked grind - 1.mp4");
}

#[test]
fn the_title_token_falls_back_to_the_current_name() {
    let planned = plan(&[plain("Holiday part 1.mp4", 0)], "{title} ({n})", NumberingScope::Global);
    assert_eq!(planned.entries[0].to, "Holiday part 1 (1).mp4");

    // A blank sidecar line is no more a title than a missing one.
    let mut blank = plain("clip.mkv", 0);
    blank.title = Some("   ".to_string());
    let planned = plan(&[blank], "{title} ({n})", NumberingScope::Global);
    assert_eq!(planned.entries[0].to, "clip (1).mkv");
}

#[test]
fn a_carried_title_is_sanitised_like_any_other_name() {
    let mut take = plain("recording.mp4", 0);
    take.title = Some("A/B: C".to_string());
    let planned = plan(&[take], "{title} {n}", NumberingScope::Global);
    assert_eq!(planned.entries[0].to, "A-B- C 1.mp4");
}

#[test]
fn every_entry_keeps_its_source_path_and_name() {
    let source = plain("OBS 2025-11-14.mp4", 0);
    let plan = plan(std::slice::from_ref(&source), "{n} - {fps}fps", NumberingScope::Global);
    assert_eq!(plan.entries[0].path, source.path);
    assert_eq!(plan.entries[0].from, source.file_name);
}

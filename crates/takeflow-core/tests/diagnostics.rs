use takeflow_core::model::{NumberingScope, ProbeStatus, Settings};
use takeflow_core::{diagnostics_text, with_preset, Diagnostics};

fn settings() -> Settings {
    Settings::default()
}

fn probe(path: Option<&str>) -> ProbeStatus {
    ProbeStatus { available: path.is_some(), path: path.map(str::to_string), error: path.is_none().then(|| "ffprobe was not found.".to_string()) }
}

fn report(settings: &Settings, folder: Option<&str>, probe: &ProbeStatus) -> String {
    diagnostics_text(&Diagnostics { version: "9.9.9", settings, folder, probe, takes: 12, skipped: 3 })
}

#[test]
fn the_version_and_the_resolved_ffprobe_are_in_the_report() {
    let text = report(&settings(), Some("C:/clips"), &probe(Some("C:/ffmpeg/bin/ffprobe.exe")));

    assert!(text.starts_with("Takeflow 9.9.9"), "{text}");
    assert!(text.contains("platform: "), "{text}");
    assert!(text.contains("config: "), "{text}");
    assert!(text.contains("folder: C:/clips"), "{text}");
    assert!(text.contains("takes: 12 scanned, 3 skipped"), "{text}");
    assert!(text.contains("ffprobe: C:/ffmpeg/bin/ffprobe.exe"), "{text}");
    assert!(text.contains("ffprobe setting: automatic"), "{text}");
}

#[test]
fn a_missing_ffprobe_is_reported_rather_than_left_blank() {
    let text = report(&settings(), None, &probe(None));

    assert!(text.contains("folder: none selected"), "{text}");
    assert!(text.contains("ffprobe: not found (ffprobe was not found.)"), "{text}");
}

#[test]
fn the_report_says_which_template_a_rename_would_use() {
    let mut settings = settings();
    settings.name_template = "{date} - {n}".to_string();
    let global = report(&settings, Some("C:/clips"), &probe(Some("ffprobe")));
    assert!(global.contains("template: {date} - {n} (global template)"), "{global}");

    // Built through the real entry point: a hand-written key has to guess the
    // platform's case rule, which is why this test disagreed with the app on
    // Linux and macOS.
    let mut settings = with_preset(settings, "C:/clips", Some("{session} {n}"));
    settings.numbering = NumberingScope::Session;
    settings.gap_minutes = 30;
    let preset = report(&settings, Some("C:/clips"), &probe(Some("ffprobe")));
    assert!(preset.contains("template: {session} {n} (folder preset)"), "{preset}");
    assert!(preset.contains("numbering: restarts per session, session gap 30 min"), "{preset}");
}

#[test]
fn an_explicit_ffprobe_setting_is_named() {
    let mut settings = settings();
    settings.ffprobe_path = Some("D:/tools/ffprobe.exe".to_string());
    let text = report(&settings, None, &probe(Some("D:/tools/ffprobe.exe")));

    assert!(text.contains("ffprobe setting: D:/tools/ffprobe.exe"), "{text}");
}

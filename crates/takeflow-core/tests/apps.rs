use takeflow_core::{app_key, detect_app, group_by_app, Recording, UNKNOWN_APP};

const BASE: i64 = 1_763_137_200_000;
const MINUTE: i64 = 60_000;

fn recording(name: &str, app: Option<&str>) -> Recording {
    Recording {
        path: format!("C:\\rec\\{name}"),
        file_name: name.to_string(),
        ext: ".mp4".to_string(),
        size_bytes: 1000,
        created_at_ms: BASE,
        modified_at_ms: BASE,
        media: None,
        probe_error: None,
        app: app.map(str::to_string),
        title: None,
    }
}

#[test]
fn recorder_file_names_name_the_app() {
    assert_eq!(detect_app("Valorant 2026-11-22 12-19-34.mp4", None).as_deref(), Some("Valorant"));
    assert_eq!(detect_app("Apex Legends 2026.11.22 - 12.19.34.05.DVR.mp4", None).as_deref(), Some("Apex Legends"));
    assert_eq!(detect_app("Rocket League 2024-03-01 21-04-11.mkv", None).as_deref(), Some("Rocket League"));
    assert_eq!(detect_app("Elden Ring 20260301_121934.mp4", None).as_deref(), Some("Elden Ring"));
}

#[test]
fn a_container_title_beats_the_file_name() {
    assert_eq!(detect_app("2026-11-22 12-19-34.mp4", Some("Hades II")).as_deref(), Some("Hades II"));
    // A title that is only a recorder's own label is no better than the name.
    assert_eq!(detect_app("Hades II 2026-11-22 12-19-34.mp4", Some("Replay")), Some("Hades II".to_string()));
}

#[test]
fn obs_default_names_stay_unidentified() {
    assert_eq!(detect_app("2026-11-22 12-19-34.mp4", None), None);
    assert_eq!(detect_app("Replay 2026-11-22 12-19-34.mp4", None), None);
    assert_eq!(detect_app("take1.mp4", None), None);
    assert_eq!(detect_app("Desktop 2026-11-22 12-19-34.mp4", None), None);
}

#[test]
fn name_differences_do_not_split_a_group() {
    assert_eq!(app_key("Apex Legends"), app_key("apex_legends"));
    assert_eq!(app_key("Apex  Legends!"), app_key("apexlegends"));

    let recordings = [recording("a.mp4", Some("Apex Legends")), recording("b.mp4", Some("apex legends")), recording("c.mp4", Some("Valorant"))];
    let groups = group_by_app(&recordings);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].name, "Apex Legends");
    assert_eq!(groups[0].recordings.len(), 2);
    assert_eq!(groups[1].name, "Valorant");
}

#[test]
fn unidentified_takes_share_one_group_at_the_end() {
    let recordings = [
        recording("2026-11-22 12-19-34.mp4", None),
        recording("Valorant 2026-11-22 12-19-34.mp4", Some("Valorant")),
        recording("2026-11-22 13-19-34.mp4", None),
    ];
    let groups = group_by_app(&recordings);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].name, "Valorant");
    assert!(groups[1].is_unknown());
    assert_eq!(groups[1].name, UNKNOWN_APP);
    assert_eq!(groups[1].recordings.len(), 2);
    assert_eq!(groups[1].size_bytes, 2000);
}

#[test]
fn groups_are_ordered_by_size_then_name() {
    let recordings = [
        recording("a.mp4", Some("Valorant")),
        recording("b.mp4", Some("Hades")),
        recording("c.mp4", Some("Hades")),
        recording("d.mp4", Some("Apex")),
        recording("e.mp4", Some("Apex")),
    ];
    let groups = group_by_app(&recordings);
    let names: Vec<&str> = groups.iter().map(|group| group.name.as_str()).collect();
    assert_eq!(names, ["Apex", "Hades", "Valorant"]);
}

#[test]
fn takes_in_a_group_are_in_date_created_order() {
    let mut later = recording("b.mp4", Some("Valorant"));
    later.created_at_ms = BASE + 30 * MINUTE;
    let groups = group_by_app(&[later, recording("a.mp4", Some("Valorant"))]);
    assert_eq!(groups[0].recordings[0].file_name, "a.mp4");
    assert_eq!(groups[0].recordings[1].file_name, "b.mp4");
}

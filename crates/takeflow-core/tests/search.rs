use takeflow_core::{group_into_sessions, AppGroup, MediaInfo, Query, Recording, UNKNOWN_APP};

const BASE: i64 = 1_763_137_200_000;

fn take(name: &str) -> Recording {
    Recording {
        path: format!("C:\\rec\\{name}"),
        file_name: name.to_string(),
        ext: ".mp4".to_string(),
        size_bytes: 1000,
        created_at_ms: BASE,
        modified_at_ms: BASE,
        media: None,
        probe_error: None,
        app: None,
        title: None,
    }
}

fn at(mut recording: Recording, offset_ms: i64) -> Recording {
    recording.created_at_ms = BASE + offset_ms;
    recording.modified_at_ms = recording.created_at_ms;
    recording
}

fn app(recording: Recording, name: &str) -> Recording {
    Recording { app: Some(name.to_string()), ..recording }
}

fn sidecar(recording: Recording, title: &str) -> Recording {
    Recording { title: Some(title.to_string()), ..recording }
}

fn container(recording: Recording, title: &str) -> Recording {
    Recording { media: Some(MediaInfo { title: Some(title.to_string()), ..MediaInfo::default() }), ..recording }
}

fn group(name: &str, recordings: Vec<Recording>) -> AppGroup {
    AppGroup { name: name.to_string(), key: name.to_lowercase(), recordings, size_bytes: 0, duration_sec: 0.0 }
}

#[test]
fn a_blank_query_keeps_everything() {
    let query = Query::new("   \n\t");
    assert!(query.is_empty());

    let unnamed = take("2026-11-22 12-19-34.mp4");
    assert!(query.matches_recording(&unnamed));

    let sessions = group_into_sessions(&[unnamed], 15);
    assert!(query.matches_session(&sessions[0]));
    assert!(query.session_matches_name(&sessions[0]));
    assert_eq!(query.shown_in_sessions(&sessions), 1);
    assert_eq!(query.shown_in_groups(&[group(UNKNOWN_APP, sessions[0].recordings.clone())]), 1);
}

#[test]
fn a_file_name_matches_on_any_part_of_it_whatever_the_case() {
    let ranked = take("Valorant ranked 3.mp4");
    assert!(Query::new("VALORANT").matches_recording(&ranked));
    assert!(Query::new("ranked 3").matches_recording(&ranked));
    // Every term has to land somewhere: "ranked" is in the name, "corpse" is not.
    assert!(!Query::new("valorant corpse").matches_recording(&ranked));
}

#[test]
fn whitespace_splits_terms_and_order_does_not_matter() {
    let name = take("Rocket League 2024-03-01 21-04-11.mkv");
    assert!(Query::new("  league   ROCKET ").matches_recording(&name));
    assert!(!Query::new("rocket").matches_recording(&take("Apex Legends 2026-11-22 12-19-34.mp4")));
}

#[test]
fn the_title_a_take_was_given_is_searchable() {
    assert!(Query::new("boss fight").matches_recording(&sidecar(take("2026-11-22 12-19-34.mp4"), "Boss fight, phase two")));
    assert!(Query::new("phase two").matches_recording(&sidecar(take("2026-11-22 12-19-34.mp4"), "Boss fight, phase two")));
}

#[test]
fn the_container_title_is_searchable() {
    let recording = container(take("2026-11-22 12-19-34.mp4"), "Hades II");
    assert!(Query::new("hades").matches_recording(&recording));
}

#[test]
fn the_game_or_app_is_searchable() {
    // A recorder's numbered default name says nothing; the app it came from does.
    let recording = app(take("2026-11-22 12-19-34.mp4"), "Apex Legends");
    assert!(Query::new("apex").matches_recording(&recording));
    assert!(!Query::new("hades").matches_recording(&recording));
}

#[test]
fn terms_may_match_different_fields_of_the_same_take() {
    let recording = sidecar(app(take("2026-11-22 12-19-34.mp4"), "Apex Legends"), "ranked finals");
    assert!(Query::new("apex finals").matches_recording(&recording));
    assert!(!Query::new("apex mythic").matches_recording(&recording));
}

#[test]
fn punctuation_and_apostrophes_do_not_hide_a_name() {
    let recording = take("Tom Clancy's Rainbow Six Siege 2026-01-02 03-04-05.mp4");
    assert!(Query::new("rainbow six").matches_recording(&recording));
    assert!(Query::new("clancy's").matches_recording(&recording));
}

#[test]
fn a_titled_session_keeps_all_of_its_takes() {
    let recordings = vec![
        app(at(take("Hades II 2026-11-22 12-19-34.mp4"), 0), "Hades II"),
        sidecar(app(at(take("2026-11-22 12-20-04.mp4"), 30_000), "Hades II"), "Boss fight"),
    ];
    let sessions = group_into_sessions(&recordings, 15);
    assert_eq!(sessions.len(), 1);

    let query = Query::new("boss");
    assert!(query.session_matches_name(&sessions[0]));
    assert!(query.matches_session(&sessions[0]));
    // Both takes are shown: it was the session that answered, not one take.
    assert_eq!(query.shown_in_sessions(&sessions), 2);
}

#[test]
fn a_session_survives_on_one_matching_take_and_shows_only_what_matched() {
    let recordings =
        vec![app(at(take("Hades II 2026-11-22 12-19-34.mp4"), 0), "Hades II"), app(at(take("Hades II 2026-11-22 12-20-04.mp4"), 30_000), "Hades II")];
    let sessions = group_into_sessions(&recordings, 15);
    assert_eq!(sessions.len(), 1);

    let one = Query::new("12-19-34");
    assert!(!one.session_matches_name(&sessions[0]));
    assert!(one.matches_session(&sessions[0]));
    assert_eq!(one.shown_in_sessions(&sessions), 1);
}

#[test]
fn a_session_with_nothing_matching_is_dropped() {
    let recordings = vec![app(take("Hades II 2026-11-22 12-19-34.mp4"), "Hades II")];
    let sessions = group_into_sessions(&recordings, 15);
    let query = Query::new("valorant");
    assert!(!query.matches_session(&sessions[0]));
    assert_eq!(query.shown_in_sessions(&sessions), 0);
}

#[test]
fn an_app_card_answers_to_its_game_without_any_take_naming_it() {
    let card = group("Valorant", vec![take("2026-11-22 12-19-34.mp4")]);
    let query = Query::new("valorant");
    // No take carries the name; the card does.
    assert!(!query.matches_recording(&card.recordings[0]));
    assert!(query.group_matches_name(&card));
    assert!(query.matches_group(&card));
    assert_eq!(query.shown_in_groups(std::slice::from_ref(&card)), 1);
}

#[test]
fn an_app_card_shows_the_takes_that_matched_when_the_game_does_not() {
    let card = group("Hades II", vec![take("Hades II 2026-11-22 12-19-34.mp4"), sidecar(take("Hades II 2026-11-22 12-20-04.mp4"), "Boss fight")]);
    let query = Query::new("boss");
    assert!(!query.group_matches_name(&card));
    assert!(query.matches_group(&card));
    assert_eq!(query.shown_in_groups(&[card]), 1);
}

#[test]
fn a_query_matching_neither_card_nor_take_shows_nothing() {
    let card = group("Hades II", vec![take("Hades II 2026-11-22 12-19-34.mp4")]);
    let query = Query::new("celeste");
    assert!(!query.matches_group(&card));
    assert_eq!(query.shown_in_groups(&[card]), 0);
}

#[test]
fn a_titled_session_draws_every_take_it_holds() {
    let recordings = vec![at(take("Hades II 2026-11-22 12-19-34.mp4"), 0), sidecar(at(take("2026-11-22 12-20-04.mp4"), 30_000), "Boss fight")];
    let sessions = group_into_sessions(&recordings, 15);
    let query = Query::new("boss fight");

    let shown = query.shown_in_session(&sessions[0]);
    assert_eq!(shown.len(), 2);
    // Capture order is the card's order, filtered or not.
    assert_eq!(shown[0].created_at_ms, BASE);
    assert_eq!(shown[1].created_at_ms, BASE + 30_000);
}

#[test]
fn a_card_matching_on_one_take_draws_only_the_takes_that_matched() {
    let recordings = vec![at(take("Hades II 2026-11-22 12-19-34.mp4"), 0), at(take("Hades II 2026-11-22 12-20-04.mp4"), 30_000)];
    let sessions = group_into_sessions(&recordings, 15);

    let one = Query::new("12-20-04");
    let shown = one.shown_in_session(&sessions[0]);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].created_at_ms, BASE + 30_000);
    assert!(Query::new("celeste").shown_in_session(&sessions[0]).is_empty());
}

#[test]
fn an_app_card_named_by_the_query_draws_every_take() {
    let card = group("Hades II", vec![take("2026-11-22 12-19-34.mp4"), take("2026-11-22 12-20-04.mp4")]);
    assert_eq!(Query::new("hades").shown_in_group(&card).len(), 2);
}

#[test]
fn the_counts_are_the_sum_of_what_the_cards_draw() {
    let recordings = vec![sidecar(at(take("Hades II 2026-11-22 12-19-34.mp4"), 0), "Boss fight"), at(take("Hades II 2026-11-22 12-20-04.mp4"), 30_000)];
    let sessions = group_into_sessions(&recordings, 15);
    let apps = vec![group("Hades II", recordings.clone())];

    for raw in ["", "hades", "boss", "12-20-04", "celeste"] {
        let query = Query::new(raw);
        let from_sessions: usize = sessions.iter().map(|session| query.shown_in_session(session).len()).sum();
        let from_groups: usize = apps.iter().map(|card| query.shown_in_group(card).len()).sum();
        assert_eq!(query.shown_in_sessions(&sessions), from_sessions, "{raw:?}");
        assert_eq!(query.shown_in_groups(&apps), from_groups, "{raw:?}");
    }
}

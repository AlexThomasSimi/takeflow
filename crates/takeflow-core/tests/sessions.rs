use takeflow_core::{capture_time_ms, group_into_sessions, sort_recordings, MediaInfo, Recording, GAP_NONE};

const BASE: i64 = 1_763_137_200_000;
const MINUTE: i64 = 60_000;

fn recording(name: &str, offset_minutes: f64) -> Recording {
    let created = BASE + (offset_minutes * MINUTE as f64).round() as i64;
    Recording {
        path: format!("C:\\rec\\{}", name),
        file_name: name.to_string(),
        ext: ".mp4".to_string(),
        size_bytes: 1024,
        created_at_ms: created,
        modified_at_ms: created,
        media: None,
        probe_error: None,
        app: None,
        title: None,
    }
}

fn names(session: &takeflow_core::Session) -> Vec<String> {
    session.recordings.iter().map(|recording| recording.file_name.clone()).collect()
}

#[test]
fn empty_library_has_no_sessions() {
    assert!(group_into_sessions(&[], 15).is_empty());
}

#[test]
fn a_single_recording_forms_one_session() {
    let sessions = group_into_sessions(&[recording("a.mp4", 0.0)], 15);
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].index, 0);
    assert_eq!(names(&sessions[0]), vec!["a.mp4"]);
}

#[test]
fn no_gap_gives_every_take_a_session_of_its_own() {
    // Two takes captured at the same instant still split, because "None" means the
    // list is not grouped at all rather than grouped by a very small gap.
    let sessions = group_into_sessions(&[recording("a.mp4", 0.0), recording("b.mp4", 0.1), recording("c.mp4", 0.1)], GAP_NONE);

    assert_eq!(sessions.len(), 3);
    assert_eq!(names(&sessions[0]), vec!["a.mp4"]);
    assert_eq!(names(&sessions[2]), vec!["c.mp4"]);
    assert!(sessions.iter().all(|session| session.recordings.len() == 1));
}

#[test]
fn takes_inside_the_gap_share_a_session() {
    let sessions = group_into_sessions(&[recording("a.mp4", 0.0), recording("b.mp4", 4.9), recording("c.mp4", 14.0)], 15);
    assert_eq!(sessions.len(), 1);
    assert_eq!(names(&sessions[0]), vec!["a.mp4", "b.mp4", "c.mp4"]);
}

#[test]
fn a_gap_larger_than_the_threshold_starts_a_new_session() {
    let sessions = group_into_sessions(&[recording("a.mp4", 0.0), recording("b.mp4", 6.0)], 5);
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0].recordings.len(), 1);
    assert_eq!(sessions[1].recordings.len(), 1);
}

#[test]
fn a_gap_equal_to_the_threshold_stays_in_the_session() {
    let sessions = group_into_sessions(&[recording("a.mp4", 0.0), recording("b.mp4", 15.0)], 15);
    assert_eq!(sessions.len(), 1);
}

#[test]
fn gaps_compare_consecutive_takes_not_the_session_start() {
    let takes = [recording("a.mp4", 0.0), recording("b.mp4", 10.0), recording("c.mp4", 20.0)];
    assert_eq!(group_into_sessions(&takes, 15).len(), 1);
    assert_eq!(group_into_sessions(&takes, 5).len(), 3);
}

#[test]
fn recordings_sort_by_date_created_with_exact_times() {
    let sessions = group_into_sessions(&[recording("late.mp4", 2.0), recording("first.mp4", 0.0), recording("middle.mp4", 1.0)], 120);
    assert_eq!(names(&sessions[0]), vec!["first.mp4", "middle.mp4", "late.mp4"]);
}

#[test]
fn identical_creation_times_fall_back_to_file_name() {
    let sessions = group_into_sessions(&[recording("z.mp4", 1.0), recording("a.mp4", 1.0), recording("m.mp4", 1.0)], 15);
    assert_eq!(names(&sessions[0]), vec!["a.mp4", "m.mp4", "z.mp4"]);
}

#[test]
fn session_indexes_and_timestamps_are_correct() {
    let sessions = group_into_sessions(&[recording("a.mp4", 0.0), recording("b.mp4", 3.0), recording("c.mp4", 40.0)], 15);
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0].index, 0);
    assert_eq!(sessions[0].start_ms, BASE);
    assert_eq!(sessions[0].end_ms, BASE + 3 * MINUTE);
    assert_eq!(sessions[1].index, 1);
    assert_eq!(sessions[1].start_ms, BASE + 40 * MINUTE);
}

#[test]
fn the_120_minute_gap_merges_distant_takes() {
    let sessions = group_into_sessions(&[recording("a.mp4", 0.0), recording("b.mp4", 60.0), recording("c.mp4", 120.0)], 120);
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].recordings.len(), 3);
}

#[test]
fn sorting_does_not_mutate_the_source_slice() {
    let input = vec![recording("b.mp4", 5.0), recording("a.mp4", 0.0)];
    let ordered = sort_recordings(&input);
    assert_eq!(input[0].file_name, "b.mp4");
    assert_eq!(ordered[0].file_name, "a.mp4");
}

#[test]
fn sessions_contain_every_recording_exactly_once() {
    let input: Vec<Recording> = (0..25).map(|index| recording(&format!("{}.mp4", index), index as f64 * 7.0)).collect();
    let sessions = group_into_sessions(&input, 15);
    let collected: usize = sessions.iter().map(|session| session.recordings.len()).sum();
    assert_eq!(collected, input.len());
}

#[test]
fn copying_a_folder_does_not_reorder_its_takes() {
    // Three takes twenty minutes apart, copied an hour later: every file gets one
    // copy-time creation stamp, and only the surviving modification time says
    // when it was actually recorded.
    const COPY_TIME: i64 = BASE + 600 * MINUTE;
    let takes = [("a.mp4", 2.0), ("b.mp4", 22.0), ("c.mp4", 42.0)];
    let recordings: Vec<Recording> = takes
        .iter()
        .map(|(name, end)| {
            let end_ms = BASE + (*end * MINUTE as f64).round() as i64;
            Recording { created_at_ms: capture_time_ms(COPY_TIME, end_ms), modified_at_ms: end_ms, ..recording(name, 0.0) }
        })
        .collect();

    let sessions = group_into_sessions(&recordings, 15);
    assert_eq!(sessions.len(), 3);
    let order: Vec<String> = sessions.iter().flat_map(names).collect();
    assert_eq!(order, vec!["a.mp4", "b.mp4", "c.mp4"]);

    // The same files ordered by the copy stamp alone would collapse into one
    // session sorted by name, which is the bug this guards.
    let by_copy_time: Vec<Recording> = takes.iter().map(|(name, _)| Recording { created_at_ms: COPY_TIME, ..recording(name, 0.0) }).collect();
    assert_eq!(group_into_sessions(&by_copy_time, 15).len(), 1);
}

#[test]
fn a_session_takes_the_first_title_its_takes_carry() {
    let first = recording("a.mp4", 0.0);
    let mut second = recording("b.mp4", 1.0);
    second.title = Some("  Ranked grind  ".to_string());
    let mut later = recording("c.mp4", 40.0);
    later.title = Some("Practice".to_string());

    let sessions = group_into_sessions(&[first, second, later], 15);

    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0].title.as_deref(), Some("Ranked grind"), "whitespace is trimmed");
    assert_eq!(sessions[1].title.as_deref(), Some("Practice"), "each session has its own title");
}

#[test]
fn a_sessions_title_can_come_from_the_container() {
    let mut take = recording("a.mp4", 0.0);
    take.media = Some(MediaInfo { title: Some("Nightfall run".to_string()), ..MediaInfo::default() });

    assert_eq!(group_into_sessions(&[take], 15)[0].title.as_deref(), Some("Nightfall run"));
}

#[test]
fn a_title_written_beside_a_take_wins_over_the_containers() {
    let mut take = recording("a.mp4", 0.0);
    take.media = Some(MediaInfo { title: Some("Window: something".to_string()), ..MediaInfo::default() });
    take.title = Some("Ranked grind".to_string());

    assert_eq!(group_into_sessions(&[take], 15)[0].title.as_deref(), Some("Ranked grind"));
}

#[test]
fn a_blank_title_leaves_the_session_unnamed() {
    let mut take = recording("a.mp4", 0.0);
    take.title = Some("   ".to_string());
    take.media = Some(MediaInfo { title: Some(String::new()), ..MediaInfo::default() });

    assert_eq!(group_into_sessions(&[take], 15)[0].title, None, "an empty title is no title");
}

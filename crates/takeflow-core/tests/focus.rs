use takeflow_core::Focus;

#[test]
fn a_dialog_starts_with_nothing_focused() {
    let focus = Focus::default();
    assert_eq!(focus.resolve(4), None);
}

#[test]
fn stepping_down_enters_at_the_top_and_up_at_the_bottom() {
    let mut focus = Focus::default();
    focus.step(3, 1);
    assert_eq!(focus.resolve(3), Some(0));
    focus.clear();
    focus.step(3, -1);
    assert_eq!(focus.resolve(3), Some(2));
}

#[test]
fn the_cursor_stops_at_both_ends_instead_of_wrapping() {
    let mut focus = Focus::default();
    for _ in 0..6 {
        focus.step(3, 1);
    }
    assert_eq!(focus.resolve(3), Some(2));
    for _ in 0..6 {
        focus.step(3, -1);
    }
    assert_eq!(focus.resolve(3), Some(0));
}

#[test]
fn a_list_that_shrinks_leaves_the_cursor_on_its_last_row() {
    let mut focus = Focus::default();
    focus.step(4, 1);
    focus.step(4, 1);
    focus.step(4, 1);
    assert_eq!(focus.resolve(4), Some(2));
    // The focused take was named and went to the bottom of a shorter list.
    assert_eq!(focus.resolve(1), Some(0));
    assert_eq!(focus.resolve(3), Some(2));
}

#[test]
fn a_list_with_no_rows_has_nothing_to_focus() {
    let mut focus = Focus::default();
    focus.step(0, 1);
    assert_eq!(focus.resolve(0), None);
    focus.step(2, 1);
    assert_eq!(focus.resolve(2), Some(0));
    focus.step(0, 1);
    assert_eq!(focus.resolve(0), None);
}

#[test]
fn a_zero_step_leaves_the_cursor_where_it_was() {
    let mut focus = Focus::default();
    focus.step(5, 1);
    focus.step(5, 1);
    focus.step(5, 0);
    assert_eq!(focus.resolve(5), Some(1));
}

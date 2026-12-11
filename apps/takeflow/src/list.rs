//! The content column from `apps/takeflow/ui/index.html`: the "Library" head with
//! its four stats, the selection toolbar, and the take list grouped into session
//! cards. Row text comes from the plan that `takeflow-core` builds, so the
//! "New name" column is the real preview, not a guess.

use std::collections::HashMap;

use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Rect, Sense, Ui};
use takeflow_core::{PlanConflict, PlanEntry, Query, Recording, RenamePlan};

use crate::format;
use crate::motion::{self, Motion};
use crate::state::{Library, LibraryView, RenameScope};
use crate::theme;

pub fn show(ui: &mut Ui, library: &mut Library, motion: &mut Motion) {
    head(ui, library);
    search_row(ui, library);
    toolbar(ui, library);
    if let Some(problem) = library.config_problem.clone() {
        // Settings that could not be read are not a blank slate: say so, and keep
        // the file so it can be fixed instead of being written over.
        let detail = format!(
            "{} could not be read: {problem}. Takeflow opened on its defaults and will not write over that file — fix or move it, then reload.",
            takeflow_core::config_path().display()
        );
        ui.add_space(6.0);
        if theme::banner_action(ui, motion, "Settings could not be loaded", &detail, theme::BAD, Some("Reload"), true) {
            library.reload_config();
        }
    }
    if let Some(error) = library.plan_error.clone() {
        ui.add_space(6.0);
        theme::banner(ui, motion, "Preview unavailable", &error, theme::BAD);
    }
    if library.can_recover() {
        // An interrupted rename is more urgent than any report: files may still
        // be sitting under a temporary name.
        let count = library.recovery.as_ref().map(|journal| journal.entries.len()).unwrap_or(0);
        let detail = format!(
            "A rename never finished. {count} take{} may still be under a temporary name; Takeflow can put the names back.",
            if count == 1 { "" } else { "s" }
        );
        ui.add_space(6.0);
        if theme::banner_action(ui, motion, "A rename was interrupted", &detail, theme::WARN, Some("Restore"), true) {
            library.request_recover();
        }
    } else if let Some(report) = library.report.clone() {
        let failed = report.failed.len();
        let title = if library.report_is_undo {
            format!("{} restored · {failed} failed", report.renamed.len())
        } else {
            format!("{} renamed · {failed} failed", report.renamed.len())
        };
        let detail = match report.failed.first() {
            Some(failure) => format!("Finished in {} ms · {}", report.duration_ms, failure.error),
            None => format!("Finished in {} ms · original names are preserved for anything that failed.", report.duration_ms),
        };
        ui.add_space(6.0);
        let undo = library.can_undo();
        if theme::banner_action(ui, motion, &title, &detail, if failed > 0 { theme::WARN } else { theme::OK }, if undo { Some("Undo") } else { None }, undo) {
            library.request_undo();
        }
    } else if library.can_undo() {
        // The dialog is gone, but the rename that just happened can still be undone.
        let count = library.undo.as_ref().map(|record| record.pairs.len()).unwrap_or(0);
        let older = library.undo_runs.saturating_sub(1);
        let detail = if older > 0 {
            format!(
                "{} file{} back to the name{} before. {older} earlier rename{} can be undone after this one.",
                count,
                if count == 1 { " goes" } else { "s go" },
                if count == 1 { " it had" } else { "s they had" },
                if older == 1 { "" } else { "s" }
            )
        } else {
            format!("{} file{} back to the name{} before.", count, if count == 1 { " goes" } else { "s go" }, if count == 1 { " it had" } else { "s they had" })
        };
        ui.add_space(6.0);
        if theme::banner_action(ui, motion, "The last rename can be undone", &detail, theme::MUTED, Some("Undo"), true) {
            library.request_undo();
        }
    }

    if !library.missing_takes.is_empty() {
        // The rows stay until a read confirms the folder; the banner names what a
        // rescan would change, and says the removal was not Takeflow's doing.
        let count = library.missing_takes.len();
        let (takes, verb) = if count == 1 { ("take", "is") } else { ("takes", "are") };
        let title = format!("{count} {takes} {verb} no longer in the folder");
        let detail = "Nothing was removed by Takeflow. A rescan shows what the folder holds now.";
        ui.add_space(6.0);
        if theme::banner_action(ui, motion, &title, detail, theme::WARN, Some("Rescan"), true) {
            library.rescan();
        }
    }

    if !library.new_takes.is_empty() {
        // Takes that landed after the scan are an offer, not an action: the button
        // opens the review, and the rename still waits for the dialog's confirm.
        let count = library.new_takes.len();
        let (takes, them) = if count == 1 { ("take", "it") } else { ("takes", "them") };
        let title = format!("{count} new or changed {takes} since the scan");
        let detail = format!("Nothing has been renamed. Preview the names Takeflow would give {them}, then confirm what moves.");
        ui.add_space(6.0);
        if theme::banner_action(ui, motion, &title, &detail, theme::ACCENT, Some("Preview"), true) {
            library.review_new_takes();
        }
    }

    ui.add_space(4.0);
    egui::ScrollArea::vertical().id_salt("takeflow-library").auto_shrink([false; 2]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 10.0);
        ui.set_width(ui.available_width());
        list_body(ui, library, motion);
    });
}

fn head(ui: &mut Ui, library: &Library) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 58.0), Sense::hover());
    let painter = ui.painter();
    let top = rect.top() + 2.0;

    painter.text(pos2(rect.left(), top), Align2::LEFT_TOP, "Library", FontId::proportional(25.0), theme::INK);

    let subtitle = match (library.folder.as_deref(), library.view) {
        (Some(folder), LibraryView::Apps) => format!("{} · grouped by game or app", format::folder_label(folder)),
        (Some(folder), LibraryView::Sessions) => format!("{} · sorted by capture time", format::folder_label(folder)),
        (Some(folder), LibraryView::None) => format!("{} · one list, nothing grouped", format::folder_label(folder)),
        (None, _) => "Choose a folder to see your takes grouped into sessions".to_string(),
    };
    let subtitle = theme::single_line(painter, &subtitle, FontId::proportional(11.5), theme::MUTED, width * 0.6);
    painter.galley(pos2(rect.left(), top + 31.0), subtitle, theme::MUTED);

    // The same totals the library reports everywhere else, from one core rule.
    let totals = takeflow_core::summarize(&library.recordings);
    let duration = totals.duration_sec;
    let size = totals.bytes;

    // The four numbers count up to what the scan found, so a folder landing
    // reads as work finishing rather than as four labels swapped between two
    // frames. egui keeps each value by id and stops asking for frames once it
    // reaches its target, so a settled window pays one lookup here and nothing
    // else.
    let settling = 0.45;
    let shown_size = settle(ui, "library-size", size as f32, settling) as u64;
    let shown_runtime = settle(ui, "library-runtime", duration as f32, settling) as f64;
    let shown_sessions = settle(ui, "library-sessions", library.sessions.len() as f32, settling).round() as usize;
    let shown_recordings = settle(ui, "library-recordings", library.recordings.len() as f32, settling).round() as usize;
    let stats = [
        ("SIZE", if size > 0 { format::format_bytes(shown_size) } else { "—".to_string() }),
        ("RUNTIME", format::format_runtime(shown_runtime.max(0.0))),
        ("SESSIONS", shown_sessions.to_string()),
        ("RECORDINGS", shown_recordings.to_string()),
    ];

    let mut right = rect.right();
    for (label, value) in stats.iter().rev() {
        let value_galley = painter.layout_no_wrap(value.clone(), FontId::proportional(17.0), theme::INK);
        let label_galley = painter.layout_no_wrap((*label).to_string(), FontId::proportional(9.0), theme::FAINT);
        let width = value_galley.size().x.max(label_galley.size().x);

        painter.galley(pos2(right - value_galley.size().x, top), value_galley, theme::INK);
        painter.galley(pos2(right - label_galley.size().x, top + 22.0), label_galley, theme::FAINT);
        right -= width + 26.0;
    }
}

/// A number easing towards `target` over `time`. Keyed by `salt`, so the value
/// survives the frame and only moves when the target does.
fn settle(ui: &Ui, salt: &str, target: f32, time: f32) -> f32 {
    ui.ctx().animate_value_with_time(egui::Id::unique(salt), target, time)
}

/// The search field above the list. It is a filter over what the scan already
/// found — names, the titles takes were given, games and apps, session names —
/// and the count on the right says how much of the folder it kept.
fn search_row(ui: &mut Ui, library: &mut Library) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    let field_width = (rect.width() * 0.36).clamp(170.0, 300.0);
    let field = Rect::from_min_size(pos2(rect.left() + 2.0, rect.top() + 2.0), vec2(field_width, 28.0));

    let response = ui.scope_builder(egui::UiBuilder::new().max_rect(field), |ui| theme::input(ui, &mut library.search)).inner;

    // The hint is painted rather than set as the field's text: the text is the
    // query, and a hint in it would be searched for.
    if library.search.is_empty() {
        ui.painter().text(
            pos2(field.left() + 10.0, field.center().y),
            Align2::LEFT_CENTER,
            "Search names, apps, sessions",
            FontId::monospace(11.0),
            theme::FAINT,
        );
    }

    // Escape in the field is the keyboard way out, and the Clear button is the
    // one the pointer finds.
    if response.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
        library.search.clear();
    }

    let query = Query::new(&library.search);
    if query.is_empty() {
        return;
    }

    let clear = Rect::from_center_size(pos2(rect.right() - 24.0, rect.center().y), vec2(48.0, 24.0));
    let shown = kept_takes(library, &query);
    let total = library.recordings.len();
    let text = format!("{shown} of {total} take{}", if total == 1 { "" } else { "s" });
    let galley = ui.painter().layout_no_wrap(text, FontId::proportional(10.5), theme::MUTED);
    ui.painter().galley(pos2(clear.left() - 10.0 - galley.size().x, rect.center().y - galley.size().y / 2.0), galley, theme::MUTED);

    if theme::button_at(ui, clear.center(), "Clear", theme::Kind::Ghost, true) {
        library.search.clear();
    }
}

/// How many takes the search leaves in the view on screen. The field's count and
/// the empty state read the same number, from the same core rule.
fn kept_takes(library: &Library, query: &Query) -> usize {
    match library.view {
        LibraryView::Sessions => query.shown_in_sessions(&library.sessions),
        LibraryView::Apps => query.shown_in_groups(&library.apps),
        LibraryView::None => library.recordings.iter().filter(|recording| query.matches_recording(recording)).count(),
    }
}

fn toolbar(ui: &mut Ui, library: &mut Library) {
    // The checkbox and the count follow the list, not the folder: a search can
    // hide takes that are still selected, and that is said out loud rather than
    // quietly dropped or quietly renamed.
    let total = library.recordings.len();
    let visible = library.visible_paths();
    let chosen = visible.iter().filter(|path| library.selected.contains(*path)).count();
    let hidden = library.selected.len() - chosen;
    let shown = visible.len();
    let all = shown > 0 && chosen == shown;

    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    let box_rect = Rect::from_min_size(pos2(rect.left() + 2.0, rect.center().y - 7.5), vec2(15.0, 15.0));

    if shown > 0 && theme::checkbox_at(ui, box_rect, all, chosen > 0 && !all, "select-all") {
        library.select_all_shown();
    }

    let painter = ui.painter().clone();
    let label = match (chosen, hidden) {
        (0, 0) => "Select all".to_string(),
        (0, hidden) => format!("{hidden} selected · hidden by search"),
        (chosen, 0) => format!("{chosen} selected"),
        (chosen, hidden) => format!("{chosen} selected · {hidden} hidden by search"),
    };
    // "3 selected · 120 hidden by search" must not run under the buttons.
    let label_x = box_rect.right() + 8.0;
    let galley = theme::single_line(&painter, &label, FontId::proportional(11.5), theme::MUTED, (rect.right() - 502.0 - label_x).max(40.0));
    painter.galley(pos2(label_x, rect.center().y - galley.size().y / 2.0), galley.clone(), theme::MUTED);

    // `#clear-selection`: only there while something is selected, and it drops the
    // hidden part too, because `Clear` is the way out of every selected take.
    let mut cursor = label_x + galley.size().x + 8.0;
    if chosen > 0 || hidden > 0 {
        let clear = Rect::from_center_size(pos2(cursor + 21.0, rect.center().y), vec2(42.0, 24.0));
        if theme::button_at(ui, clear.center(), "Clear", theme::Kind::Ghost, true) {
            library.selected.clear();
        }
        cursor = clear.right() + 10.0;
    }

    if library.scanning && total > 0 {
        // The rows are already on screen; this is what is still missing from them,
        // and it is also why the rename buttons stay disabled.
        let text = format!("reading metadata · {} of {}", library.probed.min(total), total);
        let galley = painter.layout_no_wrap(text, FontId::proportional(10.5), theme::MUTED);
        painter.galley(pos2(cursor, rect.center().y - galley.size().y / 2.0), galley, theme::MUTED);
    } else if library.skipped > 0 {
        let text = format!("{} non-video file{} ignored", library.skipped, if library.skipped == 1 { "" } else { "s" });
        let galley = painter.layout_no_wrap(text, FontId::proportional(10.5), theme::FAINT);
        painter.galley(pos2(cursor, rect.center().y - galley.size().y / 2.0), galley.clone(), theme::FAINT);
    }

    // `.toolbar-actions`: rename the selection, or everything in the folder.
    let actions = Rect::from_min_max(pos2(rect.right() - 430.0, rect.top()), rect.max);
    ui.scope_builder(egui::UiBuilder::new().max_rect(actions), |ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let ready = !library.scanning && !library.busy();
            if theme::button(ui, "Rename all", theme::Kind::Primary, false, ready && total > 0) {
                library.open_rename(RenameScope::All);
            }
            ui.add_space(8.0);
            if theme::button(ui, "Rename selected", theme::Kind::Ghost, false, ready && chosen > 0 && library.plan.is_some()) {
                library.open_rename(RenameScope::Selected);
            }
            ui.add_space(8.0);
            // The library as CSV, for a spreadsheet or an editor's notes. Nothing
            // is written to disk: the text goes to the clipboard.
            if theme::button(ui, "Copy list", theme::Kind::Ghost, false, total > 0) {
                ui.ctx().copy_text(takeflow_core::library_csv(&library.recordings));
                library.notice("Library copied as CSV.", false);
            }
        });
    });
}

fn list_body(ui: &mut Ui, library: &mut Library, motion: &mut Motion) {
    if library.scanning && library.recordings.is_empty() {
        empty(ui, "Reading your folder…", "Scanning video files and reading metadata with ffprobe.", None, library, motion);
        return;
    }

    if library.recordings.is_empty() {
        let has_folder = library.folder.is_some();
        let (title, body) = if has_folder {
            (
                "No recordings here yet".to_string(),
                format!(
                    "Takeflow looks for {} files in this folder. Record a take, hit Rescan, and it will appear here grouped by session.",
                    takeflow_core::video_extensions_phrase()
                ),
            )
        } else {
            (
                "Start with a recording folder".to_string(),
                format!(
                    "Takeflow scans video files, reads their metadata with ffprobe and groups takes into {}. Your files stay exactly as they are.",
                    takeflow_core::SESSION_GROUPING
                ),
            )
        };
        let label = if has_folder { "Choose a different folder" } else { "Choose recording folder" };
        empty(ui, &title, &body, Some((label, EmptyAction::PickFolder)), library, motion);
        return;
    }

    let plan: HashMap<&str, &PlanEntry> = library.plan.as_ref().map(entries_by_path).unwrap_or_default();
    let mut actions: Vec<RowAction> = Vec::new();
    let query = Query::new(&library.search);

    // A query that leaves nothing says so, and offers the way back, rather than
    // showing an empty column under a field the user may have forgotten.
    let kept = kept_takes(library, &query);
    if !query.is_empty() && kept == 0 {
        let title = format!("No takes match “{}”", library.search.trim());
        let body = "Search looks at file names, the titles takes were given, the game or app a take came from, and session names.";
        empty(ui, &title, body, Some(("Clear search", EmptyAction::ClearSearch)), library, motion);
        return;
    }

    // A card that answered on its own name keeps every take; a card that answered
    // on a take shows only the takes that matched.
    match library.view {
        LibraryView::Sessions => {
            for session in &library.sessions {
                let shown = query.shown_in_session(session);
                if shown.is_empty() {
                    continue;
                }
                let all_selected = !shown.is_empty() && shown.iter().all(|recording| library.selected.contains(&recording.path));
                // A title one of the takes carried names the session; the number
                // stays in front of it so the card still says which session it is.
                let title = match &session.title {
                    Some(title) => format!("Session {} · {title}", session.index + 1),
                    None => format!("Session {}", session.index + 1),
                };
                let card = Card {
                    title,
                    range: Some(format::format_session_range(session.start_ms, session.end_ms)),
                    meta: take_summary(&shown),
                    recordings: &shown,
                    key: format!("session-{}", session.index),
                    all_selected,
                };
                group_card(ui, &card, library, &plan, &mut actions, motion);
            }
        }
        LibraryView::Apps => {
            for group in &library.apps {
                let shown = query.shown_in_group(group);
                if shown.is_empty() {
                    continue;
                }
                let all_selected = !shown.is_empty() && shown.iter().all(|recording| library.selected.contains(&recording.path));
                let card = Card {
                    title: group.name.clone(),
                    range: None,
                    meta: take_summary(&shown),
                    recordings: &shown,
                    key: format!("app-{}", group.key),
                    all_selected,
                };
                group_card(ui, &card, library, &plan, &mut actions, motion);
            }
        }
        // Nothing is grouped: one card holds every take the search kept, in the
        // order it was captured.
        LibraryView::None => {
            let mut shown: Vec<&Recording> = library.recordings.iter().filter(|recording| query.matches_recording(recording)).collect();
            shown.sort_by(|a, b| a.created_at_ms.cmp(&b.created_at_ms).then_with(|| a.path.cmp(&b.path)));
            if !shown.is_empty() {
                let all_selected = shown.iter().all(|recording| library.selected.contains(&recording.path));
                let card = Card {
                    title: "All takes".to_string(),
                    range: None,
                    meta: take_summary(&shown),
                    recordings: &shown,
                    key: "all-takes".to_string(),
                    all_selected,
                };
                group_card(ui, &card, library, &plan, &mut actions, motion);
            }
        }
    }

    for action in actions {
        match action {
            RowAction::Toggle(path, selected) => {
                if selected {
                    library.selected.insert(path);
                } else {
                    library.selected.remove(&path);
                }
            }
            RowAction::CopyPath(path) => {
                ui.ctx().copy_text(path);
                library.notice("Path copied to the clipboard.", false);
            }
            RowAction::Reveal(path) => {
                if let Err(error) = crate::state::reveal_in_explorer(&path) {
                    library.notice(format!("Could not open Explorer: {error}"), true);
                }
            }
        }
    }
}

fn entries_by_path(plan: &RenamePlan) -> HashMap<&str, &PlanEntry> {
    plan.entries.iter().map(|entry| (entry.path.as_str(), entry)).collect()
}

fn take_summary(recordings: &[&Recording]) -> String {
    let duration: f64 = recordings.iter().filter_map(|recording| recording.media.as_ref().and_then(|media| media.duration_sec)).sum();
    format!(
        "{} take{}{}",
        recordings.len(),
        if recordings.len() == 1 { "" } else { "s" },
        if duration > 0.0 { format!(" · {}", format::format_clock(Some(duration))) } else { String::new() }
    )
}

/// What a row asked for, applied after every card has been drawn so the list can
/// borrow `library` immutably while it draws and still act on a click.
enum RowAction {
    /// Toggle the take's checkbox to the given state.
    Toggle(String, bool),
    /// Put the take's full path on the clipboard.
    CopyPath(String),
    /// Open the take's folder with the file selected.
    Reveal(String),
}

/// One card for a group of takes: a recording session, or every take from one
/// game or app.
struct Card<'a> {
    title: String,
    /// The session's time range; app groups have none.
    range: Option<String>,
    meta: String,
    /// The takes this card draws: all of them, or the ones the search kept.
    recordings: &'a [&'a Recording],
    /// Makes the card's checkbox id unique without relying on list position.
    key: String,
    all_selected: bool,
}

fn group_card(ui: &mut Ui, card: &Card<'_>, library: &Library, plan: &HashMap<&str, &PlanEntry>, actions: &mut Vec<RowAction>, motion: &mut Motion) {
    let (title, range, meta, recordings, key, all_selected) = (&card.title, card.range.clone(), &card.meta, card.recordings, &card.key, card.all_selected);
    let outer = theme::glass(18, egui::Margin { left: 0, right: 0, top: 10, bottom: 12 }).show(ui, |ui| {
        let width = ui.available_width();
        ui.set_width(width);
        // Rows and header place themselves; no gaps between allocations.
        ui.spacing_mut().item_spacing.y = 0.0;
        let columns = Columns::new(width);

        // Session head: checkbox, title, range, take count.
        let (header, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
        let box_rect = Rect::from_min_size(pos2(header.left() + 12.0, header.center().y - 7.5), vec2(15.0, 15.0));
        if theme::checkbox_at(ui, box_rect, all_selected, false, key.clone()) {
            for recording in recordings {
                actions.push(RowAction::Toggle(recording.path.clone(), !all_selected));
            }
        }

        let painter = ui.painter();
        let title_x = box_rect.right() + 10.0;
        let meta_galley = painter.layout_no_wrap(meta.clone(), FontId::proportional(10.5), theme::FAINT);
        let meta_x = header.right() - 12.0 - meta_galley.size().x;

        let title_width = if range.is_some() { ((meta_x - 20.0 - title_x) * 0.65).max(60.0) } else { (meta_x - 10.0 - title_x).max(60.0) };
        let title_galley = theme::single_line(painter, title, FontId::proportional(12.5), theme::INK, title_width);
        painter.galley(pos2(title_x, header.center().y - title_galley.size().y / 2.0), title_galley.clone(), theme::INK);

        painter.galley(pos2(meta_x, header.center().y - meta_galley.size().y / 2.0), meta_galley.clone(), theme::FAINT);

        if let Some(range) = range {
            let range_x = title_x + title_galley.size().x + 10.0;
            let range_width = (meta_x - 10.0 - range_x).max(10.0);
            let range = theme::single_line(painter, &range, FontId::proportional(11.0), theme::MUTED, range_width);
            painter.galley(pos2(range_x, header.center().y - range.size().y / 2.0), range, theme::MUTED);
        }

        // Column head.
        let (head, _) = ui.allocate_exact_size(vec2(width, 16.0), Sense::hover());
        let painter = ui.painter();
        for (index, label) in ["", "ORIGINAL FILE", "CAPTURED", "VIDEO", "LENGTH", "NEW NAME"].iter().enumerate() {
            theme::tracked(painter, pos2(head.left() + columns.x[index], head.top() + 2.0), label, FontId::proportional(9.0), theme::FAINT, 0.55);
        }

        for (index, recording) in recordings.iter().enumerate() {
            let is_selected = library.selected.contains(&recording.path);
            let (row, response) = ui.allocate_exact_size(vec2(width, 42.0), Sense::click());
            if response.clicked() {
                actions.push(RowAction::Toggle(recording.path.clone(), !is_selected));
            }
            // Right-click a take for the two things you usually want from the
            // list: its full path, or the file opened in its folder. Both are
            // shell hand-offs; nothing about the take changes.
            response.context_menu(|ui| {
                if ui.button("Copy path").clicked() {
                    actions.push(RowAction::CopyPath(recording.path.clone()));
                    ui.close();
                }
                if ui.button("Reveal in Explorer").clicked() {
                    actions.push(RowAction::Reveal(recording.path.clone()));
                    ui.close();
                }
            });

            // A take arrives with a short ripple: every row starts its clock on
            // the same frame and leans in a few milliseconds after the one above
            // it, so a card fades in top-to-bottom instead of blinking into
            // place. Keyed by path, so rescanning the same folder does not replay
            // it, and `STAGGER` caps the whole ripple near a fifth of a second.
            let appear =
                motion.enter_after(ui.ctx(), ui.scope_id().with(("row", recording.path.as_str())), true, motion::STANDARD, index as f32 * motion::STAGGER);

            // Both states ease: the row's own hover, and the selection behind
            // it. Neither is drawn at all at zero, so a resting list paints the
            // same pixels it always did.
            let hover = motion::on(ui, response.id, response.hovered() && !is_selected, motion::MICRO);
            let chosen = motion::on(ui, response.id.with("selected"), is_selected, motion::MICRO);

            // The frame is asked for here, once per take per frame: core answers
            // from its cache, and the first time it starts a background pull
            // instead of making this frame wait for ffmpeg.
            let texture = library.thumbnail(ui.ctx(), recording);
            let duplicate = library.duplicates.contains(&recording.path);

            let painter = ui.painter();
            if hover > 0.01 {
                // The hover wash grows with the pointer; the selection behind it
                // stays put, so a chosen row does not breathe.
                painter.rect_filled(motion::pop(row, hover * 0.5), CornerRadius::same(8), Color32::from_white_alpha((12.0 * hover * appear) as u8));
            }
            if chosen > 0.01 {
                painter.rect_filled(row, CornerRadius::same(8), Color32::from_rgba_unmultiplied(143, 225, 255, (26.0 * chosen * appear) as u8));
            }

            let box_rect = Rect::from_center_size(pos2(row.left() + columns.x[0] + columns.w[0] / 2.0, row.center().y), vec2(15.0, 15.0));
            theme::paint_checkbox(painter, box_rect, is_selected, false, chosen * appear);

            let look =
                RowLook { entry: plan.get(recording.path.as_str()).copied(), folder: library.folder.as_deref(), appear, texture: texture.as_ref(), duplicate };
            row_cells(painter, &columns, row, recording, &look);
        }
    });

    theme::inset_highlight(ui.painter(), outer.response.rect);
}

/// What a row knows besides the take itself: the plan's answer, how far its
/// entrance has come, and the frame and duplicate mark it was given.
#[derive(Clone, Copy)]
struct RowLook<'a> {
    entry: Option<&'a PlanEntry>,
    folder: Option<&'a str>,
    appear: f32,
    texture: Option<&'a egui::TextureHandle>,
    duplicate: bool,
}

fn row_cells(painter: &egui::Painter, columns: &Columns, row: Rect, recording: &Recording, look: &RowLook<'_>) {
    let RowLook { entry, folder, appear, texture, duplicate } = *look;
    let stack_top = row.center().y - 11.0;
    // `columns.x` is relative to the card; the card starts where the row starts.
    let left = row.left();

    // A row fading in has to be laid out in the faded colour: a galley carries
    // its own colour, so passing one to `painter.galley` would be ignored.
    let ink = theme::INK.gamma_multiply(appear);
    let muted = theme::MUTED.gamma_multiply(appear);
    let faint = theme::FAINT.gamma_multiply(appear);
    let warn = theme::WARN.gamma_multiply(appear);

    // The frame heads the name column. Its space is reserved whether or not the
    // picture has arrived, so a row does not jump sideways when it does — and a
    // window with no ffmpeg keeps the same layout and simply draws the well.
    let thumb = Rect::from_center_size(pos2(left + columns.x[1] + 30.0, row.center().y), vec2(52.0, 30.0));
    painter.rect_filled(thumb, CornerRadius::same(5), Color32::from_black_alpha((60.0 * appear) as u8));
    if let Some(texture) = texture {
        let size = texture.size_vec2();
        let scale = (thumb.width() / size.x).min(thumb.height() / size.y);
        let drawn = Rect::from_center_size(thumb.center(), size * scale);
        painter.image(texture.id(), drawn, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE.gamma_multiply(appear));
    }

    let name_x = left + columns.x[1] + 60.0;
    let name_width = (columns.w[1] - 60.0).max(40.0);
    let name = theme::middle_line(painter, &recording.file_name, FontId::proportional(12.5), ink, name_width);
    painter.galley(pos2(name_x, stack_top - 2.0), name.clone(), ink);

    let mut note = format::row_note(recording, folder);
    if duplicate {
        note.push_str(" · looks like a copy");
    }
    let sub = theme::single_line(painter, &note, FontId::proportional(10.0), faint, name_width);
    painter.galley(pos2(name_x, stack_top + name.size().y + 1.0), sub, faint);

    let captured = theme::single_line(painter, &format::format_captured(recording.created_at_ms), FontId::proportional(11.0), muted, columns.w[2]);
    painter.galley(pos2(left + columns.x[2], row.center().y - captured.size().y / 2.0), captured, muted);

    let video = theme::single_line(painter, &format::media_summary(recording), FontId::proportional(11.0), muted, columns.w[3]);
    painter.galley(pos2(left + columns.x[3], stack_top - 2.0), video.clone(), muted);
    let fps = theme::single_line(painter, &format::fps_label(recording), FontId::proportional(10.0), faint, columns.w[3]);
    painter.galley(pos2(left + columns.x[3], stack_top + video.size().y + 1.0), fps, faint);

    let length = theme::single_line(
        painter,
        &format::format_clock(recording.media.as_ref().and_then(|media| media.duration_sec)),
        FontId::proportional(11.0),
        muted,
        columns.w[4],
    );
    painter.galley(pos2(left + columns.x[4], row.center().y - length.size().y / 2.0), length, muted);

    let (new_name, color, detail) = match entry {
        Some(entry) => {
            let conflict = matches!(entry.conflict, PlanConflict::Exists | PlanConflict::Duplicate | PlanConflict::Invalid);
            (entry.to.clone(), if conflict { warn } else { ink }, if conflict { entry.detail.clone() } else { None })
        }
        None => ("—".to_string(), muted, None),
    };

    let target = theme::single_line(painter, &new_name, FontId::proportional(11.5), color, columns.w[5]);
    painter.galley(pos2(left + columns.x[5], stack_top - 2.0), target.clone(), color);

    if let Some(detail) = detail {
        let note = theme::single_line(painter, &detail, FontId::proportional(9.5), warn, columns.w[5]);
        painter.galley(pos2(left + columns.x[5], stack_top + target.size().y + 1.0), note, warn);
    }
}

/// `.row-head, .row { grid-template-columns: 18px minmax(0,1fr) 162px 156px 64px minmax(0,1.15fr) }`.
struct Columns {
    x: [f32; 6],
    w: [f32; 6],
}

impl Columns {
    fn new(width: f32) -> Self {
        let pad = 12.0;
        let gap = 12.0;
        let fixed = pad * 2.0 + 18.0 + 162.0 + 156.0 + 64.0 + gap * 5.0;
        let flexible = (width - fixed).max(140.0);
        let name = flexible * (1.0 / 2.15);
        let widths = [18.0, name, 162.0, 156.0, 64.0, flexible - name];

        let mut x = [0.0; 6];
        let mut cursor = pad;
        for (index, size) in widths.iter().enumerate() {
            x[index] = cursor;
            cursor += size + gap;
        }
        Self { x, w: widths }
    }
}

/// What the empty state's one button does. The search view is empty because of
/// the field, not because of the folder, so its button is not the folder picker.
enum EmptyAction {
    PickFolder,
    ClearSearch,
}

fn empty(ui: &mut Ui, title: &str, body: &str, action: Option<(&str, EmptyAction)>, library: &mut Library, motion: &mut Motion) {
    let width = ui.available_width();
    let height = ui.available_height().max(360.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let center_x = rect.center().x;

    // One entrance, badge first: an empty folder fades up instead of replacing
    // the last screen between two frames.
    let enter = motion.enter(ui.ctx(), ui.scope_id().with(("empty", title)), true, motion::ENTER);
    let rise = (1.0 - enter) * motion::RISE;

    let (body_height, title_height) = {
        let painter = ui.painter();

        let badge_center = pos2(center_x, rect.top() + 74.0 + rise);
        painter.circle_filled(badge_center, 26.0, Color32::from_rgba_unmultiplied(143, 225, 255, (41.0 * enter) as u8));
        painter.circle_stroke(badge_center, 26.0, egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(143, 225, 255, (56.0 * enter) as u8)));
        painter.add(egui::Shape::convex_polygon(
            vec![
                pos2(badge_center.x - 3.5, badge_center.y - 7.0),
                pos2(badge_center.x + 7.0, badge_center.y),
                pos2(badge_center.x - 3.5, badge_center.y + 7.0),
            ],
            theme::ACCENT.gamma_multiply(enter),
            egui::Stroke::NONE,
        ));

        // The fade goes into the layout, not into the paint call: a galley keeps
        // the colour it was laid out with.
        let ink = theme::INK.gamma_multiply(enter);
        let muted = theme::MUTED.gamma_multiply(enter);

        let title_galley = painter.layout_no_wrap(title.to_owned(), FontId::proportional(19.0), ink);
        painter.galley(pos2(center_x - title_galley.size().x / 2.0, rect.top() + 118.0 + rise), title_galley.clone(), ink);

        let body_width = width.min(520.0);
        let mut job = egui::text::LayoutJob::default();
        job.append(body, 0.0, egui::TextFormat { font_id: FontId::proportional(12.0), color: muted, line_height: Some(19.0), ..Default::default() });
        job.wrap = egui::text::TextWrapping { max_width: body_width, max_rows: usize::MAX, break_anywhere: false, overflow_character: None };
        let body_galley = painter.layout_job(job);
        let body_top = rect.top() + 118.0 + rise + title_galley.size().y + 12.0;
        painter.galley(pos2(center_x - body_galley.size().x / 2.0, body_top), body_galley.clone(), muted);

        (body_galley.size().y, title_galley.size().y)
    };

    let action_top = rect.top() + 118.0 + rise + title_height + 12.0 + body_height + 22.0;
    if let Some((label, kind)) = action {
        if theme::button_at(ui, pos2(center_x, action_top + 15.0), label, theme::Kind::Primary, false) {
            match kind {
                EmptyAction::PickFolder => {
                    if let Some(picked) = rfd::FileDialog::new().set_title("Choose your recording folder").pick_folder() {
                        library.set_folder(picked.to_string_lossy().to_string());
                    }
                }
                EmptyAction::ClearSearch => library.search.clear(),
            }
        }
    }

    let foot = "Read-only scan · Session grouping · Safe two-step rename · MCP automation";
    let painter = ui.painter();
    let foot_color = theme::FAINT.gamma_multiply(enter);
    let foot_galley = painter.layout_no_wrap(foot.to_owned(), FontId::proportional(10.5), foot_color);
    painter.galley(pos2(center_x - foot_galley.size().x / 2.0, action_top + 52.0), foot_galley, foot_color);
}

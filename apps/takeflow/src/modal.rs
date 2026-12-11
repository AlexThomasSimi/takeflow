//! The rename dialog: confirm what the plan will do, then report what happened.
//!
//! Copy and states are ported from `apps/takeflow/ui/app.js` (`openConfirm`,
//! `performRename` and the modal renderer) so both windows say the same things.
//! The dialog never decides anything itself: the plan comes from
//! `takeflow-core::preview_plan`, the rename from `takeflow-core::rename_with_plan`,
//! and the conflict rules stay where their tests are — including whether a take
//! the template blocked can take a name the user types for it.

use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Id, Layout, Rect, RichText, Sense, Shadow, Stroke, StrokeKind, Ui};
use takeflow_core::{preview_recovery, PlanConflict, PlanEntry, RenameReport};

use crate::motion::{self, Motion};
use crate::state::{Library, RenameScope, RetargetDraft};
use crate::theme;

const WIDTH: f32 = 540.0;

enum Action {
    None,
    Confirm,
    Dismiss,
    /// Start naming one blocked take, by its path.
    Retarget(String),
    ApplyRetarget,
    CancelRetarget,
    /// Give every blocked take the first free name core suggests.
    FixAll,
}

struct Row {
    from: String,
    to: String,
    conflict: bool,
    /// Why this take cannot move, shown under the names in the conflict review.
    reason: Option<String>,
    /// The take behind this row, when it can be given a name of its own.
    path: Option<String>,
    /// The row whose new name is being typed.
    editing: bool,
}

struct View {
    title: String,
    sub: String,
    banner: Option<(String, String, Color32)>,
    rows: Vec<Row>,
    more: Option<String>,
    confirm: (String, bool),
    cancel: Option<(String, bool)>,
    note: String,
    /// Result and error views only have a "Done"/"Close" button, which dismisses.
    finished: bool,
    /// Which nameable row the keyboard is on, as an ordinal among those rows.
    /// Filled in by `show`, because the arrow keys are read before the card draws.
    focus: Option<usize>,
    /// Whether the review has blocked takes a bulk fix could name.
    fixable: bool,
}

pub fn show(ctx: &egui::Context, library: &mut Library, screen: Rect, motion: &mut Motion) {
    if library.rename.is_none() {
        // Forgotten while closed, so the card fades in again the next time it is
        // opened rather than starting at full strength for the rest of the session.
        motion.enter(ctx, Id::unique("rename-card"), false, motion::ENTER);
        return;
    }

    let enter = motion.enter(ctx, Id::unique("rename-card"), true, motion::ENTER);

    // Dim everything and swallow clicks so the window underneath is inert.
    egui::Area::new(Id::unique("rename-dim")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
        ui.painter().rect_filled(Rect::from_min_size(screen.min, screen.size()), 0.0, Color32::from_black_alpha((150.0 * enter) as u8));
    });

    // Built before the card so the arrow keys can move the cursor on the same
    // frame the ring appears: the rows the keys reach are the takes that can
    // still be given a name of their own.
    let mut view = view(library);
    let naming = library.rename.as_ref().is_some_and(|flow| flow.retarget.is_some());
    let nameable: Vec<usize> = view.rows.iter().enumerate().filter(|(_, row)| row.path.is_some()).map(|(index, _)| index).collect();

    let (up, down, confirm_key, escape) = ctx.input(|input| {
        (
            input.key_pressed(egui::Key::ArrowUp),
            input.key_pressed(egui::Key::ArrowDown),
            input.key_pressed(egui::Key::Enter),
            input.key_pressed(egui::Key::Escape),
        )
    });

    // While a name is being typed the arrow keys belong to that field's caret.
    if !naming && !nameable.is_empty() && (up || down) {
        library.step_rename_focus(nameable.len(), if down { 1 } else { -1 });
    }
    view.focus = library.rename_focus(nameable.len());

    let mut action = egui::Area::new(Id::unique("rename-card"))
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, (1.0 - enter) * motion::LIFT))
        .show(ctx, |ui| render(ui, &view, library.rename_draft(), motion))
        .inner;

    if matches!(action, Action::None) {
        // While a name is being typed, the keys belong to that field: Enter uses
        // the name and Escape stops naming, instead of renaming or closing.
        if escape {
            action = if naming { Action::CancelRetarget } else { Action::Dismiss };
        } else if confirm_key && !naming {
            // A focused row is what Enter acts on, so a blocked take can be named
            // without the pointer. With nothing focused, Enter is still the
            // dialog's own confirm, exactly as before.
            match view.focus.and_then(|ordinal| nameable.get(ordinal)).and_then(|index| view.rows[*index].path.clone()) {
                Some(path) => action = Action::Retarget(path),
                None => {
                    let finished = library.rename.as_ref().is_some_and(|flow| flow.report.is_some() || flow.error.is_some());
                    action = if finished { Action::Dismiss } else { Action::Confirm };
                }
            }
        }
    }

    match action {
        Action::Confirm => library.confirm_rename(),
        Action::Dismiss => library.dismiss_rename(),
        Action::Retarget(path) => library.begin_retarget(&path),
        Action::ApplyRetarget => library.apply_retarget(),
        Action::CancelRetarget => library.cancel_retarget(),
        Action::FixAll => library.fix_all_conflicts(),
        Action::None => {}
    }
}

/// The undo card: same frame and rows as the rename dialog, over the pairs the
/// last rename recorded rather than a fresh plan.
pub fn show_undo(ctx: &egui::Context, library: &mut Library, screen: Rect, motion: &mut Motion) {
    if !library.undo_confirm {
        motion.enter(ctx, Id::unique("undo-card"), false, motion::ENTER);
        return;
    }

    let enter = motion.enter(ctx, Id::unique("undo-card"), true, motion::ENTER);

    egui::Area::new(Id::unique("undo-dim")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
        ui.painter().rect_filled(Rect::from_min_size(screen.min, screen.size()), 0.0, Color32::from_black_alpha((150.0 * enter) as u8));
    });

    let mut action = egui::Area::new(Id::unique("undo-card"))
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, (1.0 - enter) * motion::LIFT))
        .show(ctx, |ui| render(ui, &undo_view(library), None, motion))
        .inner;

    if matches!(action, Action::None) {
        let (enter, escape) = ctx.input(|input| (input.key_pressed(egui::Key::Enter), input.key_pressed(egui::Key::Escape)));
        if escape {
            action = Action::Dismiss;
        } else if enter {
            action = Action::Confirm;
        }
    }

    match action {
        Action::Confirm => library.confirm_undo(),
        Action::Dismiss => library.dismiss_undo(),
        _ => {}
    }
}

/// The restore card: what an interrupted rename would put back, from the journal
/// it left on disk.
pub fn show_recover(ctx: &egui::Context, library: &mut Library, screen: Rect, motion: &mut Motion) {
    if !library.recover_confirm {
        motion.enter(ctx, Id::unique("recover-card"), false, motion::ENTER);
        return;
    }

    let enter = motion.enter(ctx, Id::unique("recover-card"), true, motion::ENTER);

    egui::Area::new(Id::unique("recover-dim")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
        ui.painter().rect_filled(Rect::from_min_size(screen.min, screen.size()), 0.0, Color32::from_black_alpha((150.0 * enter) as u8));
    });

    let mut action = egui::Area::new(Id::unique("recover-card"))
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, (1.0 - enter) * motion::LIFT))
        .show(ctx, |ui| render(ui, &recovery_view(library), None, motion))
        .inner;

    if matches!(action, Action::None) {
        let (enter, escape) = ctx.input(|input| (input.key_pressed(egui::Key::Enter), input.key_pressed(egui::Key::Escape)));
        if escape {
            action = Action::Dismiss;
        } else if enter {
            action = Action::Confirm;
        }
    }

    match action {
        Action::Confirm => library.confirm_recover(),
        Action::Dismiss => library.dismiss_recover(),
        _ => {}
    }
}

fn recovery_view(library: &Library) -> View {
    let journal = library.recovery.as_ref().expect("checked by show_recover");
    let total = journal.entries.len();
    let folder = std::path::Path::new(&journal.folder).file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_else(|| journal.folder.clone());

    let preview = preview_recovery(journal);
    let (rows, more, banner, confirm, note) = match &preview {
        Ok(pairs) => {
            let rows: Vec<Row> = pairs
                .iter()
                .take(5)
                .map(|pair| Row { from: pair.from.clone(), to: pair.to.clone(), conflict: false, reason: None, path: None, editing: false })
                .collect();
            let more = if pairs.len() > 5 { Some(format!("and {} more…", pairs.len() - 5)) } else { None };
            (
                rows,
                more,
                None,
                (format!("Restore {} file{}", pairs.len(), if pairs.len() == 1 { "" } else { "s" }), !pairs.is_empty()),
                "Only names change. Every file is found before the first one moves; if one is missing or an original name has been taken again, nothing is restored."
                    .to_string(),
            )
        }
        Err(error) => (
            Vec::new(),
            None,
            Some(("The names cannot be restored yet".to_string(), error.clone(), theme::BAD)),
            ("Nothing to restore".to_string(), false),
            "Takeflow leaves the folder exactly as it is when a file it needs is gone or a name is taken.".to_string(),
        ),
    };

    View {
        title: format!("Restore {total} name{}?", if total == 1 { "" } else { "s" }),
        sub: format!("{folder} · the rename this journal describes never finished"),
        banner,
        rows,
        more,
        confirm,
        cancel: Some(("Leave them".to_string(), true)),
        note,
        finished: false,
        focus: None,
        fixable: false,
    }
}

fn undo_view(library: &Library) -> View {
    let record = library.undo.as_ref().expect("checked by show_undo");
    let count = record.pairs.len();
    let folder = std::path::Path::new(&record.folder).file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();

    let rows = record
        .pairs
        .iter()
        .take(5)
        .map(|pair| Row { from: pair.to.clone(), to: pair.from.clone(), conflict: false, reason: None, path: None, editing: false })
        .collect();
    let more = if count > 5 { Some(format!("and {} more…", count - 5)) } else { None };
    let older = library.undo_runs.saturating_sub(1);

    View {
        title: format!("Undo {count} rename{}?", if count == 1 { "" } else { "s" }),
        sub: if older > 0 {
            format!("{folder} · {older} earlier rename{} can be undone after this one", if older == 1 { "" } else { "s" })
        } else {
            format!("{folder} · the names these files had before the last rename")
        },
        banner: None,
        rows,
        more,
        confirm: (format!("Undo {count} file{}", if count == 1 { "" } else { "s" }), true),
        cancel: Some(("Keep names".to_string(), true)),
        note: "Only names change. If one of the original names has been taken again, or a renamed file is gone, the undo stops before the first file moves."
            .to_string(),
        finished: false,
        focus: None,
        fixable: false,
    }
}

fn render(ui: &mut Ui, view: &View, draft: Option<&mut RetargetDraft>, motion: &mut Motion) -> Action {
    let mut action = Action::None;

    ui.set_width(WIDTH);
    egui::Frame::NONE
        .fill(Color32::from_rgba_unmultiplied(10, 18, 28, 238))
        .stroke(Stroke::new(1.0, Color32::from_white_alpha(48)))
        .corner_radius(CornerRadius::same(20))
        .shadow(Shadow { offset: [0, 20], blur: 60, spread: 0, color: Color32::from_black_alpha(160) })
        .inner_margin(egui::Margin::same(22))
        .show(ui, |ui| {
            let inner = WIDTH - 44.0;
            ui.set_width(inner);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

            ui.label(RichText::new(&view.title).size(18.0).color(theme::INK).strong());
            ui.add_space(4.0);
            theme::paragraph(ui, &view.sub, FontId::proportional(11.5), theme::MUTED, 16.0);

            if let Some((title, detail, tone)) = view.banner.as_ref() {
                ui.add_space(12.0);
                theme::banner(ui, motion, title, detail, *tone);
            }

            if !view.rows.is_empty() {
                ui.add_space(12.0);
                // Every blocked take is listed, so a long review scrolls rather
                // than hiding takes that could be named.
                let picked = if view.rows.len() > 7 {
                    // Seven rows exactly, so a list that is not scrolled yet ends on
                    // a whole row instead of a half-drawn one, and the bar that says
                    // there is more stays visible without hovering it first.
                    egui::ScrollArea::vertical()
                        .id_salt("review-rows")
                        .max_height(7.0 * 34.0)
                        .scroll_bar_visibility(egui::containers::scroll_area::ScrollBarVisibility::AlwaysVisible)
                        .auto_shrink([false, true])
                        .show(ui, |ui| rows(ui, &view.rows, view.focus))
                        .inner
                } else {
                    rows(ui, &view.rows, view.focus)
                };
                if let Some(next) = picked {
                    action = next;
                }
                if view.fixable {
                    // One click for the usual first-rename case: a folder where
                    // several takes want the same name.
                    ui.add_space(8.0);
                    if theme::button(ui, "Give every blocked take a free name", theme::Kind::Ghost, true, true) {
                        action = Action::FixAll;
                    }
                }
                if let Some(more) = view.more.as_ref() {
                    let (rect, _) = ui.allocate_exact_size(vec2(inner, 20.0), Sense::hover());
                    let galley = theme::single_line(ui.painter(), more, FontId::monospace(10.5), theme::FAINT, inner);
                    ui.painter().galley(pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, theme::FAINT);
                }
            }

            if let Some(draft) = draft {
                ui.add_space(10.0);
                theme::paragraph(ui, &format!("New name for {}", draft.from), FontId::proportional(10.5), theme::MUTED, 15.0);
                ui.add_space(6.0);
                let response = theme::input(ui, &mut draft.base);
                if draft.focus {
                    response.request_focus();
                    draft.focus = false;
                }
                if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    action = Action::ApplyRetarget;
                }
                if let Some(error) = draft.error.as_ref() {
                    ui.add_space(6.0);
                    theme::paragraph(ui, error, FontId::proportional(10.5), theme::BAD, 15.0);
                }
                ui.add_space(8.0);
                ui.allocate_ui_with_layout(vec2(inner, 26.0), Layout::left_to_right(Align::Center), |ui| {
                    if theme::button(ui, "Use this name", theme::Kind::Primary, true, true) {
                        action = Action::ApplyRetarget;
                    }
                    if theme::button(ui, "Leave it", theme::Kind::Ghost, true, true) {
                        action = Action::CancelRetarget;
                    }
                });
            }

            ui.add_space(12.0);
            theme::paragraph(ui, &view.note, FontId::proportional(10.5), theme::FAINT, 15.0);

            ui.add_space(16.0);
            // A fixed height keeps the row from stretching to the Area's cached size.
            ui.allocate_ui_with_layout(vec2(inner, 30.0), Layout::right_to_left(Align::Center), |ui| {
                let (label, enabled) = &view.confirm;
                if theme::button(ui, label, theme::Kind::Primary, false, *enabled) {
                    action = if view.finished { Action::Dismiss } else { Action::Confirm };
                }
                if let Some((label, enabled)) = view.cancel.as_ref() {
                    ui.add_space(8.0);
                    if theme::button(ui, label, theme::Kind::Ghost, false, *enabled) {
                        action = Action::Dismiss;
                    }
                }
            });
        });

    action
}

/// Draws the review rows, returning the take the user clicked to name. `focus`
/// counts nameable rows only, so the arrow keys skip the ones that are not
/// controls.
fn rows(ui: &mut Ui, rows: &[Row], focus: Option<usize>) -> Option<Action> {
    let width = ui.available_width();
    let mut picked = None;
    let mut ordinal = 0;
    for row in rows {
        let nameable = row.path.is_some();
        let focused = nameable && Some(ordinal) == focus;
        if nameable {
            ordinal += 1;
        }
        if entry_row(ui, width, row, focused) {
            picked = row.path.clone().map(Action::Retarget);
        }
    }
    picked
}

fn entry_row(ui: &mut Ui, width: f32, row: &Row, focused: bool) -> bool {
    // A reviewed conflict carries its reason on a second line, which is what the
    // dialog was missing when it only said "blocked".
    let (rect, response) =
        ui.allocate_exact_size(vec2(width, if row.reason.is_some() { 34.0 } else { 20.0 }), if row.path.is_some() { Sense::click() } else { Sense::hover() });

    // A blocked row is a control: hovering and the one being typed say so.
    if row.path.is_some() {
        let hover = motion::on(ui, response.id, response.hovered() || row.editing || focused, motion::MICRO);
        if hover > 0.01 {
            let alpha = (12.0 + 14.0 * if row.editing { 1.0 } else { 0.0 }) * hover;
            let surface = motion::pop(rect.expand2(vec2(5.0, 2.0)), hover);
            ui.painter().rect_filled(surface, CornerRadius::same(6), Color32::from_white_alpha(alpha as u8));
        }
        // The keyboard's cursor is the row the pointer would light up, plus a
        // ring that does not depend on the fill being visible.
        if focused {
            ui.painter().rect_stroke(rect.expand2(vec2(5.0, 2.0)), CornerRadius::same(6), Stroke::new(1.0, theme::ACCENT), StrokeKind::Inside);
            // A cursor moved with the keys is scrolled to, so a long review does
            // not walk it off the bottom of the window. A pointer does its own.
            if ui.input(|input| input.key_pressed(egui::Key::ArrowUp) || input.key_pressed(egui::Key::ArrowDown)) {
                response.scroll_to_me(Some(Align::Center));
            }
        }
    }

    let painter = ui.painter().with_clip_rect(rect);

    let arrow = "→";
    let arrow_width = painter.layout_no_wrap(arrow.to_owned(), FontId::proportional(10.5), theme::FAINT).size().x;
    let half = ((width - 16.0 - arrow_width - 12.0) / 2.0).max(20.0);

    let color = if row.conflict { theme::WARN } else { theme::INK };
    let from = theme::single_line(&painter, &row.from, FontId::monospace(10.5), color, half);
    let to = theme::single_line(&painter, &row.to, FontId::monospace(10.5), color, half);
    let top = if row.reason.is_some() { rect.top() + 3.0 } else { rect.center().y - from.size().y / 2.0 };

    painter.galley(pos2(rect.left(), top), from.clone(), color);
    theme::tracked(&painter, pos2(rect.left() + half + 8.0, top + 2.0), arrow, FontId::proportional(10.5), theme::FAINT, 0.0);
    painter.galley(pos2(rect.left() + half + 8.0 + arrow_width + 12.0, top), to, color);

    if let Some(reason) = row.reason.as_ref() {
        let reason = theme::single_line(&painter, reason, FontId::proportional(10.0), theme::FAINT, width);
        painter.galley(pos2(rect.left(), top + from.size().y + 3.0), reason, theme::FAINT);
    }

    row.path.is_some() && response.clicked()
}

fn view(library: &Library) -> View {
    let flow = library.rename.as_ref().expect("checked by show");
    let scope = match flow.scope {
        RenameScope::Selected => "selected takes",
        RenameScope::All => "all takes",
    };
    let sub = format!("Template {} · {scope}", library.template);
    let safety = "Takeflow only changes file names. Video contents are never edited, encoded, moved or deleted. Renames run through temporary names so nothing is overwritten.";

    if let Some(report) = flow.report.as_ref() {
        return result_view(report);
    }

    if let Some(error) = flow.error.as_ref() {
        return View {
            title: "Rename failed".to_string(),
            sub: "No files were changed.".to_string(),
            banner: Some(("Takeflow stopped before renaming".to_string(), error.clone(), theme::BAD)),
            rows: Vec::new(),
            more: None,
            confirm: ("Close".to_string(), true),
            cancel: None,
            note: safety.to_string(),
            finished: true,
            focus: None,
            fixable: false,
        };
    }

    let conflicts = flow.conflicts();
    let actionable = flow.actionable();
    let entries = flow.plan.as_ref().map(|plan| plan.entries.clone()).unwrap_or_default();
    // The review puts what cannot move first, with the reason, so the blocked
    // takes are named instead of only counted.
    let blocked_entries: Vec<&PlanEntry> =
        entries.iter().filter(|entry| matches!(entry.conflict, PlanConflict::Exists | PlanConflict::Duplicate | PlanConflict::Invalid)).collect();
    // A take that was given a name of its own is no longer a conflict, but it
    // stays in the review: otherwise its new name could only be changed by
    // closing the dialog, which would throw that name away.
    let named_entries: Vec<&PlanEntry> = entries
        .iter()
        .filter(|entry| flow.named.contains(&entry.path) && !matches!(entry.conflict, PlanConflict::Exists | PlanConflict::Duplicate | PlanConflict::Invalid))
        .collect();
    let blocked = !blocked_entries.is_empty();
    let named = !named_entries.is_empty();
    let nothing = !blocked && !named && !entries.is_empty() && actionable == 0;

    // Not every conflict is a name someone else holds: a duplicate or an empty
    // rendered name blocks just as hard, so the title says what actually happens.
    let title = if blocked {
        if conflicts == 1 {
            "1 take cannot take its new name".to_string()
        } else {
            format!("{conflicts} takes cannot take their new names")
        }
    } else if nothing {
        "Nothing to rename".to_string()
    } else {
        format!("Rename {actionable} file{}?", if actionable == 1 { "" } else { "s" })
    };

    let banner = if blocked {
        let headline = if conflicts == 1 { "1 take keeps the name it has".to_string() } else { format!("{conflicts} takes keep the names they have") };
        // Only the blocked takes are listed here; the names of the others are in
        // the library behind the dialog, which is where they are read from.
        let detail = if actionable > 0 {
            format!(
                "Takeflow will not overwrite a file, so the takes below stay put. The other {actionable} still move, to the names in the library's NEW NAME column. Click a blocked take to give it a name of its own."
            )
        } else {
            "Nothing can move with this template yet. Change it, clear what is in the way, or click a take below to give it a name of its own.".to_string()
        };
        Some((headline, detail, theme::WARN))
    } else if nothing {
        Some(("These files already match this template".to_string(), "Change the name template or select different takes.".to_string(), theme::MUTED))
    } else {
        None
    };

    // Naming stays open until the rename starts, so every row that can take a
    // name of its own is a control in both lists.
    let editing = |entry: &PlanEntry| flow.retarget.as_ref().is_some_and(|draft| draft.path == entry.path);
    let (rows, more): (Vec<Row>, Option<String>) = if blocked || named {
        let blocked_rows = blocked_entries.iter().map(|entry| Row {
            from: entry.from.clone(),
            to: entry.to.clone(),
            conflict: true,
            reason: entry.detail.clone(),
            path: (!flow.running).then(|| entry.path.clone()),
            editing: editing(entry),
        });
        // A named take keeps its row, marked as the user's own name, so clicking
        // it again reopens the field on the name it now has.
        let named_rows = named_entries.iter().map(|entry| Row {
            from: entry.from.clone(),
            to: entry.to.clone(),
            conflict: false,
            reason: Some(
                if entry.conflict == PlanConflict::Unchanged {
                    "This is already its name — click to change it"
                } else {
                    "Your name for this take — click to change it"
                }
                .to_string(),
            ),
            path: (!flow.running).then(|| entry.path.clone()),
            editing: editing(entry),
        });
        (blocked_rows.chain(named_rows).collect(), None)
    } else {
        let rows = entries
            .iter()
            .take(5)
            .map(|entry| Row {
                from: entry.from.clone(),
                to: entry.to.clone(),
                conflict: entry.conflict != PlanConflict::None,
                reason: None,
                path: None,
                editing: false,
            })
            .collect();
        let more = (entries.len() > 5).then(|| format!("and {} more…", entries.len() - 5));
        (rows, more)
    };

    let confirm_label = if flow.running {
        "Renaming…".to_string()
    } else if !blocked {
        format!("Rename {actionable} file{}", if actionable == 1 { "" } else { "s" })
    } else if actionable == 0 {
        "Nothing to rename".to_string()
    } else {
        format!("Rename the {actionable} ready")
    };

    let note = if blocked || named {
        format!("Click a take in the list — or walk them with ↑ ↓ and press Enter — to give it a name of its own, or change the one it will get. {safety}")
    } else {
        safety.to_string()
    };

    View {
        title,
        sub,
        banner,
        rows,
        more,
        confirm: (confirm_label, !flow.running && actionable > 0),
        cancel: Some(("Cancel".to_string(), !flow.running)),
        note,
        finished: false,
        focus: None,
        fixable: blocked && !flow.running,
    }
}

fn result_view(report: &RenameReport) -> View {
    let failed = report.failed.len();
    let banner = if failed > 0 {
        let detail = report.failed.first().map(|failure| failure.error.clone()).unwrap_or_default();
        ("Some files kept their original names".to_string(), detail, theme::WARN)
    } else {
        ("Every planned file was renamed".to_string(), "Video contents were never touched.".to_string(), theme::OK)
    };

    View {
        title: format!("{} renamed · {failed} failed", report.renamed.len()),
        sub: format!("Finished in {} ms · original names are preserved for anything that failed.", report.duration_ms),
        banner: Some(banner),
        rows: report
            .failed
            .iter()
            .map(|failure| Row { from: failure.file_name.clone(), to: failure.error.clone(), conflict: true, reason: None, path: None, editing: false })
            .collect(),
        more: None,
        confirm: ("Done".to_string(), true),
        cancel: None,
        note: "Nothing was overwritten and no temporary files were left behind. Rescan to see the folder as it is now.".to_string(),
        finished: true,
        focus: None,
        fixable: false,
    }
}

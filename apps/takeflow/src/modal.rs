//! The rename dialog: confirm what the plan will do, then report what happened.
//!
//! Copy and states are ported from `apps/takeflow/ui/app.js` (`openConfirm`,
//! `performRename` and the modal renderer) so both windows say the same things.
//! The dialog never decides anything itself: the plan comes from
//! `takeflow-core::preview_plan`, the rename from `takeflow-core::rename_with_plan`,
//! and the conflict rules stay where their tests are.

use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Id, Layout, Rect, RichText, Sense, Shadow, Stroke, Ui};
use takeflow_core::{preview_recovery, PlanConflict, PlanEntry, RenameReport};

use crate::state::{Library, RenameScope};
use crate::theme;

const WIDTH: f32 = 540.0;

enum Action {
    None,
    Confirm,
    Dismiss,
}

struct Row {
    from: String,
    to: String,
    conflict: bool,
    /// Why this take cannot move, shown under the names in the conflict review.
    reason: Option<String>,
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
}

pub fn show(ctx: &egui::Context, library: &mut Library, screen: Rect) {
    if library.rename.is_none() {
        return;
    }

    // Dim everything and swallow clicks so the window underneath is inert.
    egui::Area::new(Id::unique("rename-dim")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
        ui.painter().rect_filled(Rect::from_min_size(screen.min, screen.size()), 0.0, Color32::from_black_alpha(150));
    });

    let mut action = egui::Area::new(Id::unique("rename-card"))
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show(ctx, |ui| card(ui, library))
        .inner;

    if matches!(action, Action::None) {
        let (enter, escape) = ctx.input(|input| (input.key_pressed(egui::Key::Enter), input.key_pressed(egui::Key::Escape)));
        if escape {
            action = Action::Dismiss;
        } else if enter {
            let finished = library.rename.as_ref().is_some_and(|flow| flow.report.is_some() || flow.error.is_some());
            action = if finished { Action::Dismiss } else { Action::Confirm };
        }
    }

    match action {
        Action::Confirm => library.confirm_rename(),
        Action::Dismiss => library.dismiss_rename(),
        Action::None => {}
    }
}

fn card(ui: &mut Ui, library: &mut Library) -> Action {
    let view = view(library);
    render(ui, &view)
}

/// The undo card: same frame and rows as the rename dialog, over the pairs the
/// last rename recorded rather than a fresh plan.
pub fn show_undo(ctx: &egui::Context, library: &mut Library, screen: Rect) {
    if !library.undo_confirm {
        return;
    }

    egui::Area::new(Id::unique("undo-dim")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
        ui.painter().rect_filled(Rect::from_min_size(screen.min, screen.size()), 0.0, Color32::from_black_alpha(150));
    });

    let mut action = egui::Area::new(Id::unique("undo-card"))
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show(ctx, |ui| render(ui, &undo_view(library)))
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
        Action::None => {}
    }
}

/// The restore card: what an interrupted rename would put back, from the journal
/// it left on disk.
pub fn show_recover(ctx: &egui::Context, library: &mut Library, screen: Rect) {
    if !library.recover_confirm {
        return;
    }

    egui::Area::new(Id::unique("recover-dim")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
        ui.painter().rect_filled(Rect::from_min_size(screen.min, screen.size()), 0.0, Color32::from_black_alpha(150));
    });

    let mut action = egui::Area::new(Id::unique("recover-card"))
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show(ctx, |ui| render(ui, &recovery_view(library)))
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
        Action::None => {}
    }
}

fn recovery_view(library: &Library) -> View {
    let journal = library.recovery.as_ref().expect("checked by show_recover");
    let total = journal.entries.len();
    let folder = std::path::Path::new(&journal.folder).file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_else(|| journal.folder.clone());

    let preview = preview_recovery(journal);
    let (rows, more, banner, confirm, note) = match &preview {
        Ok(pairs) => {
            let rows: Vec<Row> = pairs.iter().take(5).map(|pair| Row { from: pair.from.clone(), to: pair.to.clone(), conflict: false, reason: None }).collect();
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
    }
}

fn undo_view(library: &Library) -> View {
    let record = library.undo.as_ref().expect("checked by show_undo");
    let count = record.pairs.len();
    let folder = std::path::Path::new(&record.folder).file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();

    let rows = record.pairs.iter().take(5).map(|pair| Row { from: pair.to.clone(), to: pair.from.clone(), conflict: false, reason: None }).collect();
    let more = if count > 5 { Some(format!("and {} more…", count - 5)) } else { None };

    View {
        title: format!("Undo {count} rename{}?", if count == 1 { "" } else { "s" }),
        sub: format!("{} · the names these files had before the last rename", folder),
        banner: None,
        rows,
        more,
        confirm: (format!("Undo {count} file{}", if count == 1 { "" } else { "s" }), true),
        cancel: Some(("Keep names".to_string(), true)),
        note: "Only names change. If one of the original names has been taken again, or a renamed file is gone, the undo stops before the first file moves."
            .to_string(),
        finished: false,
    }
}

fn render(ui: &mut Ui, view: &View) -> Action {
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
                theme::banner(ui, title, detail, *tone);
            }

            if !view.rows.is_empty() {
                ui.add_space(12.0);
                for row in &view.rows {
                    entry_row(ui, inner, row);
                }
                if let Some(more) = view.more.as_ref() {
                    let (rect, _) = ui.allocate_exact_size(vec2(inner, 20.0), Sense::hover());
                    let galley = theme::single_line(ui.painter(), more, FontId::monospace(10.5), theme::FAINT, inner);
                    ui.painter().galley(pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, theme::FAINT);
                }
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

fn entry_row(ui: &mut Ui, width: f32, row: &Row) {
    // A reviewed conflict carries its reason on a second line, which is what the
    // dialog was missing when it only said "blocked".
    let (rect, _) = ui.allocate_exact_size(vec2(width, if row.reason.is_some() { 34.0 } else { 20.0 }), Sense::hover());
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
        };
    }

    let conflicts = flow.conflicts();
    let actionable = flow.actionable();
    let entries = flow.plan.as_ref().map(|plan| plan.entries.clone()).unwrap_or_default();
    // The review puts what cannot move first, with the reason, so the blocked
    // takes are named instead of only counted.
    let blocked_entries: Vec<&PlanEntry> =
        entries.iter().filter(|entry| matches!(entry.conflict, PlanConflict::Exists | PlanConflict::Duplicate | PlanConflict::Invalid)).collect();
    let blocked = !blocked_entries.is_empty();
    let nothing = !blocked && !entries.is_empty() && actionable == 0;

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
                "Takeflow will not overwrite a file, so the takes below stay put. The other {actionable} still move, to the names in the library's NEW NAME column."
            )
        } else {
            "Nothing can move with this template yet. Change it, or clear what is in the way, then open the preview again.".to_string()
        };
        Some((headline, detail, theme::WARN))
    } else if nothing {
        Some(("These files already match this template".to_string(), "Change the name template or select different takes.".to_string(), theme::MUTED))
    } else {
        None
    };

    let rows: Vec<Row> = if blocked {
        blocked_entries
            .iter()
            .take(6)
            .map(|entry| Row { from: entry.from.clone(), to: entry.to.clone(), conflict: true, reason: entry.detail.clone() })
            .collect()
    } else {
        entries
            .iter()
            .take(5)
            .map(|entry| Row { from: entry.from.clone(), to: entry.to.clone(), conflict: entry.conflict != PlanConflict::None, reason: None })
            .collect()
    };
    let listed = if blocked { blocked_entries.len() } else { entries.len() };
    let more = if listed > rows.len() { Some(format!("and {} more…", listed - rows.len())) } else { None };

    let confirm_label = if flow.running {
        "Renaming…".to_string()
    } else if !blocked {
        format!("Rename {actionable} file{}", if actionable == 1 { "" } else { "s" })
    } else if actionable == 0 {
        "Nothing to rename".to_string()
    } else {
        format!("Rename the {actionable} ready")
    };

    View {
        title,
        sub,
        banner,
        rows,
        more,
        confirm: (confirm_label, !flow.running && actionable > 0),
        cancel: Some(("Cancel".to_string(), !flow.running)),
        note: safety.to_string(),
        finished: false,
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
        rows: report.failed.iter().map(|failure| Row { from: failure.file_name.clone(), to: failure.error.clone(), conflict: true, reason: None }).collect(),
        more: None,
        confirm: ("Done".to_string(), true),
        cancel: None,
        note: "Nothing was overwritten and no temporary files were left behind. Rescan to see the folder as it is now.".to_string(),
        finished: true,
    }
}

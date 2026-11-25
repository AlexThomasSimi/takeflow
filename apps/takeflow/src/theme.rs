//! Palette, glass chrome and the hand-painted controls.
//!
//! Every number here comes from `apps/takeflow/ui/styles.css`: the `.glass` rule
//! (1px border, inset top highlight, 18px radius, 0 18px 45px shadow), `.chip`,
//! `.btn`, `input[type=checkbox]` and the panel labels. Keeping them in one place
//! is what makes the egui window and the Tauri window look like the same app.
//!
//! Controls are painted by hand instead of themed egui widgets: the CSS design is
//! all translucent fills and 1px strokes, which egui's `Visuals` cannot express
//! exactly. Each helper still allocates through `Ui`, so layout, hit testing and
//! accessibility ids behave like any other widget.

use eframe::egui::{self, pos2, vec2, Color32, CornerRadius, FontId, Margin, Painter, Pos2, Rect, Sense, Shadow, Stroke, StrokeKind, Ui};

pub const INK: Color32 = Color32::from_rgb(0xed, 0xf4, 0xfd);
pub const MUTED: Color32 = Color32::from_rgb(0x8b, 0x99, 0xad);
pub const FAINT: Color32 = Color32::from_rgb(0x6b, 0x7a, 0x8f);
pub const ACCENT: Color32 = Color32::from_rgb(0x8f, 0xe1, 0xff);
pub const OK: Color32 = Color32::from_rgb(0x8c, 0xe8, 0xbd);
pub const WARN: Color32 = Color32::from_rgb(0xff, 0xd0, 0x8a);
pub const BAD: Color32 = Color32::from_rgb(0xff, 0xa3, 0xa3);
/// The near-black text colour used on accent-filled controls (`#06121e`).
pub const DEEP: Color32 = Color32::from_rgb(0x06, 0x12, 0x1e);

pub fn white(alpha: u8) -> Color32 {
    Color32::from_white_alpha(alpha)
}

pub fn accent(alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(0x8f, 0xe1, 0xff, alpha)
}

/// The `.glass` rule. `inner_margin` is per-card because `.card` and `.session`
/// pad differently.
pub fn glass(radius: u8, inner_margin: Margin) -> egui::Frame {
    egui::Frame::NONE
        .fill(Color32::from_white_alpha(18))
        .stroke(Stroke::new(1.0, Color32::from_white_alpha(36)))
        .corner_radius(CornerRadius::same(radius))
        .inner_margin(inner_margin)
        .shadow(Shadow { offset: [0, 18], blur: 45, spread: 0, color: Color32::from_black_alpha(105) })
}

/// `.card { padding: 14px }`.
pub fn card() -> egui::Frame {
    glass(18, Margin::same(14))
}

/// `inset 0 1px 0 rgba(255,255,255,.2)` and `inset 0 -1px 0 rgba(0,0,0,.25)`.
pub fn inset_highlight(painter: &Painter, rect: Rect) {
    let top = Rect::from_min_max(pos2(rect.left() + 16.0, rect.top() + 1.0), pos2(rect.right() - 16.0, rect.top() + 2.0));
    painter.rect_filled(top, CornerRadius::same(1), Color32::from_white_alpha(51));

    let bottom = Rect::from_min_max(pos2(rect.left() + 16.0, rect.bottom() - 2.0), pos2(rect.right() - 16.0, rect.bottom() - 1.0));
    painter.rect_filled(bottom, CornerRadius::same(1), Color32::from_black_alpha(64));
}

/// Text with letter spacing, which egui's galley layout does not expose.
pub fn tracked(painter: &Painter, at: Pos2, text: &str, font: FontId, color: Color32, tracking: f32) {
    let mut x = at.x;
    for character in text.chars() {
        let galley = painter.layout_no_wrap(character.to_string(), font.clone(), color);
        let width = galley.size().x;
        painter.galley(pos2(x, at.y), galley, color);
        x += width + tracking;
    }
}

fn tracked_width(painter: &Painter, text: &str, font: FontId, tracking: f32) -> f32 {
    let mut width = 0.0;
    for character in text.chars() {
        width += painter.layout_no_wrap(character.to_string(), font.clone(), FAINT).size().x + tracking;
    }
    (width - tracking).max(0.0)
}

/// `.panel-label`: 10px, 700 weight, uppercase, 0.09em tracking.
pub fn panel_label(ui: &mut Ui, text: &str) {
    let font = FontId::proportional(10.0);
    let width = tracked_width(ui.painter(), text, font.clone(), 0.85);
    let (rect, _) = ui.allocate_exact_size(vec2(width + 1.0, 12.0), Sense::hover());
    tracked(ui.painter(), rect.left_top(), text, font, FAINT, 0.85);
}

/// One line, ellipsised to `width`.
///
/// Truncation is done by shortening the string rather than by a wrapping
/// `LayoutJob`: a plain galley keeps the same vertical metrics as every other
/// label, which is what keeps the session range on the title's baseline.
pub fn single_line(painter: &Painter, text: &str, font: FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let width = width.max(1.0);
    let full = painter.layout_no_wrap(text.to_owned(), font.clone(), color);
    if full.size().x <= width {
        return full;
    }

    let characters: Vec<char> = text.chars().collect();
    let mut best = "…".to_string();
    let mut low = 0usize;
    let mut high = characters.len();
    while low < high {
        let middle = (low + high).div_ceil(2);
        let mut candidate: String = characters[..middle].iter().collect();
        candidate.push('…');
        if painter.layout_no_wrap(candidate.clone(), font.clone(), color).size().x <= width {
            best = candidate;
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    painter.layout_no_wrap(best, font, color)
}

/// One line ellipsised in the middle, so the end of a long name survives.
///
/// OBS and Replay names share a long prefix (`Replay 2026-11-18 …`), so cutting
/// the tail left four rows reading exactly the same. The tail is what tells them
/// apart; the head says which recorder and day.
pub fn middle_line(painter: &Painter, text: &str, font: FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let width = width.max(1.0);
    let full = painter.layout_no_wrap(text.to_owned(), font.clone(), color);
    if full.size().x <= width {
        return full;
    }

    let characters: Vec<char> = text.chars().collect();
    let mut best = "…".to_string();
    let mut low = 0usize;
    let mut high = characters.len().saturating_sub(1);
    while low < high {
        let middle = (low + high).div_ceil(2);
        // A little more of the tail than the head: extensions and timestamps sit there.
        let head = middle * 2 / 5;
        let tail = middle - head;
        let candidate = format!("{}…{}", characters[..head].iter().collect::<String>(), characters[characters.len() - tail..].iter().collect::<String>());
        if painter.layout_no_wrap(candidate.clone(), font.clone(), color).size().x <= width {
            best = candidate;
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    painter.layout_no_wrap(best, font, color)
}

/// Wrapped body text (the sidebar hints and the empty state copy).
pub fn paragraph(ui: &mut Ui, text: &str, font: FontId, color: Color32, line_height: f32) -> Rect {
    let width = ui.available_width();
    let mut job = egui::text::LayoutJob::default();
    job.append(text, 0.0, egui::TextFormat { font_id: font, color, line_height: Some(line_height), ..Default::default() });
    job.wrap = egui::text::TextWrapping { max_width: width.max(1.0), max_rows: usize::MAX, break_anywhere: false, overflow_character: None };

    let galley = ui.painter().layout_job(job);
    let (rect, _) = ui.allocate_exact_size(vec2(width, galley.size().y), Sense::hover());
    ui.painter().galley(rect.left_top(), galley, color);
    rect
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Ghost,
}

struct Painted {
    rect: Rect,
    galley: std::sync::Arc<egui::Galley>,
    kind: Kind,
    hovered: bool,
    enabled: bool,
    text: Color32,
}

fn paint(painter: &Painter, button: Painted) {
    let fill = match button.kind {
        Kind::Primary => {
            if button.hovered {
                Color32::from_rgb(0xa5, 0xe9, 0xff)
            } else {
                ACCENT
            }
        }
        Kind::Ghost => Color32::TRANSPARENT,
    };
    if button.enabled {
        painter.rect_filled(button.rect, CornerRadius::same(9), fill);
    }

    if button.kind == Kind::Ghost && button.enabled {
        let alpha = if button.hovered { 77 } else { 41 };
        painter.rect_stroke(button.rect, CornerRadius::same(9), Stroke::new(1.0, Color32::from_white_alpha(alpha)), StrokeKind::Inside);
    }

    let color = if !button.enabled {
        button.text.gamma_multiply(0.55)
    } else if button.hovered && button.kind == Kind::Ghost {
        INK
    } else {
        button.text
    };
    let position = button.rect.center() - button.galley.size() * 0.5;
    painter.galley(position, button.galley, color);
}

fn button_text(kind: Kind) -> Color32 {
    match kind {
        Kind::Primary => DEEP,
        Kind::Ghost => MUTED,
    }
}

/// `.btn`, `.btn.primary`, `.btn.secondary` and `.btn.ghost`.
pub fn button(ui: &mut Ui, label: &str, kind: Kind, small: bool, enabled: bool) -> bool {
    let size = if small { 11.0 } else { 12.5 };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(size), button_text(kind));
    let (pad_x, pad_y) = if small { (9.0, 5.0) } else { (12.0, 7.0) };
    let desired = vec2(galley.size().x + pad_x * 2.0, galley.size().y + pad_y * 2.0);

    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(desired, sense);
    paint(ui.painter(), Painted { rect, galley, kind, hovered: enabled && response.hovered(), enabled, text: button_text(kind) });
    enabled && response.clicked()
}

/// A button at a known rectangle, for the centred empty state.
pub fn button_at(ui: &mut Ui, center: Pos2, label: &str, kind: Kind, small: bool) -> bool {
    let size = if small { 11.0 } else { 12.5 };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(size), button_text(kind));
    let (pad_x, pad_y) = if small { (9.0, 5.0) } else { (12.0, 7.0) };
    let rect = Rect::from_center_size(center, vec2(galley.size().x + pad_x * 2.0, galley.size().y + pad_y * 2.0));
    let response = ui.interact(rect, ui.scope_id().with(("button-at", label)), Sense::click());
    paint(ui.painter(), Painted { rect, galley, kind, hovered: response.hovered(), enabled: true, text: button_text(kind) });
    response.clicked()
}

/// `.chip`, with `.chip.active` for the selected session gap.
pub fn chip(ui: &mut Ui, label: &str, active: bool) -> bool {
    chip_with(ui, label, active, FontId::proportional(11.0))
}

/// The template tokens are monospace in the Tauri app.
pub fn mono_chip(ui: &mut Ui, label: &str, active: bool) -> bool {
    chip_with(ui, label, active, FontId::monospace(11.0))
}

fn chip_with(ui: &mut Ui, label: &str, active: bool, font: FontId) -> bool {
    let text = if active { DEEP } else { MUTED };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, text);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 20.0, galley.size().y + 10.0), Sense::click());
    let painter = ui.painter();

    let fill = if active {
        ACCENT
    } else if response.hovered() {
        Color32::from_white_alpha(31)
    } else {
        Color32::from_white_alpha(18)
    };
    painter.rect_filled(rect, CornerRadius::same(8), fill);

    if !active {
        painter.rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(1.0, Color32::from_white_alpha(if response.hovered() { 20 } else { 26 })),
            StrokeKind::Inside,
        );
    }

    let color = if active {
        DEEP
    } else if response.hovered() {
        INK
    } else {
        MUTED
    };
    painter.galley(rect.center() - galley.size() * 0.5, galley, color);
    response.clicked()
}

/// `input[type=checkbox]`: a 15px rounded square with a hand-drawn tick.
pub fn paint_checkbox(painter: &Painter, rect: Rect, checked: bool, indeterminate: bool) {
    let radius = CornerRadius::same(4);
    if checked {
        painter.rect_filled(rect, radius, ACCENT);
    } else {
        painter.rect_filled(rect, radius, Color32::from_white_alpha(26));
        painter.rect_stroke(rect, radius, Stroke::new(1.0, Color32::from_white_alpha(51)), StrokeKind::Inside);
    }

    if checked {
        let stroke = Stroke::new(1.9, DEEP);
        painter.line_segment([pos2(rect.left() + 3.6, rect.center().y + 0.2), pos2(rect.left() + 6.4, rect.bottom() - 3.6)], stroke);
        painter.line_segment([pos2(rect.left() + 6.4, rect.bottom() - 3.6), pos2(rect.right() - 3.4, rect.top() + 4.2)], stroke);
    } else if indeterminate {
        painter.line_segment([pos2(rect.left() + 4.0, rect.center().y), pos2(rect.right() - 4.0, rect.center().y)], Stroke::new(1.5, INK));
    }
}

/// A checkbox at a known rectangle; the response is separate from any row click.
pub fn checkbox_at(ui: &mut Ui, rect: Rect, checked: bool, indeterminate: bool, id: impl std::hash::Hash + std::fmt::Debug) -> bool {
    let response = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    paint_checkbox(ui.painter(), rect, checked, indeterminate);
    response.clicked()
}

/// `input[type=text]`: a single-line field in the same glass as the cards.
pub fn input(ui: &mut Ui, value: &mut String) -> egui::Response {
    ui.scope(|ui| {
        let visuals = ui.visuals_mut();
        visuals.extreme_bg_color = Color32::from_rgba_unmultiplied(4, 8, 14, 184);
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, white(26));
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, accent(140));
        visuals.widgets.active.bg_stroke = Stroke::new(1.0, accent(140));
        visuals.widgets.inactive.corner_radius = CornerRadius::same(9);
        visuals.widgets.hovered.corner_radius = CornerRadius::same(9);
        visuals.widgets.active.corner_radius = CornerRadius::same(9);
        visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(143, 225, 255, 70);

        ui.add(egui::TextEdit::singleline(value).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(9, 7)).font(egui::TextStyle::Monospace))
    })
    .inner
}

/// The radio buttons under the name template.
pub fn radio(ui: &mut Ui, label: &str, selected: bool) -> bool {
    let font = FontId::proportional(11.5);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, MUTED);
    let desired = vec2(13.0 + 6.0 + galley.size().x, galley.size().y.max(13.0));
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    let painter = ui.painter();

    let center = pos2(rect.left() + 6.5, rect.center().y);
    painter.circle_filled(center, 6.5, Color32::from_white_alpha(18));
    painter.circle_stroke(center, 6.5, Stroke::new(1.0, if selected { ACCENT } else { Color32::from_white_alpha(61) }));
    if selected {
        painter.circle_filled(center, 3.0, ACCENT);
    }

    let color = if response.hovered() { INK } else { MUTED };
    painter.galley(pos2(center.x + 6.5 + 6.0, rect.center().y - galley.size().y / 2.0), galley, color);
    response.clicked()
}

/// The rounded folder / folder-picker target at the top of the sidebar.
pub fn folder_block(ui: &mut Ui, title: &str, path: &str) -> bool {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 54.0), Sense::click());
    let painter = ui.painter();

    painter.rect_filled(rect, CornerRadius::same(10), Color32::from_white_alpha(if response.hovered() { 20 } else { 13 }));
    painter.rect_stroke(rect, CornerRadius::same(10), Stroke::new(1.0, Color32::from_white_alpha(23)), StrokeKind::Inside);

    let inner = rect.shrink2(vec2(10.0, 9.0));
    let title_galley = single_line(painter, title, FontId::proportional(13.0), INK, inner.width());
    painter.galley(inner.left_top(), title_galley.clone(), INK);

    let path_galley = single_line(painter, path, FontId::proportional(10.5), FAINT, inner.width());
    painter.galley(pos2(inner.left(), inner.top() + title_galley.size().y + 2.0), path_galley, FAINT);

    response.clicked()
}

/// `pre.code`: a dark monospace block, wrapped and scrollable past 128px, which
/// is what `max-height: 128px; overflow: auto` does in the CSS.
pub fn code_block(ui: &mut Ui, text: &str) {
    let width = ui.available_width();
    let pad = 8.0;

    let mut job = egui::text::LayoutJob::default();
    job.append(text, 0.0, egui::TextFormat { font_id: FontId::monospace(9.5), color: MUTED, line_height: Some(13.0), ..Default::default() });
    job.wrap = egui::text::TextWrapping { max_width: (width - pad * 2.0).max(1.0), max_rows: usize::MAX, break_anywhere: true, overflow_character: None };
    let height = (ui.painter().layout_job(job).size().y + pad * 2.0).min(128.0);

    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(8), Color32::from_rgba_unmultiplied(4, 8, 14, 184));

    let inner = rect.shrink(pad);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    egui::ScrollArea::vertical().id_salt("takeflow-code").auto_shrink([false; 2]).show(&mut child, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let mut job = egui::text::LayoutJob::default();
        job.append(text, 0.0, egui::TextFormat { font_id: FontId::monospace(9.5), color: MUTED, line_height: Some(13.0), ..Default::default() });
        job.wrap = egui::text::TextWrapping { max_width: inner.width(), max_rows: usize::MAX, break_anywhere: true, overflow_character: None };
        let galley = ui.painter().layout_job(job);
        let (row, _) = ui.allocate_exact_size(vec2(inner.width(), galley.size().y), Sense::hover());
        ui.painter().galley(row.left_top(), galley, MUTED);
    });
}

/// A sentence wrapped at its spaces. A word is only cut when it is wider than
/// the line on its own, so a long path still stays inside the panel while
/// ordinary prose never ends up split mid-word.
fn sentence(painter: &Painter, text: &str, font: FontId, color: Color32, line_height: f32, max_width: f32) -> std::sync::Arc<egui::Galley> {
    let max_width = max_width.max(1.0);
    let layout = |break_anywhere| {
        let mut job = egui::text::LayoutJob::default();
        job.append(text, 0.0, egui::TextFormat { font_id: font.clone(), color, line_height: Some(line_height), ..Default::default() });
        job.wrap = egui::text::TextWrapping { max_width, max_rows: usize::MAX, break_anywhere, overflow_character: None };
        painter.layout_job(job)
    };
    let galley = layout(false);
    if galley.size().x > max_width + 0.5 {
        layout(true)
    } else {
        galley
    }
}

/// A `.banner` for preview errors and scan failures.
pub fn banner(ui: &mut Ui, title: &str, detail: &str, tone: Color32) {
    banner_action(ui, title, detail, tone, None, false);
}

/// A banner with an optional button on the right, which is how the report
/// card offers to undo the rename it is reporting. Returns whether the button
/// was clicked.
pub fn banner_action(ui: &mut Ui, title: &str, detail: &str, tone: Color32, action: Option<&str>, enabled: bool) -> bool {
    let width = ui.available_width();
    let pad = 12.0;
    let detail_font = FontId::proportional(11.0);
    let action_room = action.map(|_| 90.0).unwrap_or(0.0);
    let detail_galley = sentence(ui.painter(), detail, detail_font, MUTED, 15.0, width - pad * 2.0 - action_room);

    let title_galley = ui.painter().layout_no_wrap(title.to_owned(), FontId::proportional(11.5), tone);
    let height = pad + title_galley.size().y + 1.0 + detail_galley.size().y + pad;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(11), Color32::from_white_alpha(15));
    painter.rect_stroke(rect, CornerRadius::same(11), Stroke::new(1.0, tone.gamma_multiply(0.55)), StrokeKind::Inside);

    painter.galley(pos2(rect.left() + pad, rect.top() + pad - 4.0), title_galley.clone(), tone);
    painter.galley(pos2(rect.left() + pad, rect.top() + pad - 4.0 + title_galley.size().y + 1.0), detail_galley, MUTED);

    let mut clicked = false;
    if let (Some(label), true) = (action, enabled) {
        clicked = button_at(ui, pos2(rect.right() - pad - 30.0, rect.center().y), label, Kind::Ghost, true);
    }
    clicked
}

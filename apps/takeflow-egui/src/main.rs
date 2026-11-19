//! Takeflow, phase 1 of the pure-Rust UI: an egui/wgpu window with an acrylic DWM
//! backdrop, the aurora gradient blurred offscreen, and one glass card on top.
//!
//! This is a side-by-side reference against the shipped Tauri window in
//! `apps/takeflow`. It has no library behind it yet: it proves the look is
//! reproducible without HTML, CSS or a webview.

mod backdrop;
mod glass;

use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Rect, Stroke, StrokeKind};

// Straight out of apps/takeflow/ui/styles.css.
const INK: Color32 = Color32::from_rgb(0xed, 0xf4, 0xfd);
const MUTED: Color32 = Color32::from_rgb(0x8b, 0x99, 0xad);
const FAINT: Color32 = Color32::from_rgb(0x6b, 0x7a, 0x8f);
const ACCENT: Color32 = Color32::from_rgb(0x8f, 0xe1, 0xff);

const TITLEBAR_HEIGHT: f32 = 44.0;

fn main() -> eframe::Result<()> {
    // wgpu's default backend order reaches for Vulkan first, and the Intel UHD 620
    // Vulkan driver on this machine segfaults before eframe can report anything.
    // DX12 runs, so ask for it unless the caller already picked a backend. Other
    // platforms keep wgpu's own choice (Metal on macOS, Vulkan on Linux).
    #[cfg(windows)]
    if std::env::var_os("WGPU_BACKEND").is_none() {
        std::env::set_var("WGPU_BACKEND", "dx12");
    }

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_title("Takeflow — Rust UI")
            .with_inner_size([1180.0, 680.0])
            .with_min_inner_size([820.0, 520.0])
            .with_decorations(false)
            .with_transparent(true),
        ..Default::default()
    };

    eframe::run_native("Takeflow — Rust UI", options, Box::new(|cc| Ok(Box::new(Takeflow::new(cc)))))
}

struct Takeflow {
    glass: glass::Glass,
    backdrop: Option<backdrop::Backdrop>,
}

impl Takeflow {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self { glass: glass::Glass::new(cc), backdrop: None }
    }

    fn titlebar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, bar: Rect) {
        let drag = ui.interact(bar, ui.scope_id().with("titlebar-drag"), egui::Sense::click_and_drag());
        if drag.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        }

        let painter = ui.painter();
        painter.text(pos2(bar.left() + 20.0, bar.center().y), Align2::LEFT_CENTER, "Takeflow", FontId::proportional(13.0), INK);
        painter.text(pos2(bar.left() + 84.0, bar.center().y + 0.5), Align2::LEFT_CENTER, "Rust UI prototype", FontId::proportional(11.5), FAINT);

        window_button(ui, "window-minimize", bar.right() - 52.0, bar.center().y, Glyph::Minimize, |ctx| {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true))
        });
        window_button(ui, "window-close", bar.right() - 20.0, bar.center().y, Glyph::Close, |ctx| ctx.send_viewport_cmd(egui::ViewportCommand::Close));
    }
}

impl eframe::App for Takeflow {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // Fully transparent: what shows through is the DWM backdrop.
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        if self.backdrop.is_none() {
            self.backdrop = Some(backdrop::apply(frame));
        }

        let screen = ui.max_rect();
        let texture = self.glass.texture(screen.size(), ctx.pixels_per_point());

        // The backdrop is painted first so everything else lands on top of it.
        ui.painter().image(texture, screen, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);

        let titlebar = Rect::from_min_max(screen.min, pos2(screen.right(), screen.top() + TITLEBAR_HEIGHT));
        self.titlebar(ui, &ctx, titlebar);

        let card = Rect::from_center_size(screen.center(), vec2(500.0, 344.0));
        glass_card(ui.painter(), card);
        card_text(ui.painter(), card, self.backdrop);
    }
}

#[derive(Clone, Copy)]
enum Glyph {
    Minimize,
    Close,
}

fn window_button(ui: &mut egui::Ui, id: &str, center_x: f32, center_y: f32, glyph: Glyph, on_click: impl FnOnce(&egui::Context)) {
    let ctx = ui.ctx().clone();
    let rect = Rect::from_center_size(pos2(center_x, center_y), vec2(30.0, 26.0));
    let response = ui.interact(rect, ui.scope_id().with(id), egui::Sense::click());
    let painter = ui.painter();

    if response.hovered() {
        painter.rect_filled(rect, CornerRadius::same(7), Color32::from_white_alpha(18));
    }

    let color = if response.hovered() { INK } else { MUTED };
    let stroke = Stroke::new(1.2, color);
    let center = rect.center();
    match glyph {
        Glyph::Minimize => {
            painter.line_segment([pos2(center.x - 5.0, center.y + 4.0), pos2(center.x + 5.0, center.y + 4.0)], stroke);
        }
        Glyph::Close => {
            painter.line_segment([pos2(center.x - 4.5, center.y - 4.5), pos2(center.x + 4.5, center.y + 4.5)], stroke);
            painter.line_segment([pos2(center.x + 4.5, center.y - 4.5), pos2(center.x - 4.5, center.y + 4.5)], stroke);
        }
    }

    if response.clicked() {
        on_click(&ctx);
    }
}

/// The `.glass` rule: gradient fill, 1px border, inset highlight and drop shadow.
/// The CSS gradient is approximated with two stacked fills because egui draws flat
/// shapes; the blur behind the card is already in the backdrop texture.
fn glass_card(painter: &egui::Painter, rect: Rect) {
    for (spread, alpha) in [(30.0, 8u8), (16.0, 14), (0.0, 24)] {
        let shadow = Rect::from_min_max(rect.min + vec2(-spread, 18.0 - spread * 0.4), rect.max + vec2(spread, 18.0 + spread * 0.8));
        painter.rect_filled(shadow, CornerRadius::same(18), Color32::from_black_alpha(alpha));
    }

    painter.rect_filled(rect, CornerRadius::same(18), Color32::from_white_alpha(18));

    let sheen = Rect::from_min_max(rect.min, pos2(rect.max.x, rect.min.y + rect.height() * 0.62));
    painter.rect_filled(sheen, CornerRadius { nw: 18, ne: 18, sw: 0, se: 0 }, Color32::from_white_alpha(9));

    painter.rect_stroke(rect, CornerRadius::same(18), Stroke::new(1.0, Color32::from_white_alpha(36)), StrokeKind::Inside);

    let highlight = Rect::from_min_max(pos2(rect.left() + 16.0, rect.top() + 1.0), pos2(rect.right() - 16.0, rect.top() + 2.0));
    painter.rect_filled(highlight, CornerRadius::same(1), Color32::from_white_alpha(51));

    let base = Rect::from_min_max(pos2(rect.left() + 16.0, rect.bottom() - 2.0), pos2(rect.right() - 16.0, rect.bottom() - 1.0));
    painter.rect_filled(base, CornerRadius::same(1), Color32::from_black_alpha(64));
}

fn card_text(painter: &egui::Painter, rect: Rect, backdrop: Option<backdrop::Backdrop>) {
    let pad = 24.0;
    let left = rect.left() + pad;
    let mut y = rect.top() + pad;

    painter.text(pos2(left, y), Align2::LEFT_TOP, "Takeflow", FontId::proportional(24.0), INK);
    y += 34.0;
    painter.text(pos2(left, y), Align2::LEFT_TOP, "Pure Rust UI — phase 1", FontId::proportional(13.0), ACCENT);
    y += 20.0;
    painter.text(pos2(left, y), Align2::LEFT_TOP, "Same aurora, same glass, no webview.", FontId::proportional(12.5), MUTED);

    y += 26.0;
    painter.line_segment([pos2(left, y), pos2(rect.right() - pad, y)], Stroke::new(1.0, Color32::from_white_alpha(20)));

    y += 18.0;
    let rows = [
        ("backdrop", backdrop.map(|backdrop| backdrop.label()).unwrap_or("not applied yet")),
        ("aurora", "procedural gradient, gaussian blur, wgpu"),
        ("card", "egui rounded rect, inset 1px highlight"),
    ];
    for (label, value) in rows {
        painter.text(pos2(left, y + 1.0), Align2::LEFT_TOP, label, FontId::monospace(10.0), FAINT);
        painter.text(pos2(left + 76.0, y), Align2::LEFT_TOP, value, FontId::proportional(12.0), INK);
        y += 22.0;
    }

    let mut x = left;
    for label in ["egui 0.37", "wgpu 30", "no webview"] {
        x += chip(painter, pos2(x, rect.bottom() - pad - 26.0), label) + 8.0;
    }
}

fn chip(painter: &egui::Painter, at: egui::Pos2, label: &str) -> f32 {
    let galley = painter.layout_no_wrap(label.to_owned(), FontId::proportional(11.5), ACCENT);
    let rect = Rect::from_min_size(at, vec2(galley.size().x + 22.0, 26.0));
    painter.rect_filled(rect, CornerRadius::same(9), Color32::from_rgba_unmultiplied(143, 225, 255, 20));
    painter.rect_stroke(rect, CornerRadius::same(9), Stroke::new(1.0, Color32::from_rgba_unmultiplied(143, 225, 255, 55)), StrokeKind::Inside);
    painter.galley(rect.left_top() + vec2(11.0, 5.5), galley, ACCENT);
    rect.width()
}

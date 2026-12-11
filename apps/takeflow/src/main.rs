//! Takeflow: the window, drawn with egui on wgpu over `takeflow-core`.
//!
//! The window is the whole UI — sidebar, take library, rename preview and the
//! result report. The look is drawn here rather than by a stylesheet: the aurora
//! and its blur (see `glass`), the platform acrylic behind the window (see
//! `backdrop`), and the glass cards, chips and rows (see `theme`). There is no
//! HTML, CSS, JavaScript or webview, and no frontend build step.
//!
//! What this window does: scan a folder through core, group takes into sessions,
//! preview the rename plan, execute it after an explicit confirmation, remember
//! the folder, gap and template in the config file, and show the MCP client
//! config for `takeflow-mcp`.

mod backdrop;
mod format;
mod glass;
mod list;
mod modal;
mod motion;
mod shaders;
mod sidebar;
mod state;
mod theme;

use std::time::Duration;

use eframe::egui::{self, pos2, vec2, Color32, CornerRadius, FontId, Rect, Shape, Stroke, StrokeKind};
use eframe::egui_wgpu::{self, wgpu};
use state::Library;

const TITLEBAR_HEIGHT: f32 = 52.0;
const SIDEBAR_WIDTH: f32 = 320.0;

/// The workspace version this window was built from. It is shown in the
/// titlebar, in the sidebar's About card, and in the diagnostics block, so a bug
/// report can name the build.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> eframe::Result<()> {
    let renderer = Renderer::from_env();

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: renderer.wgpu_options(),
        viewport: egui::ViewportBuilder::default()
            .with_title(format!("Takeflow {VERSION}"))
            .with_inner_size([1180.0, 680.0])
            .with_min_inner_size([820.0, 520.0])
            .with_decorations(false)
            .with_transparent(true),
        ..Default::default()
    };

    eframe::run_native("Takeflow", options, Box::new(|cc| Ok(Box::new(Takeflow::new(cc)))))
}

/// Which backend the window asks wgpu for.
///
/// GL is the preference, not a fallback: on the machine this was measured on, the
/// same window and the same takes cost 97 MB of working set on GL against 318 MB on
/// DX12, almost all of it the driver's. DX12 is what runs when no GL adapter can
/// present, and Vulkan is left out entirely because its driver here segfaults
/// before eframe can report anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Renderer {
    /// GL, falling back to DX12.
    Auto,
    Gl,
    Dx12,
}

impl Renderer {
    /// `TAKEFLOW_BACKEND=gl|dx12` pins one; `WGPU_BACKEND` is read too so a
    /// wgpu-style override still works. Anything else keeps the preference.
    fn from_env() -> Self {
        let raw = std::env::var("TAKEFLOW_BACKEND").or_else(|_| std::env::var("WGPU_BACKEND")).unwrap_or_default();
        Self::parse(&raw)
    }

    fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "gl" | "opengl" => Self::Gl,
            "dx12" | "d3d12" => Self::Dx12,
            _ => Self::Auto,
        }
    }

    fn backends(self) -> wgpu::Backends {
        match self {
            Self::Gl => wgpu::Backends::GL,
            Self::Dx12 => wgpu::Backends::DX12,
            // Two backends: wgpu still enumerates both, and the selector below
            // picks GL first, so DX12 only wins when there is no GL adapter.
            Self::Auto if cfg!(windows) => wgpu::Backends::GL | wgpu::Backends::DX12,
            // Metal on macOS and Vulkan on Linux stay wgpu's own choice.
            Self::Auto => wgpu::Backends::PRIMARY,
        }
    }

    /// eframe's wgpu setup with an adapter selector that ranks GL ahead of DX12
    /// instead of taking whatever order the driver reports.
    fn wgpu_options(self) -> egui_wgpu::WgpuConfiguration {
        let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
        setup.instance_descriptor.backends = self.backends();
        setup.native_adapter_selector = Some(std::sync::Arc::new(move |adapters: &[wgpu::Adapter], surface: Option<&wgpu::Surface<'_>>| {
            let usable: Vec<&wgpu::Adapter> = adapters.iter().filter(|adapter| surface.is_none_or(|surface| adapter.is_surface_supported(surface))).collect();
            let backends: Vec<wgpu::Backend> = usable.iter().map(|adapter| adapter.get_info().backend).collect();
            let index = first_usable(&backends).ok_or_else(|| "no graphics adapter can draw this window".to_string())?;
            Ok(usable[index].clone())
        }));

        egui_wgpu::WgpuConfiguration { wgpu_setup: egui_wgpu::WgpuSetup::CreateNew(setup), ..Default::default() }
    }
}

/// Index of the adapter to draw with: GL when there is one, then DX12, then
/// whatever the driver offered first. A plain function so the order has a test.
fn first_usable(backends: &[wgpu::Backend]) -> Option<usize> {
    [wgpu::Backend::Gl, wgpu::Backend::Dx12]
        .iter()
        .find_map(|wanted| backends.iter().position(|backend| backend == wanted))
        .or_else(|| (!backends.is_empty()).then_some(0))
}

#[cfg(test)]
mod tests {
    use super::{first_usable, Renderer};
    use eframe::egui_wgpu::wgpu::Backend;

    #[test]
    fn gl_is_preferred_and_dx12_is_the_fallback() {
        assert_eq!(first_usable(&[Backend::Gl, Backend::Dx12]), Some(0));
        assert_eq!(first_usable(&[Backend::Dx12, Backend::Gl]), Some(1), "GL wins wherever the driver lists it");
        assert_eq!(first_usable(&[Backend::Dx12]), Some(0), "DX12 draws when there is no GL adapter");
        assert_eq!(first_usable(&[Backend::Vulkan]), Some(0), "an unknown driver is better than no window");
        assert_eq!(first_usable(&[]), None);
    }

    #[test]
    fn the_override_names_a_backend_and_ignores_anything_else() {
        assert_eq!(Renderer::parse("gl"), Renderer::Gl);
        assert_eq!(Renderer::parse(" OpenGL "), Renderer::Gl);
        assert_eq!(Renderer::parse("dx12"), Renderer::Dx12);
        assert_eq!(Renderer::parse("D3D12"), Renderer::Dx12);
        assert_eq!(Renderer::parse(""), Renderer::Auto);
        assert_eq!(Renderer::parse("vulkan"), Renderer::Auto, "an unknown name keeps the preference");
    }
}

struct Takeflow {
    glass: glass::Glass,
    backdrop: Option<backdrop::Backdrop>,
    /// The window's frame state, remembered between frames so the platform work
    /// happens when the window changes rather than every frame.
    frame_fit: backdrop::FrameFit,
    library: Library,
    /// The window's own motion state: which fades are in flight. Cheap, and
    /// dropped with the window.
    motion: motion::Motion,
    booted: bool,
}

impl Takeflow {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self {
            glass: glass::Glass::new(cc),
            backdrop: None,
            frame_fit: backdrop::FrameFit::new(),
            library: Library::new(),
            motion: motion::Motion::new(),
            booted: false,
        }
    }

    fn titlebar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, bar: Rect) {
        let drag = ui.interact(bar, ui.scope_id().with("titlebar-drag"), egui::Sense::click_and_drag());
        if drag.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        // The OS moves a window handed to `StartDrag`, and frames drawn while it
        // moves can leave the previous titlebar at its old offset, which reads as
        // a second set of window buttons. Keep painting through the drag.
        if drag.dragged() {
            ctx.request_repaint();
        }
        if drag.double_clicked() {
            let maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        }

        let painter = ui.painter();

        // .mark: 22px accent square with a play glyph.
        let mark = Rect::from_min_size(pos2(bar.left() + 18.0, bar.center().y - 11.0), vec2(22.0, 22.0));
        painter.rect_filled(mark, CornerRadius::same(7), theme::ACCENT);
        painter.add(Shape::convex_polygon(
            vec![
                pos2(mark.center().x - 3.2, mark.center().y - 4.6),
                pos2(mark.center().x + 4.4, mark.center().y),
                pos2(mark.center().x - 3.2, mark.center().y + 4.6),
            ],
            theme::DEEP,
            Stroke::NONE,
        ));

        let name = painter.layout_no_wrap("Takeflow".to_owned(), FontId::proportional(14.5), theme::INK);
        let name_pos = pos2(mark.right() + 9.0, bar.center().y - name.size().y / 2.0);
        painter.galley(name_pos, name.clone(), theme::INK);

        // The build, right beside the name: a screenshot then says which version
        // is in it without opening anything.
        let version = painter.layout_no_wrap(format!("v{VERSION}"), FontId::proportional(10.5), theme::FAINT);
        let version_pos = pos2(name_pos.x + name.size().x + 7.0, bar.center().y - version.size().y / 2.0);
        painter.galley(version_pos, version.clone(), theme::FAINT);

        let tag = painter.layout_no_wrap("recording organizer".to_owned(), FontId::proportional(11.0), theme::FAINT);
        painter.galley(pos2(version_pos.x + version.size().x + 9.0, bar.center().y - tag.size().y / 2.0), tag, theme::FAINT);

        // .path-chip: the current folder, centred and truncated.
        let label = self.library.folder.as_deref().map(format::native_path).unwrap_or_else(|| "No recording folder selected".to_string());
        let max_width = (bar.width() * 0.62).min(560.0);
        let galley = theme::single_line(painter, &label, FontId::proportional(11.5), theme::MUTED, max_width - 28.0);
        let chip = Rect::from_center_size(pos2(bar.center().x, bar.center().y), vec2(galley.size().x + 28.0, 26.0));
        painter.rect_filled(chip, CornerRadius::same(9), Color32::from_white_alpha(15));
        painter.rect_stroke(chip, CornerRadius::same(9), Stroke::new(1.0, Color32::from_white_alpha(13)), StrokeKind::Inside);
        painter.galley(pos2(chip.center().x - galley.size().x / 2.0, chip.center().y - galley.size().y / 2.0), galley, theme::MUTED);

        window_button(ui, "window-minimize", bar.right() - 92.0, bar.center().y, Glyph::Minimize, |ctx| {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true))
        });
        window_button(ui, "window-maximize", bar.right() - 58.0, bar.center().y, Glyph::Maximize, |ctx| {
            let maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        });
        window_button(ui, "window-close", bar.right() - 24.0, bar.center().y, Glyph::Close, |ctx| ctx.send_viewport_cmd(egui::ViewportCommand::Close));
    }

    fn toast(&mut self, ui: &mut egui::Ui, screen: Rect) {
        let Some(toast) = self.library.toast.as_ref() else {
            // Forgotten while no toast is up, so the next message fades in again.
            self.motion.enter(ui.ctx(), ui.scope_id().with("takeflow-toast"), false, motion::ENTER);
            return;
        };

        // The toast rises the last few points as it fades in. The id carries the
        // text, so a second message animates while the first one goes.
        let enter = self.motion.enter(ui.ctx(), ui.scope_id().with(("takeflow-toast", toast.text.as_str())), true, motion::ENTER);
        let painter = ui.painter();
        let color = if toast.bad { theme::BAD } else { theme::INK }.gamma_multiply(enter);
        let galley = theme::single_line(painter, &toast.text, FontId::proportional(11.5), color, (screen.width() * 0.6).max(120.0));
        let rect = Rect::from_center_size(pos2(screen.center().x, screen.bottom() - 44.0 + (1.0 - enter) * motion::RISE), vec2(galley.size().x + 28.0, 34.0));
        painter.rect_filled(rect, CornerRadius::same(11), Color32::from_rgba_unmultiplied(4, 8, 14, (235.0 * enter) as u8));
        painter.rect_stroke(rect, CornerRadius::same(11), Stroke::new(1.0, Color32::from_white_alpha((36.0 * enter) as u8)), StrokeKind::Inside);
        painter.galley(pos2(rect.center().x - galley.size().x / 2.0, rect.center().y - galley.size().y / 2.0), galley, color);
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
        // A window state change can hand the caption bar back: take it away again
        // before this frame's titlebar is drawn over it. The refit for a maximized
        // window only runs when that state flips.
        let maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
        self.frame_fit.keep(frame, maximized);
        if !self.booted {
            self.booted = true;
            self.library.boot();
        }

        let screen = ui.max_rect();
        let texture = self.glass.texture(screen.size(), ctx.pixels_per_point());

        // The backdrop is painted first so everything else lands on top of it.
        ui.painter().image(texture, screen, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);

        let titlebar = Rect::from_min_max(screen.min, pos2(screen.right(), screen.top() + TITLEBAR_HEIGHT));
        self.titlebar(ui, &ctx, titlebar);

        self.library.poll();

        // Drag a folder onto the window and it opens, same as the picker.
        let dropped = ctx.input(|input| input.raw.dropped_files.iter().map(|file| file.path()).find(|path| path.is_dir()).map(|path| path.to_path_buf()));
        if let Some(folder) = dropped {
            self.library.set_folder(folder.to_string_lossy().to_string());
        }

        // F5 reads the folder again, Ctrl+O opens the picker, Ctrl+Z offers the
        // last rename back. None of them fire while a field has the keyboard,
        // where the same keys mean something else.
        let typing = ctx.egui_wants_keyboard_input();
        let (rescan, open, undo) = ctx.input(|input| {
            (
                input.key_pressed(egui::Key::F5),
                !typing && input.modifiers.command && input.key_pressed(egui::Key::O),
                !typing && input.modifiers.command && input.key_pressed(egui::Key::Z),
            )
        });
        if rescan && !self.library.scanning {
            self.library.rescan();
        }
        if open {
            if let Some(picked) = rfd::FileDialog::new().set_title("Choose your recording folder").pick_folder() {
                self.library.set_folder(picked.to_string_lossy().to_string());
            }
        }
        if undo {
            self.library.request_undo();
        }

        // One switch for every transition in the window, read from the saved
        // setting once per frame.
        motion::set_reduce(self.library.settings.reduce_motion);
        self.motion.reduce = self.library.settings.reduce_motion;

        if self.library.busy() || self.library.toast.is_some() {
            ctx.request_repaint_after(Duration::from_millis(120));
        } else if self.library.watching() {
            // The watch thread cannot wake the window, so an otherwise idle window
            // ticks slowly to pick up a take that landed while nothing moved.
            ctx.request_repaint_after(Duration::from_millis(600));
        }

        let body = Rect::from_min_max(pos2(screen.left(), titlebar.bottom()), screen.max);
        let sidebar_rect = Rect::from_min_max(body.min, pos2(body.left() + SIDEBAR_WIDTH, body.bottom()));
        let content_rect = Rect::from_min_max(pos2(body.left() + SIDEBAR_WIDTH, body.top()), body.max);

        // .sidebar { padding: 2px 18px 16px }
        let sidebar_inner =
            Rect::from_min_max(pos2(sidebar_rect.left() + 18.0, sidebar_rect.top() + 2.0), pos2(sidebar_rect.right() - 18.0, sidebar_rect.bottom() - 16.0));
        let backdrop_label = self.backdrop.map(backdrop::Backdrop::label).unwrap_or("not applied yet");
        ui.scope_builder(egui::UiBuilder::new().max_rect(sidebar_inner), |ui| sidebar::show(ui, &mut self.library, backdrop_label));

        // .content { padding: 2px 22px 10px }
        let content_inner =
            Rect::from_min_max(pos2(content_rect.left() + 22.0, content_rect.top() + 2.0), pos2(content_rect.right() - 22.0, content_rect.bottom() - 10.0));
        let library = &mut self.library;
        let motion = &mut self.motion;
        ui.scope_builder(egui::UiBuilder::new().max_rect(content_inner), |ui| list::show(ui, library, motion));

        self.toast(ui, screen);

        // Drawn last, on the foreground layer, so it covers the toast as well.
        if self.library.rename.is_some() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        modal::show(&ctx, &mut self.library, screen, &mut self.motion);
        modal::show_undo(&ctx, &mut self.library, screen, &mut self.motion);
        modal::show_recover(&ctx, &mut self.library, screen, &mut self.motion);
    }
}

#[derive(Clone, Copy)]
enum Glyph {
    Minimize,
    Maximize,
    Close,
}

fn window_button(ui: &mut egui::Ui, id: &str, center_x: f32, center_y: f32, glyph: Glyph, on_click: impl FnOnce(&egui::Context)) {
    let ctx = ui.ctx().clone();
    let rect = Rect::from_center_size(pos2(center_x, center_y), vec2(32.0, 30.0));
    let response = ui.interact(rect, ui.scope_id().with(id), egui::Sense::click());
    let painter = ui.painter();

    let closing = matches!(glyph, Glyph::Close);
    let hover = motion::on(ui, response.id, response.hovered(), motion::MICRO);
    if hover > 0.01 {
        let fill = if closing { Color32::from_rgb(0xc8, 0x3c, 0x3c) } else { Color32::from_white_alpha(26) };
        let surface = motion::pop(rect, hover);
        painter.rect_filled(surface, CornerRadius::same(8), Color32::from_rgba_unmultiplied(fill.r(), fill.g(), fill.b(), (fill.a() as f32 * hover) as u8));
    }

    let color = motion::mix(theme::MUTED, theme::INK, hover);
    let stroke = Stroke::new(1.2, color);
    let center = rect.center();
    match glyph {
        Glyph::Minimize => {
            painter.line_segment([pos2(center.x - 5.0, center.y + 4.0), pos2(center.x + 5.0, center.y + 4.0)], stroke);
        }
        Glyph::Maximize => {
            let box_rect = Rect::from_center_size(center, vec2(10.4, 10.4));
            painter.rect_stroke(box_rect, CornerRadius::same(1), stroke, StrokeKind::Inside);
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

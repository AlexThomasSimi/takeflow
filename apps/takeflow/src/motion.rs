//! Motion: how long a change takes, how it eases, and the switch that turns it
//! off.
//!
//! The window is immediate-mode, so any frame it draws rebuilds the sidebar, the
//! library and the glass in full. That makes motion worth having only when it is
//! short and stops by itself, and two things here enforce it. `on` rides egui's
//! own animation state, which asks for a repaint only while a value sits between
//! its ends. `Motion::enter` is a one-shot fade that asks for nothing once it has
//! landed. Nothing in this file polls a clock on a schedule, so an idle window
//! paints no frames at all.
//!
//! The galleries this look was taken from (reactbits, Aceternity, Untitled UI)
//! are React components and there is no webview here, so what is borrowed is the
//! timing and the restraint: a short fade, a few points of travel, a colour that
//! eases instead of snapping.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, Color32, Id, Rect};

/// Hover and press: fast enough that it reads as a direct response.
pub const MICRO: f32 = 0.11;
/// A banner, a toast, a row settling into place.
pub const STANDARD: f32 = 0.16;
/// A whole surface arriving, such as the dialog card.
pub const ENTER: f32 = 0.22;

/// How far a banner or toast travels while it arrives, in points.
pub const RISE: f32 = 6.0;

/// A dialog card travels further than a banner: it is the whole surface
/// arriving, so the last points of the move are what say it came from behind.
pub const LIFT: f32 = 14.0;

/// How far a surface grows at full hover, in points. Small on purpose: the
/// effect is a control leaning towards the pointer, not a jelly button.
pub const POP: f32 = 1.4;

/// The gap between one row's entrance and the next. A card of takes arrives as
/// a short ripple down the list instead of all at once, and the whole ripple is
/// over before the scan that produced it has finished painting.
pub const STAGGER: f32 = 0.018;

static REDUCE: AtomicBool = AtomicBool::new(false);

/// Whether every transition lands instantly.
///
/// Set once per frame from the saved setting. A static keeps the hand-painted
/// helpers from carrying the preference through every signature; it is one
/// relaxed atomic read per control per frame.
pub fn set_reduce(reduce: bool) {
    REDUCE.store(reduce, Ordering::Relaxed);
}

pub fn reduce() -> bool {
    REDUCE.load(Ordering::Relaxed)
}

/// The easing every transition shares: quick to leave, slow to land, so the
/// frames the eye waits on are the cheap ones.
pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// The rectangle a surface paints at `hover` (0..1): the same shape, a touch
/// larger around its centre, so a pointer landing on it reads as a small pop.
/// The rect the pointer was tested against does not change, so the growing edge
/// never steals the hover from a neighbour.
pub fn pop(rect: Rect, hover: f32) -> Rect {
    rect.expand(POP * hover.clamp(0.0, 1.0))
}

/// One colour mixed into another, alpha included, for hover fills and borders.
pub fn mix(from: Color32, to: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let channel = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(channel(from.r(), to.r()), channel(from.g(), to.g()), channel(from.b(), to.b()), channel(from.a(), to.a()))
}

/// How "on" a control is: 0 when it is not, 1 when it is, easing between them.
///
/// egui keeps the animation under `id` and asks for a repaint only while the
/// value is in flight, which is what makes a hover cost nothing at rest.
pub fn on(ui: &egui::Ui, id: Id, value: bool, time: f32) -> f32 {
    if reduce() || time <= 0.0 {
        return f32::from(u8::from(value));
    }
    ease_out(ui.ctx().animate_bool_with_time(id, value, time))
}

/// A one-shot entrance, shared by anything that appears on its own.
pub struct Motion {
    /// When each `id` was first seen, so a fade is measured from the frame it
    /// started rather than from a clock running for the whole session.
    started: HashMap<Id, f64>,
    /// Mirrors the saved setting, so `enter` can land instantly without reading
    /// the atomic twice.
    pub reduce: bool,
}

impl Motion {
    pub fn new() -> Self {
        Self { started: HashMap::new(), reduce: reduce() }
    }

    /// 0 on the frame the thing appears, easing to 1 over `time` and staying
    /// there. `present = false` forgets the start, so a banner that comes back
    /// animates again instead of snapping in at full strength.
    ///
    /// Only the frames in between ask for a repaint: once the value lands,
    /// nothing here wakes the window.
    pub fn enter(&mut self, ctx: &egui::Context, id: Id, present: bool, time: f32) -> f32 {
        self.enter_after(ctx, id, present, time, 0.0)
    }

    /// `enter`, held back by `delay` seconds, which is how a list staggers: every
    /// row starts its clock on the same frame and leans in a few milliseconds
    /// after the one above it.
    pub fn enter_after(&mut self, ctx: &egui::Context, id: Id, present: bool, time: f32, delay: f32) -> f32 {
        if !present {
            self.started.remove(&id);
            return 0.0;
        }
        if self.reduce || reduce() || time <= 0.0 {
            return 1.0;
        }

        let now = ctx.input(|input| input.time);
        // A long list puts one entry in here per row. Dropping the ones whose
        // fade is already over keeps the map proportional to what is still
        // moving instead of to the folder's size.
        if self.started.len() > 512 {
            self.started.retain(|_, started| now - *started < 2.0);
        }
        let start = *self.started.entry(id).or_insert(now);

        let elapsed = (now - start) as f32 - delay.max(0.0);
        let t = (elapsed.max(0.0) / time).clamp(0.0, 1.0);
        if t < 1.0 {
            ctx.request_repaint();
        }
        ease_out(t)
    }
}

impl Default for Motion {
    fn default() -> Self {
        Self::new()
    }
}

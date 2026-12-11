//! OS-level frosted glass behind the window.
//!
//! The aurora and the glass cards are ours, drawn with wgpu, and they behave the
//! same on every platform. The one thing that cannot be portable is a real blur of
//! the *desktop*: that is the compositor's job, and every OS spells it differently.
//!
//! - Windows: DWM acrylic (`DWMWA_SYSTEMBACKDROP_TYPE`, with the legacy accent
//!   policy as a fallback for Windows 10). Implemented.
//! - macOS: `NSVisualEffectView` vibrancy behind a transparent `NSWindow`.
//!   Not wired yet: the seam is here, the window already draws with alpha.
//! - Linux: compositor blur (KWin `_KDE_NET_WM_BLUR_BEHIND_REGION`, or the
//!   GNOME/Mutter equivalent). Not wired yet, same seam.
//!
//! Everything below the platform modules compiles everywhere, so a contributor on
//! Linux or macOS gets a working window and a clear label instead of a build error.

use eframe::Frame;

// Once the macOS and Linux compositor arms land, every target constructs this.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Backdrop {
    /// A compositor blur is in place behind the window.
    Compositor(&'static str),
    /// No compositor blur: the window is simply transparent over the aurora.
    Unavailable(&'static str),
}

impl Backdrop {
    pub fn label(self) -> &'static str {
        match self {
            Self::Compositor(what) => what,
            Self::Unavailable(reason) => reason,
        }
    }
}

pub fn apply(frame: &Frame) -> Backdrop {
    imp::apply(frame)
}

/// Keeps the window's frame in step with the window's state.
///
/// On Windows that means two different jobs with two different costs. The caption
/// style is taken away again as soon as the platform puts it back — winit re-applies
/// the window style when the window is first shown and whenever it is maximized or
/// restored, and an undecorated window that regains `WS_CAPTION` paints a second set
/// of caption buttons under this window's own — so it is checked every frame, which is
/// one style read. Keeping a maximized window on the monitor's work area needs the
/// window and monitor rects, so it only runs when the maximized state actually
/// changes.
pub struct FrameFit {
    maximized: Option<bool>,
}

impl FrameFit {
    pub fn new() -> Self {
        Self { maximized: None }
    }

    /// `maximized` is the viewport's state for this frame; the expensive refit runs
    /// on the first frame and whenever that state flips.
    pub fn keep(&mut self, frame: &Frame, maximized: bool) {
        imp::strip_caption(frame);
        if self.maximized == Some(maximized) {
            return;
        }
        self.maximized = Some(maximized);
        imp::fit_maximized(frame, maximized);
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;

    use eframe::Frame;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    use super::Backdrop;

    #[repr(C)]
    struct Margins {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct AccentPolicy {
        state: i32,
        flags: i32,
        gradient_color: u32,
        animation_id: i32,
    }

    #[repr(C)]
    struct WindowCompositionAttributeData {
        attribute: u32,
        data: *mut c_void,
        size: usize,
    }

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmExtendFrameIntoClientArea(hwnd: isize, margins: *const Margins) -> i32;
        fn DwmSetWindowAttribute(hwnd: isize, attribute: u32, value: *const c_void, size: u32) -> i32;
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct MonitorInfo {
        size: u32,
        monitor: Rect,
        work: Rect,
        flags: u32,
    }

    const MONITOR_DEFAULTTONEAREST: u32 = 2;

    #[link(name = "user32")]
    extern "system" {
        fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
        fn SetWindowLongPtrW(hwnd: isize, index: i32, value: isize) -> isize;
        fn SetWindowPos(hwnd: isize, after: isize, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32;
        fn IsZoomed(hwnd: isize) -> i32;
        fn MonitorFromWindow(hwnd: isize, flags: u32) -> isize;
        fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> i32;
        fn GetWindowRect(hwnd: isize, rect: *mut Rect) -> i32;
        fn GetClientRect(hwnd: isize, rect: *mut Rect) -> i32;
    }

    const GWL_STYLE: i32 = -16;
    /// The caption bar, and with it the buttons Windows paints into it. The
    /// minimize, maximize and system-menu bits stay: Windows needs them for
    /// Aero snap and the snap layouts, and they draw nothing without a caption.
    const WS_CAPTION: isize = 0x00c0_0000;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_FRAMECHANGED: u32 = 0x0020;

    // `SetWindowCompositionAttribute` is undocumented, so no import library exports it
    // by name: it only exists as an export of the already-loaded user32.dll.
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *const c_void;
    }

    type SetWindowCompositionAttributeFn = unsafe extern "system" fn(isize, *mut WindowCompositionAttributeData) -> i32;

    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
    const DWMSBT_TRANSIENTWINDOW: i32 = 3;

    const WCA_ACCENT_POLICY: u32 = 19;
    const ACCENT_ENABLE_ACRYLICBLURBEHIND: i32 = 4;

    pub fn apply(frame: &Frame) -> Backdrop {
        let Ok(handle) = frame.window_handle() else {
            return Backdrop::Unavailable("no window handle");
        };
        let RawWindowHandle::Win32(win32) = handle.as_raw() else {
            return Backdrop::Unavailable("not a Win32 window");
        };
        let hwnd = win32.hwnd.get();

        // SAFETY: `hwnd` comes from the live viewport, and every pointer below points
        // at a stack local that outlives the call.
        unsafe {
            strip_caption_style(hwnd);

            // Without this the client area stays opaque and the backdrop has nowhere
            // to show through.
            let margins = Margins { left: -1, top: -1, right: -1, bottom: -1 };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);

            let dark: i32 = 1;
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const i32 as *const c_void, size_of::<i32>() as u32);

            let kind: i32 = DWMSBT_TRANSIENTWINDOW;
            let result = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &kind as *const i32 as *const c_void, size_of::<i32>() as u32);
            if result == 0 {
                return Backdrop::Compositor("DWM system backdrop (acrylic)");
            }

            accent_policy(hwnd)
        }
    }

    /// An undecorated window still carries `WS_CAPTION`, so Windows paints its own
    /// caption bar and buttons into the non-client pass. They land in the extended
    /// frame under our translucent backdrop, which shows them through as a second,
    /// fainter set of buttons beside the ones this window draws — and as a white
    /// titlebar when the window is snapped to an edge.
    ///
    /// Only the caption goes: the resize border and the min/max bits stay, which is
    /// what snapping and the snap layouts require. The client area is unchanged, so
    /// nothing moves on screen.
    unsafe fn strip_caption_style(hwnd: isize) {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        if style & WS_CAPTION == 0 {
            return;
        }

        SetWindowLongPtrW(hwnd, GWL_STYLE, style & !WS_CAPTION);

        // A frame change while the window is maximized makes Windows maximize it
        // again from the monitor instead of the work area, which leaves an unpainted
        // strip below the client, over the taskbar. The style alone stops the
        // caption from being drawn, so a zoomed window is left alone and the frame
        // is only re-read while the window is in its restored state.
        if IsZoomed(hwnd) == 0 {
            SetWindowPos(hwnd, 0, 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
    }

    fn hwnd_of(frame: &Frame) -> Option<isize> {
        let handle = frame.window_handle().ok()?;
        let RawWindowHandle::Win32(win32) = handle.as_raw() else {
            return None;
        };
        Some(win32.hwnd.get())
    }

    pub fn strip_caption(frame: &Frame) {
        let Some(hwnd) = hwnd_of(frame) else {
            return;
        };

        // SAFETY: `hwnd` is the live window's handle; nothing is dereferenced.
        unsafe { strip_caption_style(hwnd) }
    }

    pub fn fit_maximized(frame: &Frame, maximized: bool) {
        if !maximized {
            return;
        }
        let Some(hwnd) = hwnd_of(frame) else {
            return;
        };

        // SAFETY: `hwnd` is the live window's handle; nothing is dereferenced.
        unsafe { pull_onto_work_area(hwnd) }
    }

    /// Keeps a maximized window on the monitor's work area.
    ///
    /// Windows gives a maximized window the size of the whole monitor while its
    /// client stays the work area, so on a display whose bottom edge has no taskbar
    /// over it, the remaining strip shows as a band of nothing along the bottom of
    /// the screen. Moving the frame onto the work area, one border thicker on each
    /// side, ends the client where the frame ends.
    unsafe fn pull_onto_work_area(hwnd: isize) {
        if IsZoomed(hwnd) == 0 {
            return;
        }

        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if monitor == 0 {
            return;
        }
        let mut info = MonitorInfo { size: size_of::<MonitorInfo>() as u32, monitor: Rect::default(), work: Rect::default(), flags: 0 };
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return;
        }

        let mut window = Rect::default();
        let mut client = Rect::default();
        if GetWindowRect(hwnd, &mut window) == 0 || GetClientRect(hwnd, &mut client) == 0 {
            return;
        }
        // The frame's resize border, taken horizontally where it is never a caption.
        let border = (window.right - window.left - (client.right - client.left)) / 2;
        let wanted = Rect { left: info.work.left - border, top: info.work.top - border, right: info.work.right + border, bottom: info.work.bottom + border };
        let settled = (window.left - wanted.left).abs() <= 1
            && (window.top - wanted.top).abs() <= 1
            && (window.right - wanted.right).abs() <= 1
            && (window.bottom - wanted.bottom).abs() <= 1;
        if settled {
            return;
        }

        SetWindowPos(hwnd, 0, wanted.left, wanted.top, wanted.right - wanted.left, wanted.bottom - wanted.top, SWP_NOZORDER | SWP_NOACTIVATE);
    }

    unsafe fn accent_policy(hwnd: isize) -> Backdrop {
        let Some(set_window_composition_attribute) = resolve_accent_fn() else {
            return Backdrop::Unavailable("no acrylic path on this build");
        };

        // 0xAABBGGRR: a dark tint at ~40% so text stays readable over the frost.
        let mut policy = AccentPolicy { state: ACCENT_ENABLE_ACRYLICBLURBEHIND, flags: 0, gradient_color: 0x66_1a_14_0d, animation_id: 0 };
        let mut data = WindowCompositionAttributeData {
            attribute: WCA_ACCENT_POLICY,
            data: &mut policy as *mut AccentPolicy as *mut c_void,
            size: size_of::<AccentPolicy>(),
        };

        if set_window_composition_attribute(hwnd, &mut data) != 0 {
            Backdrop::Compositor("DWM accent policy (acrylic, legacy path)")
        } else {
            Backdrop::Unavailable("DWM rejected the accent policy")
        }
    }

    unsafe fn resolve_accent_fn() -> Option<SetWindowCompositionAttributeFn> {
        let user32: Vec<u16> = "user32.dll\0".encode_utf16().collect();
        let module = GetModuleHandleW(user32.as_ptr());
        if module.is_null() {
            return None;
        }

        let symbol = GetProcAddress(module, c"SetWindowCompositionAttribute".as_ptr().cast());
        if symbol.is_null() {
            return None;
        }

        // SAFETY: user32.dll exports this symbol on every Windows 10/11 build; if a
        // future build removed it, the lookup above would have returned early.
        Some(std::mem::transmute::<*const c_void, SetWindowCompositionAttributeFn>(symbol))
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use eframe::Frame;

    use super::Backdrop;

    pub fn apply(_frame: &Frame) -> Backdrop {
        // TODO(phase 2): attach an NSVisualEffectView (material: .hudWindow or
        // .underWindowBackground) to the content view. The window is already created
        // transparent, so the aurora and the cards draw over it unchanged.
        Backdrop::Unavailable("macOS vibrancy not wired yet")
    }

    pub fn strip_caption(_frame: &Frame) {}

    pub fn fit_maximized(_frame: &Frame, _maximized: bool) {}
}

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use eframe::Frame;

    use super::Backdrop;

    pub fn apply(_frame: &Frame) -> Backdrop {
        // TODO(phase 2): set `_KDE_NET_WM_BLUR_BEHIND_REGION` on X11, or the
        // ext-background-effect-v1 blur capability on Wayland. Until then the window
        // is transparent and the aurora carries the look on its own.
        Backdrop::Unavailable("compositor blur not wired yet")
    }

    pub fn strip_caption(_frame: &Frame) {}

    pub fn fit_maximized(_frame: &Frame, _maximized: bool) {}
}

#[cfg(not(any(windows, unix)))]
mod imp {
    use eframe::Frame;

    use super::Backdrop;

    pub fn apply(_frame: &Frame) -> Backdrop {
        Backdrop::Unavailable("transparent window only on this platform")
    }

    pub fn strip_caption(_frame: &Frame) {}

    pub fn fit_maximized(_frame: &Frame, _maximized: bool) {}
}

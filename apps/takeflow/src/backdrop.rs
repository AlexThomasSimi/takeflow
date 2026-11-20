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
}

#[cfg(not(any(windows, unix)))]
mod imp {
    use eframe::Frame;

    use super::Backdrop;

    pub fn apply(_frame: &Frame) -> Backdrop {
        Backdrop::Unavailable("transparent window only on this platform")
    }
}

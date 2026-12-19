//! Menu-bar-app window glue (macOS): what a popover needs and GPUI does not expose.
//!
//! Voce's tray popover is a normal GPUIX window that is (1) moved under the
//! status item, (2) floated above other windows, (3) ordered out instead of
//! closed, and (4) left in a process with no Dock icon. All four are AppKit
//! calls on `NSApp`/`NSWindow`, made here directly because GPUI has no API
//! for them. Every function must run on the AppKit main thread, which is where
//! `renderer.rs` dispatches napi calls in embedded mode.

use objc::runtime::{Object, BOOL, NO, YES};
use objc::{class, msg_send, sel, sel_impl};

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct CGSize {
    width: f64,
    height: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

unsafe impl objc::Encode for CGPoint {
    fn encode() -> objc::Encoding {
        unsafe { objc::Encoding::from_str("{CGPoint=dd}") }
    }
}
unsafe impl objc::Encode for CGSize {
    fn encode() -> objc::Encoding {
        unsafe { objc::Encoding::from_str("{CGSize=dd}") }
    }
}
unsafe impl objc::Encode for CGRect {
    fn encode() -> objc::Encoding {
        unsafe { objc::Encoding::from_str("{CGRect={CGPoint=dd}{CGSize=dd}}") }
    }
}

/// Class name via NSStringFromClass.
unsafe fn ns_class_name(obj: *mut Object) -> String {
    extern "C" {
        fn NSStringFromClass(cls: *mut Object) -> *mut Object;
    }
    let cls: *mut Object = msg_send![obj, class];
    let ns = NSStringFromClass(cls);
    let utf8: *const std::os::raw::c_char = msg_send![ns, UTF8String];
    std::ffi::CStr::from_ptr(utf8).to_string_lossy().into_owned()
}

unsafe fn app_windows() -> Vec<*mut Object> {
    let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
    let windows: *mut Object = msg_send![app, windows];
    let count: usize = msg_send![windows, count];
    (0..count)
        .map(|i| msg_send![windows, objectAtIndex: i])
        .collect()
}

/// The app's content window: the first window that is not the status item's.
unsafe fn content_window() -> Option<*mut Object> {
    app_windows().into_iter().find(|w| {
        let name = ns_class_name(*w);
        !name.contains("StatusBar") && !name.contains("Popover") && !name.contains("Menu")
    })
}

unsafe fn main_screen_height() -> f64 {
    let screens: *mut Object = msg_send![class!(NSScreen), screens];
    let first: *mut Object = msg_send![screens, objectAtIndex: 0usize];
    let frame: CGRect = msg_send![first, frame];
    frame.size.height
}

/// Frame of the status item's button window as `[x, y, w, h]` in top-left screen
/// coordinates, or empty when no status item exists.
pub fn status_item_frame() -> Vec<f64> {
    unsafe {
        for w in app_windows() {
            if ns_class_name(w).contains("StatusBarWindow") {
                let f: CGRect = msg_send![w, frame];
                let top = main_screen_height() - (f.origin.y + f.size.height);
                return vec![f.origin.x, top, f.size.width, f.size.height];
            }
        }
        vec![]
    }
}

/// Move the content window so its top-left corner sits at `(x, y)` (top-left coords).
pub fn set_window_origin(x: f64, y: f64) {
    unsafe {
        if let Some(w) = content_window() {
            let point = CGPoint { x, y: main_screen_height() - y };
            let _: () = msg_send![w, setFrameTopLeftPoint: point];
        }
    }
}

/// Order the window out of the screen without closing it.
pub fn hide_window() {
    unsafe {
        if let Some(w) = content_window() {
            let nil: *mut Object = std::ptr::null_mut();
            let _: () = msg_send![w, orderOut: nil];
        }
    }
}

pub fn is_window_visible() -> bool {
    unsafe {
        content_window()
            .map(|w| {
                let v: BOOL = msg_send![w, isVisible];
                v == YES
            })
            .unwrap_or(false)
    }
}

pub fn is_window_key() -> bool {
    unsafe {
        content_window()
            .map(|w| {
                let v: BOOL = msg_send![w, isKeyWindow];
                v == YES
            })
            .unwrap_or(false)
    }
}

/// `true`: pop-up-menu window level (above normal windows, below the status bar).
pub fn set_window_floating(floating: bool) {
    unsafe {
        if let Some(w) = content_window() {
            // NSNormalWindowLevel = 0, NSPopUpMenuWindowLevel = 101
            let level: i64 = if floating { 101 } else { 0 };
            let _: () = msg_send![w, setLevel: level];
            // Join every space so the popover opens on the active desktop.
            let behavior: u64 = if floating { 1 << 0 | 1 << 8 } else { 0 };
            let _: () = msg_send![w, setCollectionBehavior: behavior];
        }
    }
}

/// Hide the Dock icon and menu bar of the app (`NSApplicationActivationPolicyAccessory`).
pub fn set_accessory_app(accessory: bool) {
    unsafe {
        let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
        let policy: i64 = if accessory { 1 } else { 0 };
        let ok: BOOL = msg_send![app, setActivationPolicy: policy];
        let _ = (ok, NO);
    }
}

/// Fire the status item button's action, as a physical click would. Returns
/// whether a button was found. Used by automation, which cannot post real
/// mouse events without the Accessibility permission.
pub fn perform_tray_click() -> bool {
    unsafe fn find_button(view: *mut Object, depth: u32) -> Option<*mut Object> {
        if view.is_null() || depth > 4 {
            return None;
        }
        if ns_class_name(view).contains("StatusBarButton") {
            return Some(view);
        }
        let subs: *mut Object = msg_send![view, subviews];
        let count: usize = msg_send![subs, count];
        for i in 0..count {
            let sv: *mut Object = msg_send![subs, objectAtIndex: i];
            if let Some(b) = find_button(sv, depth + 1) {
                return Some(b);
            }
        }
        None
    }
    unsafe {
        for w in app_windows() {
            if ns_class_name(w).contains("StatusBarWindow") {
                let cv: *mut Object = msg_send![w, contentView];
                if let Some(b) = find_button(cv, 0) {
                    let nil: *mut Object = std::ptr::null_mut();
                    let _: () = msg_send![b, performClick: nil];
                    return true;
                }
            }
        }
        false
    }
}

/// Whether this app is the active application (macOS only).
pub fn is_app_active() -> bool {
    unsafe {
        let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
        let v: BOOL = msg_send![app, isActive];
        v == YES
    }
}

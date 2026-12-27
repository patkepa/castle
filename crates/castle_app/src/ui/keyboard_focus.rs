use gpui::{App, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ffi::c_void;

unsafe extern "C" {
    fn castle_keyboard_focus_start(view: *mut c_void) -> *mut c_void;
    fn castle_keyboard_focus_stop(monitor: *mut c_void);
}

struct Monitor(*mut c_void);

impl Drop for Monitor {
    fn drop(&mut self) {
        // The window owns this monitor and releases it once on the main thread.
        unsafe { castle_keyboard_focus_stop(self.0) }
    }
}

pub(super) fn install(window: &mut Window, cx: &mut App) {
    window.use_keyed_state("keyboard-focus", cx, |window, _| {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
            return None;
        };
        // AppKit runs on the render thread. The monitor holds the view weakly.
        Some(Monitor(unsafe {
            castle_keyboard_focus_start(raw.ns_view.as_ptr())
        }))
    });
}

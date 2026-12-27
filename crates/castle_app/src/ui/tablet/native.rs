//! Window-scoped UIKit input for the iPad shell.
use crate::ui::{CastleApp, top_bar::TOP_BAR_HEIGHT};
use gpui::{AsyncApp, Context, TouchPhase, WeakEntity, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ffi::c_void;

struct Monitor {
    native: *mut c_void,
    owner: WeakEntity<CastleApp>,
    app: AsyncApp,
}

unsafe extern "C" {
    fn castle_app_swipe_start(
        view: *mut c_void,
        bar_height: f64,
        context: *mut c_void,
        swipe: unsafe extern "C" fn(*mut c_void, i32, f64, f64) -> f64,
    ) -> *mut c_void;
    fn castle_app_swipe_stop(monitor: *mut c_void);
}

impl Drop for Monitor {
    fn drop(&mut self) {
        // Detach the recognizer before its callback context goes away.
        unsafe { castle_app_swipe_stop(self.native) }
    }
}

unsafe extern "C" fn swipe(context: *mut c_void, phase: i32, dx: f64, velocity: f64) -> f64 {
    // UIKit calls on the main thread while the window owns the boxed monitor.
    let monitor = unsafe { &mut *context.cast::<Monitor>() };
    monitor
        .owner
        .update_in(&mut monitor.app, |app, window, cx| {
            let phase = match phase {
                0 => return if app.can_swipe_apps() { 1. } else { 0. },
                1 => TouchPhase::Started,
                2 => TouchPhase::Moved,
                3 => TouchPhase::Ended,
                _ => TouchPhase::Cancelled,
            };
            app.swipe_workspace(phase, dx as f32, velocity as f32, window, cx) as f64
        })
        .unwrap_or_default()
}

pub(in crate::ui) fn listen(window: &mut Window, cx: &mut Context<CastleApp>) {
    let owner = cx.weak_entity();
    window.use_keyed_state("tablet-app-swipe", cx, move |window, cx| {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::UiKit(raw) = handle.as_raw() else {
            return None;
        };
        let mut monitor = Box::new(Monitor {
            native: std::ptr::null_mut(),
            owner,
            app: cx.to_async(),
        });
        monitor.native = unsafe {
            castle_app_swipe_start(
                raw.ui_view.as_ptr(),
                TOP_BAR_HEIGHT.into(),
                (&mut *monitor as *mut Monitor).cast(),
                swipe,
            )
        };
        Some(monitor)
    });
}

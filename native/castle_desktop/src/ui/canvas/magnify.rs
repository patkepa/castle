//! Native pinch gestures on Apple's GPUI backends.
use super::CastleApp;
use gpui::{App, WeakEntity, Window, point, px};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ffi::c_void;

type Magnify = Box<dyn FnMut(f64, f64, f64, bool, bool) -> bool>;
type Callback = unsafe extern "C" fn(*mut c_void, f64, f64, f64, bool, bool) -> bool;
unsafe extern "C" {
    fn castle_canvas_magnify_start(
        view: *mut c_void,
        context: *mut c_void,
        callback: Callback,
    ) -> *mut c_void;
    fn castle_canvas_magnify_stop(monitor: *mut c_void);
}

struct Monitor {
    native: *mut c_void,
    _callback: Box<Magnify>,
}

impl Drop for Monitor {
    fn drop(&mut self) {
        // Remove the main-thread gesture handler before freeing the closure.
        unsafe { castle_canvas_magnify_stop(self.native) };
    }
}
unsafe extern "C" fn magnify(
    context: *mut c_void,
    x: f64,
    y: f64,
    delta: f64,
    began: bool,
    ended: bool,
) -> bool {
    unsafe { (&mut *context.cast::<Magnify>())(x, y, delta, began, ended) }
}

pub(super) fn listen(view: WeakEntity<CastleApp>, window: &mut Window, cx: &mut App) {
    window.use_keyed_state("canvas-magnify", cx, move |window, cx| {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let native_view = match handle.as_raw() {
            #[cfg(target_os = "macos")]
            RawWindowHandle::AppKit(raw) => raw.ns_view.as_ptr(),
            #[cfg(target_os = "ios")]
            RawWindowHandle::UiKit(raw) => raw.ui_view.as_ptr(),
            _ => return None,
        };
        let mut app = cx.to_async();
        let mut anchor = None;
        let callback: Magnify = Box::new(move |x, y, delta, began, ended| {
            view.update(&mut app, |this, cx| {
                let Some(active) = &mut this.canvas.active else {
                    return false;
                };
                let point = point(px(x as f32), px(y as f32));
                if this.route != crate::route::Route::Canvas
                    || !active.scroll.bounds().contains(&point)
                {
                    anchor = None;
                    return false;
                }
                if began || anchor.is_none() {
                    anchor = Some(point);
                }
                let changed = active.zoom_canvas(anchor, active.viewport.zoom * (1. + delta));
                if ended {
                    anchor = None;
                }
                if changed {
                    cx.notify();
                }
                true
            })
            .unwrap_or(false)
        });
        let mut callback = Box::new(callback);
        let native = unsafe {
            castle_canvas_magnify_start(
                native_view,
                (&mut *callback as *mut Magnify).cast(),
                magnify,
            )
        };
        Some(Monitor {
            native,
            _callback: callback,
        })
    });
}

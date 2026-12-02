//! Native pinch gestures on Apple's GPUI backends, for the Canvas and the
//! People graph.
use super::CastleApp;
use crate::route::Route;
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

pub(in crate::ui) fn listen(view: WeakEntity<CastleApp>, window: &mut Window, cx: &mut App) {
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
                let point = point(px(x as f32), px(y as f32));
                let handled = match this.route {
                    Route::Canvas => {
                        let Some(active) = &mut this.canvas.active else {
                            return false;
                        };
                        if !active.scroll.bounds().contains(&point) {
                            anchor = None;
                            return false;
                        }
                        if began || anchor.is_none() {
                            anchor = Some(point);
                        }
                        if active.zoom_canvas(anchor, active.viewport.zoom * (1. + delta)) {
                            cx.notify();
                        }
                        true
                    }
                    Route::RelationshipGraph => {
                        let Some(bounds) = this.people_graph_bounds() else {
                            anchor = None;
                            return false;
                        };
                        if !bounds.contains(&point) {
                            anchor = None;
                            return false;
                        }
                        if began || anchor.is_none() {
                            anchor = Some(point);
                        }
                        if delta != 0. {
                            let origin = anchor.unwrap_or(point) - bounds.origin;
                            this.zoom_people_graph_at(1. + delta as f32, origin, cx);
                        }
                        true
                    }
                    _ => false,
                };
                if ended || !handled {
                    anchor = None;
                }
                handled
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

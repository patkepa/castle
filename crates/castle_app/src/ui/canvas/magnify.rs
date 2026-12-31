//! Native pinch gestures for Canvas, People and Calendar. Canvas and People
//! also pan freely in any direction alongside a pinch on iPhone and iPad.
use super::CastleApp;
use crate::route::Route;
#[cfg(target_os = "ios")]
use crate::ui::surface_touch::PanKind;
use gpui::{App, WeakEntity, Window, point, px};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ffi::c_void;

type Magnify = Box<dyn FnMut(f64, f64, f64, bool, bool) -> bool>;
type MagnifyCallback = unsafe extern "C" fn(*mut c_void, f64, f64, f64, bool, bool) -> bool;
/// A pan step: where the fingers are, how far they moved (or, on release,
/// how fast), and the phase: 0 asks whether the pan may begin, 1 moves,
/// 2 releases, 3 cancels.
#[cfg(target_os = "ios")]
type Pan = Box<dyn FnMut(f64, f64, f64, f64, usize, i32) -> bool>;
#[cfg(target_os = "ios")]
type PanCallback = unsafe extern "C" fn(*mut c_void, f64, f64, f64, f64, usize, i32) -> bool;

#[cfg(target_os = "ios")]
const PAN_BEGIN: i32 = 0;
#[cfg(target_os = "ios")]
const PAN_MOVE: i32 = 1;
#[cfg(target_os = "ios")]
const PAN_RELEASE: i32 = 2;

unsafe extern "C" {
    #[cfg(target_os = "macos")]
    fn castle_canvas_magnify_start(
        view: *mut c_void,
        context: *mut c_void,
        magnify: MagnifyCallback,
    ) -> *mut c_void;
    #[cfg(target_os = "ios")]
    fn castle_canvas_magnify_start(
        view: *mut c_void,
        context: *mut c_void,
        magnify: MagnifyCallback,
        pan: Option<PanCallback>,
    ) -> *mut c_void;
    fn castle_canvas_magnify_stop(monitor: *mut c_void);
}

struct Handlers {
    magnify: Magnify,
    #[cfg(target_os = "ios")]
    pan: Option<Pan>,
}

struct Monitor {
    native: *mut c_void,
    _handlers: Box<Handlers>,
}

impl Drop for Monitor {
    fn drop(&mut self) {
        // Remove the main-thread gesture handlers before freeing the closures.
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
    unsafe { ((*context.cast::<Handlers>()).magnify)(x, y, delta, began, ended) }
}

#[cfg(target_os = "ios")]
unsafe extern "C" fn pan(
    context: *mut c_void,
    x: f64,
    y: f64,
    dx: f64,
    dy: f64,
    fingers: usize,
    phase: i32,
) -> bool {
    unsafe { &mut (*context.cast::<Handlers>()).pan }
        .as_mut()
        .is_some_and(|pan| pan(x, y, dx, dy, fingers, phase))
}

fn monitor(window: &Window, handlers: Handlers) -> Option<Monitor> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let native_view = match handle.as_raw() {
        #[cfg(target_os = "macos")]
        RawWindowHandle::AppKit(raw) => raw.ns_view.as_ptr(),
        #[cfg(target_os = "ios")]
        RawWindowHandle::UiKit(raw) => raw.ui_view.as_ptr(),
        _ => return None,
    };
    let mut handlers = Box::new(handlers);
    let context = (&mut *handlers as *mut Handlers).cast();
    #[cfg(target_os = "macos")]
    let native = unsafe { castle_canvas_magnify_start(native_view, context, magnify) };
    #[cfg(target_os = "ios")]
    let native = unsafe {
        let pan = handlers.pan.as_ref().map(|_| pan as PanCallback);
        castle_canvas_magnify_start(native_view, context, magnify, pan)
    };
    Some(Monitor {
        native,
        _handlers: handlers,
    })
}

/// Forward UIKit pinches as the same events GPUI supplies on Mac. Leave
/// single-finger scrolling and holds to the existing GPUI handlers.
#[cfg(target_os = "ios")]
pub(in crate::ui) fn listen_pinch(window: &mut Window, cx: &mut App) {
    use gpui::{PinchEvent, PlatformInput, TouchPhase};

    window.use_keyed_state("pinch", cx, |window, cx| {
        let mut app = window.to_async(cx);
        let magnify: Magnify = Box::new(move |x, y, delta, began, ended| {
            let event = PinchEvent {
                position: point(px(x as f32), px(y as f32)),
                delta: delta as f32,
                phase: if began {
                    TouchPhase::Started
                } else if ended {
                    TouchPhase::Ended
                } else {
                    TouchPhase::Moved
                },
                ..Default::default()
            };
            app.update(|window, cx| {
                window
                    .dispatch_event(PlatformInput::Pinch(event), cx)
                    .default_prevented
            })
            .unwrap_or(false)
        });
        monitor(window, Handlers { magnify, pan: None })
    });
}

pub(in crate::ui) fn listen(view: WeakEntity<CastleApp>, window: &mut Window, cx: &mut App) {
    window.use_keyed_state("canvas-magnify", cx, move |window, cx| {
        let mut app = cx.to_async();
        let pinch_view = view.clone();
        // A pinch that began on a surface follows the fingers until it ends,
        // even if they stray off it.
        let mut pinching = false;
        let on_magnify: Magnify = Box::new(move |x, y, delta, began, ended| {
            pinch_view
                .update(&mut app, |this, cx| {
                    let point = point(px(x as f32), px(y as f32)) / crate::ui::zoom::factor(cx);
                    let handled = match this.route {
                        Route::Canvas => this.pinch_canvas(point, delta, began, ended, cx),
                        Route::RelationshipGraph => {
                            if let Some(map) = this.people_map_surface() {
                                if (began || !pinching) && !map.read(cx).contains(point) {
                                    pinching = false;
                                    return false;
                                }
                                if delta != 0. {
                                    map.update(cx, |map, cx| map.magnify(point, delta, cx));
                                }
                                pinching = !ended;
                                return true;
                            }
                            let Some(bounds) = this.people_graph_bounds() else {
                                pinching = false;
                                return false;
                            };
                            if (began || !pinching) && !bounds.contains(&point) {
                                pinching = false;
                                return false;
                            }
                            if delta != 0. {
                                this.zoom_people_graph_at(
                                    1. + delta as f32,
                                    point - bounds.origin,
                                    cx,
                                );
                            }
                            true
                        }
                        _ => false,
                    };
                    pinching = handled && !ended;
                    handled
                })
                .unwrap_or(false)
        });
        #[cfg(target_os = "ios")]
        let on_pan: Pan = {
            let mut app = cx.to_async();
            let mut gesture = None;
            Box::new(move |x, y, dx, dy, fingers, phase| {
                view.update(&mut app, |this, cx| {
                    let position = point(px(x as f32), px(y as f32));
                    let delta = point(px(dx as f32), px(dy as f32));
                    let multiple_fingers = fingers > 1;
                    if phase == PAN_BEGIN {
                        let kind = match this.route {
                            Route::Canvas => this.begin_canvas_pan(position, multiple_fingers, cx),
                            Route::RelationshipGraph => {
                                if let Some(map) = this.people_map_surface() {
                                    map.read(cx).contains(position).then_some(PanKind::Map)
                                } else {
                                    this.begin_people_graph_pan(position, multiple_fingers)
                                }
                            }
                            _ => None,
                        };
                        gesture = kind.map(|kind| (this.route.clone(), kind));
                        return gesture.is_some();
                    }

                    let Some((route, kind)) = gesture.take() else {
                        return false;
                    };
                    let same_route = route == this.route;
                    let moving = phase == PAN_MOVE && same_route;
                    if kind == PanKind::Map {
                        if moving && let Some(map) = this.people_map_surface() {
                            map.update(cx, |map, cx| map.pan_by(delta, cx));
                            gesture = Some((route, kind));
                        }
                        return true;
                    }
                    if kind == PanKind::Widget {
                        if moving && let Some(active) = &this.canvas.active {
                            active.widget_pan(delta, cx);
                            gesture = Some((route, kind));
                        }
                        return true;
                    }
                    if kind == PanKind::Object {
                        match route {
                            Route::Canvas if moving && !multiple_fingers => {
                                this.move_canvas_drag(position, false, cx);
                            }
                            Route::Canvas if phase == PAN_RELEASE && same_route => {
                                this.finish_canvas_drag(cx);
                            }
                            Route::Canvas => this.cancel_canvas_drag(cx),
                            Route::RelationshipGraph if moving && !multiple_fingers => {
                                this.move_people_graph_node(position, cx);
                            }
                            Route::RelationshipGraph => this.finish_people_graph_node(cx),
                            _ => {}
                        }
                        if moving {
                            let next = if multiple_fingers {
                                PanKind::Surface
                            } else {
                                PanKind::Object
                            };
                            gesture = Some((route, next));
                        }
                        return true;
                    }
                    if !same_route {
                        return false;
                    }

                    if moving {
                        gesture = Some((route.clone(), kind));
                    }
                    match route {
                        Route::Canvas => {
                            let Some(active) = &mut this.canvas.active else {
                                return false;
                            };
                            // UIKit recognizes a pan alongside a pinch. A map
                            // pinch must not drag or fling the board beneath it.
                            if active.map_zoom.pinching_map() {
                                gesture = None;
                                return true;
                            }
                            match phase {
                                PAN_MOVE => {
                                    active.pan_canvas(delta);
                                    cx.notify();
                                    true
                                }
                                PAN_RELEASE => {
                                    active.touch.release((dx as f32, dy as f32));
                                    cx.notify();
                                    true
                                }
                                _ => true,
                            }
                        }
                        Route::RelationshipGraph => match phase {
                            PAN_MOVE => {
                                this.pan_people_graph(delta, cx);
                                true
                            }
                            PAN_RELEASE => {
                                this.fling_people_graph((dx as f32, dy as f32), cx);
                                true
                            }
                            _ => true,
                        },
                        _ => false,
                    }
                })
                .unwrap_or(false)
            })
        };
        monitor(
            window,
            Handlers {
                magnify: on_magnify,
                #[cfg(target_os = "ios")]
                pan: Some(on_pan),
            },
        )
    });
}

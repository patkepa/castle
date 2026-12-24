use super::{CastleApp, MapPan, Rect};
use gpui::{
    App, Context, DispatchPhase, HitboxBehavior, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, TouchDragEvent, TouchPhase, canvas, prelude::*,
};

/// The dialog can be narrower than the requested preview. Use its actual
/// layout and keep following the pointer after it crosses the preview edge.
pub(super) fn input(rect: Rect, cx: &Context<CastleApp>) -> impl IntoElement + use<> {
    let owner = cx.weak_entity();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, _| {
            let pan = move |phase: TouchPhase, position: Point<Pixels>, cx: &mut App| {
                let _ = owner.update(cx, |this, cx| {
                    let Some(picker) = this.picker() else { return };
                    let Some(place) = &mut picker.selected else {
                        return;
                    };
                    if phase == TouchPhase::Started {
                        picker.drag = Some((position, MapPan::new(place, rect, bounds.size)));
                    } else if let Some((origin, drag)) = &mut picker.drag {
                        drag.update(position - *origin);
                        if phase == TouchPhase::Ended
                            && let Some(point) = drag.point
                        {
                            place.move_pin(point);
                        }
                        if phase != TouchPhase::Moved {
                            picker.drag = None;
                        }
                    } else {
                        return;
                    }
                    cx.notify();
                });
            };
            let start = pan.clone();
            let mouse = hitbox.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble
                    && event.button == MouseButton::Left
                    && mouse.is_hovered(window)
                {
                    start(TouchPhase::Started, event.position, cx);
                    cx.stop_propagation();
                }
            });
            let update = pan.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    let held = event.pressed_button == Some(MouseButton::Left);
                    update(
                        if held {
                            TouchPhase::Moved
                        } else {
                            TouchPhase::Cancelled
                        },
                        event.position,
                        cx,
                    );
                }
            });
            let finish = pan.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    finish(TouchPhase::Ended, event.position, cx);
                }
            });
            window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && bounds.contains(&event.start_position) {
                    if event.phase == TouchPhase::Started {
                        if !hitbox.is_hovered_at(event.start_position, window) {
                            return;
                        }
                        window.prevent_default();
                    }
                    pan(event.phase, event.position, cx);
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

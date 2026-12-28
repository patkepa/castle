//! Let GPUI distinguish a hold from a tap or scroll before starting a pointer drag.
use super::CastleApp;
use gpui::{
    Context, HitboxBehavior, IntoElement, LongPressEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PlatformInput, TouchPhase, canvas, point, prelude::*, px,
};

#[derive(Clone, Copy)]
pub(in crate::ui) enum Target {
    Task,
    Calendar,
}

pub(in crate::ui) fn target(cx: &Context<CastleApp>, target: Target) -> impl IntoElement {
    let app = cx.entity();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hit, window, _| {
            window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                if !phase.bubble()
                    || event.phase != TouchPhase::Started
                    || !hit.is_hovered(window)
                    || cx.has_active_drag()
                {
                    return;
                }
                window.capture_long_press(&app);
                window.prevent_default();
                cx.stop_propagation();
                let position = event.start_position;
                // Dispatch after GPUI restores the listeners for this frame.
                window.defer(cx, move |window, cx| {
                    window.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            position,
                            button: MouseButton::Left,
                            click_count: 1,
                            ..Default::default()
                        }),
                        cx,
                    );
                    if matches!(target, Target::Task) {
                        // Cross GPUI's two-pixel drag threshold to lift the task immediately.
                        window.dispatch_event(drag(position + point(px(0.), px(3.))), cx);
                    }
                });
            });
        },
    )
    .absolute()
    .inset_0()
}

fn drag(position: gpui::Point<gpui::Pixels>) -> PlatformInput {
    PlatformInput::MouseMove(MouseMoveEvent {
        position,
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    })
}

// A lifted card is replaced by a placeholder, so the shell owns the rest of the gesture.
pub(in crate::ui) fn continuation(cx: &Context<CastleApp>) -> impl IntoElement {
    let app = cx.entity();
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                if !phase.capture()
                    || event.phase == TouchPhase::Started
                    || !window.has_long_press_capture(&app)
                {
                    return;
                }
                cx.stop_propagation();
                let phase = event.phase;
                let position = event.position;
                window.defer(cx, move |window, cx| {
                    if phase == TouchPhase::Moved {
                        window.dispatch_event(drag(position), cx);
                        return;
                    }
                    let position = if phase == TouchPhase::Cancelled {
                        cx.stop_active_drag(window);
                        // Release outside every target to clear pending clicks and calendar drafts.
                        point(px(-1.), px(-1.))
                    } else {
                        position
                    };
                    window.dispatch_event(
                        PlatformInput::MouseUp(MouseUpEvent {
                            position,
                            button: MouseButton::Left,
                            click_count: 1,
                            ..Default::default()
                        }),
                        cx,
                    );
                });
            });
        },
    )
    .absolute()
}

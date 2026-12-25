//! Takes the pointer from a page while it is drawn on.
use gpui::{
    App, CursorStyle, HitboxBehavior, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Styled, TouchDragEvent, TouchPhase, Window, canvas,
};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum Pointer {
    Down,
    Move,
    /// Also reported when nothing is pressed.
    Up,
    /// The system took the touch away.
    Cancel,
}

/// Covers the page. Presses draw, and scrolling reaches the page beneath.
/// `act` returns whether the page took the pointer.
pub(in crate::ui) fn surface(
    act: impl Fn(Pointer, Point<Pixels>, &mut Window, &mut App) -> bool + 'static,
) -> impl IntoElement {
    let act = Rc::new(act);
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::BlockMouseExceptScroll),
        move |_, hitbox, window, _| {
            window.set_cursor_style(CursorStyle::Crosshair, &hitbox);
            let touch = act.clone();
            let page = hitbox.clone();
            // Take the touch before the page beneath scrolls with it.
            window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                if !phase.capture() {
                    return;
                }
                let (pointer, at) = match event.phase {
                    TouchPhase::Started if !page.should_handle_scroll(window) => return,
                    TouchPhase::Started => (Pointer::Down, event.start_position),
                    TouchPhase::Moved => (Pointer::Move, event.position),
                    TouchPhase::Ended => (Pointer::Up, event.position),
                    _ => (Pointer::Cancel, event.position),
                };
                if touch(pointer, at, window, cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
            let press = act.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase.bubble() && event.button == MouseButton::Left && hitbox.is_hovered(window)
                {
                    press(Pointer::Down, event.position, window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
            let drag = act.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase.capture() {
                    let pointer = if event.pressed_button == Some(MouseButton::Left) {
                        Pointer::Move
                    } else {
                        Pointer::Up
                    };
                    drag(pointer, event.position, window, cx);
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase.capture() && event.button == MouseButton::Left {
                    act(Pointer::Up, event.position, window, cx);
                }
            });
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

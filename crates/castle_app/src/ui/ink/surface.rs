//! Takes the pointer from a page while it is drawn on.
use super::{Action, Nib, Tool, Tools, pencil};
use crate::ui::text_input::{Redo, Undo};
use gpui::{
    App, CursorStyle, Div, FocusHandle, HitboxBehavior, InteractiveElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point,
    Styled, TouchDragEvent, TouchPhase, Window, canvas, div,
};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum Pointer {
    Down(Option<Nib>),
    Move(Option<Nib>),
    #[cfg(any(target_os = "ios", test))]
    Correct(Nib),
    /// Also reported when nothing is pressed.
    Up,
    /// The system took the touch away.
    Cancel,
}

/// Takes the drawing keys of a page that is drawn on. `step` undoes a stroke,
/// or with `true` does it again.
pub(in crate::ui) fn keys(
    page: Div,
    focus: &FocusHandle,
    choose: impl Fn(Tool, &mut Window, &mut App) + 'static,
    step: impl Fn(bool, &mut App) + 'static,
) -> Div {
    let step = Rc::new(step);
    let again = step.clone();
    page.track_focus(focus)
        .key_context("CastleInk")
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if !event.keystroke.modifiers.modified()
                && let Some(tool) = Tool::shortcut(&event.keystroke.key)
            {
                choose(tool, window, cx);
                cx.stop_propagation();
            }
        })
        .on_action(move |_: &Undo, _, cx| step(false, cx))
        .on_action(move |_: &Redo, _, cx| again(true, cx))
}

/// Covers the page. Presses draw, and scrolling reaches the page beneath.
/// `act` returns whether the page took the pointer.
pub(in crate::ui) fn surface(
    tools: &Tools,
    focus: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
    act: impl Fn(Pointer, Point<Pixels>, &mut Window, &mut App) -> bool + 'static,
    choose: impl Fn(Action, &mut Window, &mut App) + 'static,
) -> Div {
    let act = Rc::new(act);
    let draw = act.clone();
    let pencil = pencil::overlay(
        tools,
        focus,
        window,
        cx,
        move |pointer, at, window, cx| draw(pointer, at, window, cx),
        choose,
    );
    let input = canvas(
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
                    TouchPhase::Started if pencil::only() => {
                        // Let GPUI scroll, without giving a drag to the editor.
                        cx.stop_propagation();
                        return;
                    }
                    TouchPhase::Started => (Pointer::Down(None), event.start_position),
                    TouchPhase::Moved => (Pointer::Move(None), event.position),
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
                    if !pencil::finger_tap(window) {
                        press(Pointer::Down(None), event.position, window, cx);
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
            let drag = act.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase.capture() {
                    let pointer = if event.pressed_button == Some(MouseButton::Left) {
                        Pointer::Move(None)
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
    .size_full();
    div().absolute().inset_0().child(input).children(pencil)
}

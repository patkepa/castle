//! A window-local cursor. Never warp the Mac's pointer or post system events.
use gpui::{
    Context, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    PlatformInput, Point, ScrollDelta, ScrollEvent, Window, deferred, div, point, prelude::*, px,
    rgb,
};

use super::CastleApp;
use crate::theme::{ACCENT, TEXT};

impl CastleApp {
    fn visible_cursor(&self, window: &Window) -> Option<Point<Pixels>> {
        self.controller.cursor.filter(|&position| {
            window.is_window_active()
                && !window.last_input_was_keyboard()
                && window.mouse_position() == position
        })
    }

    pub(in crate::ui) fn controller_cursor(
        &self,
        window: &Window,
    ) -> Option<impl IntoElement + use<>> {
        let position = self.visible_cursor(window)?;
        Some(
            deferred(
                div()
                    .debug_selector(|| "controller-cursor".into())
                    .absolute()
                    .left(position.x - px(7.))
                    .top(position.y - px(7.))
                    .size(px(14.))
                    .rounded_full()
                    .border_2()
                    .border_color(rgb(TEXT))
                    .bg(rgb(ACCENT))
                    .shadow_md(),
            )
            .with_priority(110),
        )
    }

    pub(super) fn controller_pointer(
        &mut self,
        dx: f32,
        dy: f32,
        click: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let size = window.viewport_size();
        let mouse = window.mouse_position();
        let start = if mouse.x > px(0.)
            && mouse.x < size.width
            && mouse.y > px(0.)
            && mouse.y < size.height
        {
            mouse
        } else {
            point(size.width / 2., size.height / 2.)
        };
        let position = point(
            (start.x + px(dx)).clamp(px(1.), (size.width - px(1.)).max(px(1.))),
            (start.y + px(dy)).clamp(px(1.), (size.height - px(1.)).max(px(1.))),
        );
        self.controller.cursor = Some(position);
        cx.notify();
        // Event handlers can update CastleApp again. Release our entity borrow first.
        window.defer(cx, move |window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    ..Default::default()
                }),
                cx,
            );
            if click {
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
            }
        });
    }

    pub(super) fn scroll_at_cursor(
        &self,
        distance: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(position) = self.visible_cursor(window) else {
            return false;
        };
        window.defer(cx, move |window, cx| {
            window.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position,
                    delta: ScrollDelta::Pixels(point(px(0.), px(-distance))),
                    ..Default::default()
                }),
                cx,
            );
        });
        true
    }
}

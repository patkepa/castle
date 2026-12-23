//! The board owns the frame and handles. The element supplies only the body.
use super::{
    CastleApp, OpenCanvas,
    edge_path::Side,
    edges::canvas_color,
    geometry::{Handle, display},
};
use crate::theme::*;
use castle_runtime::{CanvasNode, CanvasNodeKind};
use gpui::{
    AnyElement, ClickEvent, Context, Div, MouseButton, MouseDownEvent, SharedString, Stateful,
    Window, div, prelude::*, px, rgb,
};
impl CastleApp {
    pub(super) fn card_frame(
        &self,
        active: &OpenCanvas,
        node: &CanvasNode,
        connect_target: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let rect = active.rect_for(node);
        let viewport = active.viewport;
        let position = viewport.position(rect.x, rect.y);
        let selected = active.selected.contains(&node.id);
        let accent = node
            .text("color")
            .map(|value| canvas_color(Some(value), MUTED));
        let scale = |size: f64| px(display(size * viewport.zoom));
        let id = node.id.clone();
        let drag_id = id.clone();

        let group = node.kind == CanvasNodeKind::Group;
        let web = node.kind == CanvasNodeKind::Link;

        div()
            .id(SharedString::from(format!("canvas-item-{id}")))
            .tab_index(0)
            .group("canvas-card")
            .absolute()
            .left(position.x)
            .top(position.y)
            .w(px(display(rect.width as f64 * viewport.zoom)))
            .h(px(display(rect.height as f64 * viewport.zoom)))
            .overflow_hidden()
            .flex()
            .flex_col()
            .border(scale(if !web && (selected || connect_target) {
                2.
            } else {
                1.
            }))
            .border_color(if selected || connect_target {
                rgb(ACCENT_HOVER)
            } else if let Some(color) = accent {
                gpui::rgba(color << 8 | if group { 122 } else { 158 })
            } else {
                gpui::rgba(0xffffff2e)
            })
            .rounded(scale(1.))
            .bg(if group {
                accent.map_or(gpui::rgba(0xffffff06), |c| gpui::rgba(c << 8 | 31))
            } else {
                let base = rgb(0x1e1e1e);
                accent.map_or(base, |c| base.blend(gpui::rgba(c << 8 | 31)))
            })
            .when(active.tool.is_some(), |card| card.cursor_crosshair())
            .when(active.tool.is_none(), |card| {
                card.cursor_pointer()
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        if (event.click_count() == 2 || event.is_keyboard())
                            && this
                                .canvas
                                .active
                                .as_ref()
                                .is_some_and(|active| !active.connection.picking())
                        {
                            this.activate_canvas_card(&id, window, cx);
                        } else if this
                            .canvas
                            .active
                            .as_ref()
                            .is_some_and(|a| a.connection.picking())
                        {
                            this.click_canvas_node(&id, cx);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            if this.canvas.active.as_ref().is_some_and(|a| a.space_pan) {
                                return;
                            }
                            if let Some(active) = &this.canvas.active {
                                if active.inline_text && active.selected.contains(&drag_id) {
                                    cx.stop_propagation();
                                    return;
                                }
                                active.focus.focus(window, cx);
                                if matches!(
                                    active.gesture,
                                    Some(super::gestures::SurfaceGesture::Pan {
                                        from_image: true,
                                        ..
                                    })
                                ) {
                                    this.select_canvas_node(&drag_id, cx);
                                    cx.stop_propagation();
                                    return;
                                }
                            }
                            if event.modifiers.shift {
                                this.toggle_canvas_selection(&drag_id, cx);
                            } else {
                                this.begin_canvas_drag(&drag_id, event.position, None, cx);
                            }
                            cx.stop_propagation();
                        }),
                    )
            })
    }

    pub(super) fn finish_frame(
        card: Stateful<Div>,
        active: &OpenCanvas,
        node: &CanvasNode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let interacting = active.live.as_ref().is_some_and(|v| v.id == node.id);
        let group = node.kind == CanvasNodeKind::Group;
        let viewport = active.viewport;
        let selected = active.selected.contains(&node.id);
        let card = card
            .when(
                !group && active.tool.is_none() && !active.inline_text,
                |card| {
                    card.children(
                        [Side::Left, Side::Right, Side::Top, Side::Bottom].map(|side| {
                            let source = super::connections::Source {
                                id: node.id.clone(),
                                side,
                            };
                            let hit_size = px((22. * viewport.zoom as f32).clamp(8., 22.));
                            let dot = div()
                                .id(SharedString::from(format!("port-{}", side.name())))
                                .debug_selector(move || {
                                    format!(
                                        "canvas-{}-port-{}",
                                        if selected { "selected" } else { "hover" },
                                        side.name()
                                    )
                                })
                                .absolute()
                                .size(hit_size)
                                .opacity(0.)
                                .hover(|port| port.opacity(1.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .size(px((8. * viewport.zoom as f32).clamp(4., 12.)))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(rgb(TEXT))
                                        .bg(rgb(ACCENT_HOVER)),
                                )
                                .cursor_crosshair();
                            let dot = match side {
                                Side::Left => {
                                    dot.left_0().top(gpui::relative(0.50)).mt(-hit_size / 2.)
                                }
                                Side::Right => {
                                    dot.right_0().top(gpui::relative(0.50)).mt(-hit_size / 2.)
                                }
                                Side::Top => {
                                    dot.top_0().left(gpui::relative(0.50)).ml(-hit_size / 2.)
                                }
                                Side::Bottom => {
                                    dot.bottom_0().left(gpui::relative(0.50)).ml(-hit_size / 2.)
                                }
                            };
                            dot.on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.begin_wire(source.clone(), event.position, cx);
                                }),
                            )
                            .on_click(|_, _, cx| cx.stop_propagation())
                        }),
                    )
                },
            )
            .when(
                selected && !active.inline_text && active.tool.is_none(),
                |card| {
                    card.children(Handle::ALL.map(|handle| {
                        let id = node.id.clone();
                        let dot = div()
                            .id(handle.name)
                            .debug_selector(move || format!("canvas-selected-{}", handle.name))
                            .cursor(match (handle.x, handle.y) {
                                (0, _) => gpui::CursorStyle::ResizeUpDown,
                                (_, 0) => gpui::CursorStyle::ResizeLeftRight,
                                (x, y) if x == y => gpui::CursorStyle::ResizeUpLeftDownRight,
                                _ => gpui::CursorStyle::ResizeUpRightDownLeft,
                            })
                            .absolute()
                            .size(px((14. * viewport.zoom as f32).clamp(6., 14.)))
                            .opacity(0.)
                            .hover(|handle| handle.opacity(1.))
                            .bg(rgb(ACCENT));
                        let dot = match handle.x {
                            -1 => dot.left_0(),
                            1 => dot.right_0(),
                            _ => dot.left(gpui::relative(0.35)),
                        };
                        let dot = match handle.y {
                            -1 => dot.top_0(),
                            1 => dot.bottom_0(),
                            _ => dot.top(gpui::relative(0.35)),
                        };
                        dot.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                this.begin_canvas_drag(&id, event.position, Some(handle), cx);
                                cx.stop_propagation();
                            }),
                        )
                    }))
                },
            )
            .into_any_element();
        if interacting {
            // Live controls keep native sizes regardless of the board zoom.
            return card;
        }
        super::card_scale::CardScale {
            rem_size: window.rem_size() * active.viewport.zoom as f32,
            child: card,
        }
        .into_any_element()
    }
}

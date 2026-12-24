//! The board owns the frame and handles. The element supplies only the body.
use super::{CastleApp, OpenCanvas, edges::canvas_color, geometry::display, gestures::Click};
use crate::theme::*;
use castle_runtime::{CanvasNode, CanvasNodeKind};
use gpui::{
    AnyElement, ClickEvent, Context, Div, MouseButton, MouseDownEvent, SharedString, Stateful,
    Window, div, prelude::*, px, rgb,
};

pub(super) const CARD_BORDER: f64 = 1.;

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
            .border(scale(CARD_BORDER))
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
                            this.click_canvas_node(&id, window, cx);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            if this.canvas.active.as_ref().is_some_and(|a| a.space_pan) {
                                return;
                            }
                            if let Some(active) = &mut this.canvas.active {
                                if active.inline_text && active.selected.contains(&drag_id) {
                                    cx.stop_propagation();
                                    return;
                                }
                                active.focus.focus(window, cx);
                                // An image drag pans the board. A click selects the card.
                                if active.set_pan_click(Click::Select(drag_id.clone())) {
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
        highlight: bool,
    ) -> AnyElement {
        let interacting = active.live.as_ref().is_some_and(|v| v.id == node.id);
        let card = card
            .children(active.widget_drawings(node))
            // Overlay the extra selection stroke so content never shifts on selection.
            .when(highlight, |card| {
                card.child(
                    div()
                        .absolute()
                        .inset_0()
                        .border(px(display(CARD_BORDER * active.viewport.zoom)))
                        .border_color(rgb(ACCENT_HOVER)),
                )
            })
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

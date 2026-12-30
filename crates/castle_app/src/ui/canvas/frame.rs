//! The board owns the frame and handles. The element supplies only the body.
use super::{CastleApp, OpenCanvas, edges::canvas_color, geometry::display, gestures::Click};
use crate::{
    theme::*,
    ui::brick::{self, GROUND, Inks, Place, SELECTED, Stone, pointed},
};
use castle_runtime::{CanvasNode, CanvasNodeKind};
use gpui::{
    AnyElement, BoxShadow, ClickEvent, Context, Corners, Div, MouseButton, MouseDownEvent,
    SharedString, Stateful, Window, div, prelude::*, px, rgb,
};

/// How far a picture or page lies inside the stone it is set in.
pub(super) const CARD_BORDER: f64 = 3.;
/// The corners of a card and of the ground a group gives its cards.
const CARD_CORNER: f64 = 5.;
const GROUP_CORNER: f64 = 7.;
/// How much brighter a card is than an empty stone.
const CARD_BASE: f32 = 9.;

/// How a card shows that it is chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    None,
    /// It has the white.
    White,
    /// It is one of several, or something the white would cover.
    Outlined,
    /// Its text is being written, so the white is the cursor in it.
    Written,
}

impl OpenCanvas {
    pub(super) fn choice(&self, node: &CanvasNode, connect_target: bool) -> Choice {
        if connect_target {
            Choice::Outlined
        } else if !self.selected.contains(&node.id) {
            Choice::None
        } else if self.inline_text {
            Choice::Written
        } else if self.selected.len() > 1 || node.kind == CanvasNodeKind::Group {
            Choice::Outlined
        } else {
            Choice::White
        }
    }
}

impl CastleApp {
    /// The grays of the words on a card.
    pub(super) fn card_inks(&self, node: &CanvasNode) -> Inks {
        self.brick.inks(&Place::Card(node.id.clone().into()))
    }

    /// The stone a card is made of.
    fn card_stone(&self, node: &CanvasNode, choice: Choice) -> Stone {
        let color = node.text("color");
        let tint = color.map(|color| canvas_color(Some(color), MUTED));
        if node.kind == CanvasNodeKind::Group {
            return self.brick.stone(None).base(-2.).share(0.).tint(tint);
        }
        let base = match choice {
            Choice::None | Choice::White => CARD_BASE,
            Choice::Outlined | Choice::Written => CARD_BASE + SELECTED / 2.,
        };
        self.brick
            .selectable(Place::Card(node.id.clone().into()), choice == Choice::White)
            .base(base)
            .tint(tint)
    }
}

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
        let scale = |size: f64| px(display(size * viewport.zoom));
        let id = node.id.clone();
        let drag_id = id.clone();

        let group = node.kind == CanvasNodeKind::Group;
        let corner = scale(if group { GROUP_CORNER } else { CARD_CORNER });
        let stone = self
            .card_stone(node, active.choice(node, connect_target))
            .corners(Corners::all(corner));
        // The stone fills the whole card, also the edge around its content.
        let whole = || {
            let out = -scale(CARD_BORDER);
            div().absolute().top(out).left(out).right(out).bottom(out)
        };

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
            .rounded(corner)
            .when(!group, |card| {
                card.shadow(vec![BoxShadow {
                    color: rgb(GROUND).into(),
                    offset: Default::default(),
                    blur_radius: px(0.),
                    spread_radius: scale(brick::GAP.into()),
                    inset: false,
                }])
            })
            .child(whole().child(stone))
            .when(!group && active.tool.is_none(), |card| {
                card.child(whole().child(pointed("canvas-card", Corners::all(corner))))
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
        connect_target: bool,
        window: &mut Window,
    ) -> AnyElement {
        let interacting = active.live.as_ref().is_some_and(|v| v.id == node.id);
        let scale = |size: f64| px(display(size * active.viewport.zoom));
        let outlined = active.choice(node, connect_target) == Choice::Outlined;
        let group = node.kind == CanvasNodeKind::Group;
        let card = card
            .children(active.widget_drawings(node))
            // Lies over the content, so that never shifts on selection.
            .when(outlined, |card| {
                let out = -scale(CARD_BORDER);
                card.child(
                    div()
                        .absolute()
                        .top(out)
                        .left(out)
                        .right(out)
                        .bottom(out)
                        .rounded(scale(if group { GROUP_CORNER } else { CARD_CORNER }))
                        .border(scale(1.5).max(px(1.)))
                        .border_color(rgb(ACCENT_HOVER)),
                )
            })
            .into_any_element();
        if interacting {
            // Live controls keep native sizes regardless of the board zoom.
            return card;
        }
        crate::ui::rem_size::RemSize {
            rem_size: window.rem_size() * active.viewport.zoom as f32,
            child: card,
        }
        .into_any_element()
    }
}

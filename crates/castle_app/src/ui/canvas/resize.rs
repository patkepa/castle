//! The handles that resize the selected card. They stand over the board rather
//! than in the card, where its clipping, border and content would cover them.
use super::{
    CastleApp, OpenCanvas,
    geometry::{Handle, Rect, display},
};
use crate::ui::brick::{GROUND, WHITE};
use castle_runtime::CanvasNode;
use gpui::{
    AnyElement, Bounds, BoxShadow, Context, MouseButton, MouseDownEvent, Pixels, Point,
    StyleRefinement, canvas, div, point, prelude::*, px, rgb, rgba,
};

/// How far to each side of a card's edge a handle takes a press, on screen.
#[derive(Clone, Copy)]
struct Grip {
    outside: f32,
    inside: f32,
}

const CORNER: Grip = Grip {
    outside: 10.,
    inside: 10.,
};
const SIDE: Grip = Grip {
    outside: 5.,
    inside: 4.,
};
/// A finger only takes the corners, which it can see.
const FINGER: Grip = Grip {
    outside: 22.,
    inside: 22.,
};

/// The width of the square on a corner, on screen.
const KNOB: f32 = 10.;

impl Grip {
    /// The handle's reach along one axis of a card. At least half of a small
    /// card stays free to move it by.
    fn span(self, direction: i64, start: f32, end: f32) -> (f32, f32) {
        let inside = |grip: Grip| grip.inside.min((end - start) / 4.);
        match direction {
            -1 => (start - self.outside, start + inside(self)),
            1 => (end - inside(self), end + self.outside),
            _ => (start + inside(CORNER), end - inside(CORNER)),
        }
    }
}

impl OpenCanvas {
    /// The card to show handles on, unless something else is under way.
    fn resizable(&self) -> Option<&CanvasNode> {
        let moving = self
            .drag
            .as_ref()
            .is_some_and(|drag| drag.moving_ids().is_some());
        (!moving
            && self.tool.is_none()
            && self.connection.idle()
            && self.card_dialog.is_none()
            && !self.inline_text
            && !self.space_pan
            && !self.menu_open())
        .then(|| self.selected_node())
        .flatten()
    }

    /// Where a handle takes a press, measured from the corner of the board.
    fn handle_bounds(&self, rect: Rect, handle: Handle, grip: Grip) -> Bounds<Pixels> {
        let start = self.viewport.position(rect.x, rect.y);
        let end = self
            .viewport
            .position(rect.x + rect.width, rect.y + rect.height);
        let (left, right) = grip.span(handle.x, start.x.into(), end.x.into());
        let (top, bottom) = grip.span(handle.y, start.y.into(), end.y.into());
        Bounds::from_corners(point(px(left), px(top)), point(px(right), px(bottom)))
    }

    /// The selected card and the corner of it a finger landed on.
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(super) fn touched_corner(&self, finger: Point<Pixels>) -> Option<(&str, Handle)> {
        let node = self.resizable()?;
        let rect = self.rect_for(node);
        let location = finger - self.scroll.bounds().origin;
        Handle::ALL
            .into_iter()
            .filter(|handle| handle.is_corner())
            .find(|handle| {
                self.handle_bounds(rect, *handle, FINGER)
                    .contains(&location)
            })
            .map(|handle| (node.id.as_str(), handle))
    }
}

impl CastleApp {
    pub(super) fn render_resize_handles(
        &self,
        active: &OpenCanvas,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(node) = active.resizable() else {
            return Vec::new();
        };
        let rect = active.rect_for(node);
        let held = active.drag.as_ref().and_then(|drag| drag.resizing());
        let side = |length: i64| display(length as f64 * active.viewport.zoom);
        // Four squares would hide a card that is small on screen.
        let knob = (side(rect.width.min(rect.height)) / 3.).clamp(5., KNOB);
        Handle::ALL
            .into_iter()
            .map(|handle| {
                let corner = handle.is_corner();
                let bounds = active.handle_bounds(rect, handle, if corner { CORNER } else { SIDE });
                let id = node.id.clone();
                div()
                    .id(handle.name)
                    .debug_selector(move || format!("canvas-selected-{}", handle.name))
                    .group(handle.name)
                    .absolute()
                    .left(bounds.origin.x)
                    .top(bounds.origin.y)
                    .w(bounds.size.width)
                    .h(bounds.size.height)
                    .cursor(handle.cursor())
                    .when(corner, |area| {
                        // Lit under the pointer, and for as long as it is held.
                        let lit = |knob: StyleRefinement| {
                            knob.shadow(vec![BoxShadow {
                                color: rgba(WHITE << 8 | 0x66).into(),
                                offset: point(px(0.), px(0.)),
                                blur_radius: px(0.),
                                spread_radius: px(3.),
                                inset: false,
                            }])
                        };
                        // The black around it shows on the white card too.
                        let mut square = div()
                            .absolute()
                            .size(px(knob))
                            .rounded(px(2.5))
                            .border(px(1.5))
                            .border_color(rgb(GROUND))
                            .bg(rgb(WHITE));
                        if held == Some(handle) {
                            let style = square.style();
                            *style = lit(std::mem::take(style));
                        } else if held.is_none() {
                            square = square.group_hover(handle.name, lit);
                        }
                        // Centred on the corner itself, however far the area
                        // around it reaches into the card.
                        let inset = px(CORNER.outside - knob / 2.);
                        let square = if handle.x < 0 {
                            square.left(inset)
                        } else {
                            square.right(inset)
                        };
                        area.child(if handle.y < 0 {
                            square.top(inset)
                        } else {
                            square.bottom(inset)
                        })
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            if let Some(active) = &this.canvas.active {
                                active.focus.focus(window, cx);
                            }
                            this.begin_canvas_drag(&id, event.position, Some(handle), cx);
                        }),
                    )
                    .into_any_element()
            })
            .chain(held.map(|handle| {
                // The card stops at grid lines and at its smallest size, so the
                // pointer leaves the handle it holds.
                canvas(
                    |_, _, _| (),
                    move |_, (), window, _| window.set_window_cursor_style(handle.cursor()),
                )
                .absolute()
                .into_any_element()
            }))
            .collect()
    }
}

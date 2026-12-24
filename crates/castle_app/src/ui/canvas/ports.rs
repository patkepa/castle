//! The points arrows are drawn from. Each side of a card has one, just
//! outside its middle, and only the one the pointer comes close to is shown.
use super::{CastleApp, OpenCanvas, connections::Source, edge_path::Side, geometry::Rect};
use crate::theme::*;
use castle_runtime::CanvasNodeKind;
use gpui::{
    AnyElement, Context, MouseButton, MouseDownEvent, Pixels, Point, div, prelude::*, px, rgb,
};

/// The width of the area on screen that takes a press.
fn hit_size(zoom: f64) -> f32 {
    (22. * zoom as f32).clamp(12., 22.)
}

/// How far a point stands from the edge of its card, on screen, which keeps
/// all of it outside.
fn gap(zoom: f64) -> f32 {
    hit_size(zoom) / 2. + 3.
}

/// How much room a point takes beside a card, on screen.
pub(super) fn room(zoom: f64) -> f32 {
    gap(zoom) + hit_size(zoom) / 2.
}

/// How close the pointer comes to a point before it shows, on screen.
fn reach(zoom: f64) -> f32 {
    hit_size(zoom) * 1.6
}

impl OpenCanvas {
    /// The middle of a side's point, measured from the corner of the board.
    fn port_position(&self, rect: Rect, side: Side) -> Point<Pixels> {
        side.anchor(rect, self.viewport) + side.direction(px(gap(self.viewport.zoom)))
    }

    /// Whether an arrow can be started now, with nothing else under way.
    fn ports_ready(&self) -> bool {
        self.tool.is_none()
            && self.drawing.tool.is_none()
            && self.drag.is_none()
            && self.gesture.is_none()
            && self.connection.idle()
            && self.card_dialog.is_none()
            && !self.inline_text
            && !self.space_pan
            && !self.menu_open()
    }

    /// The point within reach of the pointer. Over a card only its own points
    /// count, so a neighbour's never cover what is on it.
    fn port_near(&self, pointer: Point<Pixels>) -> Option<Source> {
        if !self.ports_ready() {
            return None;
        }
        let zoom = self.viewport.zoom;
        let location = pointer - self.scroll.bounds().origin;
        let distance = |rect: Rect, side: Side| {
            let offset = location - self.port_position(rect, side);
            f32::from(offset.x).hypot(f32::from(offset.y))
        };
        let nodes = &self.document.data.nodes;
        // A point already shown stays while the pointer is on it, even where
        // it stands over another card.
        if let Some(port) = &self.port
            && let Some(node) = nodes.iter().find(|node| node.id == port.id)
            && distance(node.into(), port.side) <= hit_size(zoom) / 2.
        {
            return Some(port.clone());
        }
        let (x, y) = self.canvas_world_point(Some(pointer));
        let over = nodes.iter().rev().find(|node| {
            node.kind != CanvasNodeKind::Group
                && x >= node.x as f64
                && y >= node.y as f64
                && x <= (node.x + node.width) as f64
                && y <= (node.y + node.height) as f64
        });
        nodes
            .iter()
            .filter(|node| over.is_none_or(|over| over.id == node.id))
            .flat_map(|node| Side::ALL.map(|side| (node, side, distance(node.into(), side))))
            .filter(|(_, _, distance)| *distance <= reach(zoom))
            .min_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(node, side, _)| Source {
                id: node.id.clone(),
                side,
            })
    }
}

impl CastleApp {
    /// Shows the point the pointer came close to, or hides the last one.
    pub(super) fn approach_port(&mut self, pointer: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let port = pointer.and_then(|pointer| active.port_near(pointer));
        if active.port != port {
            active.port = port;
            cx.notify();
        }
    }

    pub(super) fn render_port(
        &self,
        active: &OpenCanvas,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let source = active.port.clone().filter(|_| active.ports_ready())?;
        let nodes = &active.document.data.nodes;
        let node = nodes.iter().find(|node| node.id == source.id)?;
        let side = source.side;
        let center = active.port_position(active.rect_for(node), side);
        let zoom = active.viewport.zoom;
        let hit = px(hit_size(zoom));
        let dot = px((9. * zoom as f32).clamp(6., 12.));
        Some(
            div()
                .id("canvas-port")
                .debug_selector(move || format!("canvas-port-{}", side.name()))
                .group("canvas-port")
                .absolute()
                .left(center.x - hit / 2.)
                .top(center.y - hit / 2.)
                .size(hit)
                .flex()
                .items_center()
                .justify_center()
                .cursor_crosshair()
                .child(
                    div()
                        .size(dot)
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(TEXT))
                        .bg(rgb(ACCENT_HOVER))
                        .opacity(0.7)
                        .group_hover("canvas-port", |point| point.opacity(1.)),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.begin_wire(source.clone(), event.position, cx);
                    }),
                )
                .on_click(|_, _, cx| cx.stop_propagation())
                .into_any_element(),
        )
    }
}

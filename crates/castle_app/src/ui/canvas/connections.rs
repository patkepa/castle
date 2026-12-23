use super::{
    CastleApp, OpenCanvas,
    edge_path::{EdgeCurve, Side},
    geometry::{Rect, canvas_coordinate},
};
use castle_runtime::{CanvasEdge, CanvasNode, CanvasNodeKind};
use gpui::{Context, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Point, Window};

#[derive(Clone, PartialEq)]
pub(super) struct Source {
    pub id: String,
    pub side: Side,
}

pub(super) struct Wire {
    pub source: Source,
    pub start: Point<Pixels>,
    pub end: Point<Pixels>,
}

#[derive(Default)]
pub(super) enum Connection {
    #[default]
    Idle,
    PickTarget {
        source: String,
        side: Option<Side>,
    },
    Drag(Wire),
    Drop {
        source: Source,
        x: i64,
        y: i64,
    },
    /// A wire joining two task cards, while the menu asks what it means.
    Relate {
        source: Source,
        target: String,
        side: Side,
    },
}

impl Connection {
    pub(super) fn idle(&self) -> bool {
        matches!(self, Self::Idle)
    }
    pub(super) fn picking(&self) -> bool {
        matches!(self, Self::PickTarget { .. })
    }
    pub(super) fn dragging(&self) -> bool {
        matches!(self, Self::Drag(_))
    }
    pub(super) fn drop_menu(&self) -> Option<(&Source, i64, i64)> {
        if let Self::Drop { source, x, y } = self {
            Some((source, *x, *y))
        } else {
            None
        }
    }
}

impl OpenCanvas {
    fn target_at(&self, pointer: Point<Pixels>, source: &str) -> Option<(&CanvasNode, Side)> {
        let (x, y) = self.canvas_world_point(Some(pointer));
        let node = self.document.data.nodes.iter().rev().find(|n| {
            n.id != source
                && n.kind != CanvasNodeKind::Group
                && x >= (n.x - 8) as f64
                && y >= (n.y - 8) as f64
                && x <= (n.x + n.width + 8) as f64
                && y <= (n.y + n.height + 8) as f64
        })?;
        let sides = [
            (Side::Top, (y - node.y as f64).abs()),
            (Side::Right, ((node.x + node.width) as f64 - x).abs()),
            (Side::Bottom, ((node.y + node.height) as f64 - y).abs()),
            (Side::Left, (x - node.x as f64).abs()),
        ];
        Some((
            node,
            sides
                .into_iter()
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap()
                .0,
        ))
    }

    pub(super) fn wire_preview(&self) -> Option<(EdgeCurve, Option<&str>)> {
        let wire = match &self.connection {
            Connection::Drag(wire) => wire,
            // The wire stays while the menu asks what it means.
            Connection::Relate {
                source,
                target,
                side,
            } => {
                let find = |id: &str| self.document.data.nodes.iter().find(|n| n.id == id);
                let anchor = |id: &str, side: Side| {
                    find(id).map(|node| side.anchor(Rect::from(node), self.viewport))
                };
                let curve = EdgeCurve::between(
                    anchor(&source.id, source.side)?,
                    anchor(target, *side)?,
                    source.side,
                    *side,
                    self.viewport.zoom,
                );
                return Some((curve, Some(target.as_str())));
            }
            _ => return None,
        };
        let node = self
            .document
            .data
            .nodes
            .iter()
            .find(|n| n.id == wire.source.id)?;
        let from = wire.source.side.anchor(Rect::from(node), self.viewport);
        let target = self.target_at(wire.end, &wire.source.id);
        let (to, to_side) = target
            .map(|(node, side)| (side.anchor(Rect::from(node), self.viewport), side))
            .unwrap_or((
                wire.end - self.scroll.bounds().origin,
                wire.source.side.opposite(),
            ));
        Some((
            EdgeCurve::between(from, to, wire.source.side, to_side, self.viewport.zoom),
            target.map(|(node, _)| node.id.as_str()),
        ))
    }

    pub(super) fn append_connection(
        &mut self,
        source: Source,
        target: &str,
        to_side: Option<Side>,
    ) -> Option<String> {
        let from = self
            .document
            .data
            .nodes
            .iter()
            .find(|n| n.id == source.id)?;
        let to = self
            .document
            .data
            .nodes
            .iter()
            .find(|n| n.id == target && n.id != source.id)?;
        let side = to_side.unwrap_or_else(|| Side::pair(Rect::from(from), Rect::from(to)).1);
        let id = self.new_edge_id("edge");
        let mut edge = CanvasEdge {
            id: id.clone(),
            from_node: source.id,
            to_node: target.to_owned(),
            properties: Default::default(),
        };
        for (key, value) in [
            ("fromSide", source.side.name()),
            ("toSide", side.name()),
            ("fromEnd", "none"),
            ("toEnd", "arrow"),
        ] {
            edge.properties.insert(key.into(), value.into());
        }
        self.document.data.edges.push(edge);
        Some(id)
    }
}

impl CastleApp {
    pub(super) fn begin_wire(
        &mut self,
        source: Source,
        start: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if !self.apply_canvas_value(cx) {
            return;
        }
        if let Some(active) = &mut self.canvas.active {
            active.motion.stop_camera();
            active.connection = Connection::Drag(Wire {
                source,
                start,
                end: start,
            });
            active.drag = None;
            cx.notify();
        }
    }
    pub(super) fn move_wire(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(active) = &mut self.canvas.active
            && let Connection::Drag(wire) = &mut active.connection
        {
            if event.pressed_button == Some(MouseButton::Left) {
                wire.end = event.position;
            } else {
                active.connection = Connection::Idle;
            }
            cx.notify();
        }
    }
    pub(super) fn finish_wire(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Connection::Drag(wire) = std::mem::take(&mut active.connection) else {
            return;
        };
        let delta = event.position - wire.start;
        if f32::from(delta.x).hypot(f32::from(delta.y)) < 4. {
            active.connection = Connection::PickTarget {
                source: wire.source.id,
                side: Some(wire.source.side),
            };
            cx.notify();
            return;
        }
        let hit = active
            .target_at(event.position, &wire.source.id)
            .map(|(node, side)| (node.id.clone(), side));
        let (x, y) = active.canvas_world_point(Some(event.position));
        let (x, y) = (canvas_coordinate(x), canvas_coordinate(y));
        let Some((target, side)) = hit else {
            active.connection = Connection::Drop {
                source: wire.source,
                x,
                y,
            };
            cx.notify();
            return;
        };
        // A wire between two tasks asks what it means before it is drawn.
        let tasks = self.card_tasks(&wire.source.id, &target).is_some();
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if tasks {
            active.connection = Connection::Relate {
                source: wire.source,
                target,
                side,
            };
            self.open_wire_menu((x, y), window, cx);
        } else {
            active.remember();
            if let Some(id) = active.append_connection(wire.source, &target, Some(side)) {
                self.change_canvas(cx);
                self.select_canvas_edge(&id, cx);
            }
        }
        cx.notify();
    }
}

impl CastleApp {
    pub(super) fn click_canvas_node(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if active.has_draft(cx) && active.connection.picking() {
            self.canvas.error = Some("Apply or revert the card field before connecting it.".into());
            cx.notify();
            return;
        }
        if let Connection::PickTarget { source, side } = std::mem::take(&mut active.connection)
            && source != id
        {
            let Some(from) = active.document.data.nodes.iter().find(|n| n.id == source) else {
                return;
            };
            let Some(to) = active.document.data.nodes.iter().find(|n| n.id == id) else {
                return;
            };
            let (pair_from, to_side) = Side::pair(Rect::from(from), Rect::from(to));
            let side = side.unwrap_or(pair_from);
            let center = (to.x + to.width / 2, to.y + to.height / 2);
            let tasks = self.card_tasks(&source, id).is_some();
            let Some(active) = &mut self.canvas.active else {
                return;
            };
            if tasks {
                active.connection = Connection::Relate {
                    source: Source { id: source, side },
                    target: id.to_owned(),
                    side: to_side,
                };
                self.open_wire_menu(center, window, cx);
                return;
            }
            active.remember();
            if let Some(edge) = active.append_connection(Source { id: source, side }, id, None) {
                self.change_canvas(cx);
                self.select_canvas_edge(&edge, cx);
            }
            return;
        }
        self.select_canvas_node(id, cx);
        cx.notify();
    }
}

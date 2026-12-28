use super::{
    CastleApp, OpenCanvas,
    geometry::{Rect, snap},
};
use castle_runtime::{CanvasNode, CanvasNodeKind};
use gpui::Context;
use std::collections::{HashMap, HashSet};

impl OpenCanvas {
    pub(super) fn clear_selection(&mut self) {
        self.selected.clear();
        self.selected_edge = None;
        self.value = None;
        self.live = None;
        self.blur = None;
    }

    /// JSON Canvas groups are spatial. Freeze membership at drag start so
    /// crossing another card does not pick it up mid-gesture.
    pub(super) fn movement_ids(&self) -> HashSet<String> {
        let mut ids = self.selected.clone();
        let nodes = &self.document.data.nodes;
        if ids.len() == nodes.len() {
            return ids;
        }
        for group in nodes
            .iter()
            .filter(|n| n.kind == CanvasNodeKind::Group && self.selected.contains(&n.id))
        {
            let frame = Rect::from(group);
            ids.extend(
                nodes
                    .iter()
                    .filter(|n| frame.contains(Rect::from(*n)))
                    .map(|n| n.id.clone()),
            );
        }
        ids
    }
}

impl CastleApp {
    pub(super) fn nudge_canvas_selection(&mut self, dx: i64, dy: i64, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if active.selected.is_empty()
            || active.drag.is_some()
            || active.card_dialog.is_some()
            || active.inline_text
        {
            return;
        }
        let moving = active.movement_ids();
        active.remember();
        for node in &mut active.document.data.nodes {
            if moving.contains(&node.id) {
                let moved = Rect::from(&*node).translated(dx, dy);
                node.x = moved.x;
                node.y = moved.y;
            }
        }
        self.change_canvas(cx);
    }

    pub(super) fn set_canvas_selection(&mut self, ids: HashSet<String>, cx: &mut Context<Self>) {
        if !self.apply_canvas_value(cx) {
            return;
        }
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        active.details_open = false;
        active.inline_text = false;
        active.clear_selection();
        active.connection = Default::default();
        if ids.len() == 1 {
            self.select_canvas_node(ids.iter().next().unwrap(), cx);
        } else {
            active.selected = ids;
            cx.notify();
        }
    }
    pub(super) fn toggle_canvas_selection(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(active) = &self.canvas.active else {
            return;
        };
        let mut ids = active.selected.clone();
        if !ids.remove(id) {
            ids.insert(id.to_owned());
        }
        self.set_canvas_selection(ids, cx);
    }
    pub(super) fn select_all_canvas_nodes(&mut self, cx: &mut Context<Self>) {
        if let Some(active) = &self.canvas.active
            && active.drawing.tool.is_none()
        {
            self.set_canvas_selection(
                active
                    .document
                    .data
                    .nodes
                    .iter()
                    .map(|n| n.id.clone())
                    .collect(),
                cx,
            );
        }
    }
    pub(super) fn delete_canvas_selection(&mut self, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if active.selected_edge.is_some() {
            self.delete_canvas_edge(cx);
            return;
        }
        if active.selected.is_empty() {
            return;
        }
        active.remember();
        active.live = None;
        active.form = None;
        let ids = std::mem::take(&mut active.selected);
        active.document.data.nodes.retain(|n| !ids.contains(&n.id));
        active.drawing.restore(&active.document.data);
        active
            .document
            .data
            .edges
            .retain(|e| !ids.contains(&e.from_node) && !ids.contains(&e.to_node));
        active.connection = Default::default();
        active.inline_text = false;
        active.value = None;
        active.drag = None;
        self.change_canvas(cx);
    }
    pub(super) fn duplicate_canvas_selection(&mut self, cx: &mut Context<Self>) {
        if !self.apply_canvas_value(cx) {
            return;
        }
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let ids_to_copy = active.movement_ids();
        let mut copies: Vec<_> = active
            .document
            .data
            .nodes
            .iter()
            .filter(|n| ids_to_copy.contains(&n.id))
            .cloned()
            .collect();
        let Some(bounds) = copies.iter().map(Rect::from).reduce(Rect::union) else {
            return;
        };
        // A slightly offset duplicate of a group would still enclose the
        // original cards and drag them along with the copy.
        let grouped = copies.iter().any(|n| n.kind == CanvasNodeKind::Group);
        let (dx, dy) = if grouped {
            (bounds.width + 30, 0)
        } else {
            (30, 30)
        };
        let reveal = grouped && !active.visible_rect(bounds.translated(dx, dy));
        let mut ids = HashMap::new();
        for n in &mut copies {
            let id = active.unique_id("node");
            ids.insert(std::mem::replace(&mut n.id, id.clone()), id);
            let moved = Rect::from(&*n).translated(dx, dy);
            n.x = moved.x;
            n.y = moved.y;
        }
        let mut edges: Vec<_> = active
            .document
            .data
            .edges
            .iter()
            .filter_map(|edge| {
                let mut copy = edge.clone();
                copy.from_node = ids.get(&edge.from_node)?.clone();
                copy.to_node = ids.get(&edge.to_node)?.clone();
                Some(copy)
            })
            .collect();
        for e in &mut edges {
            e.id = active.new_edge_id("edge");
        }
        let previous = active.document.data.clone();
        active.document.data.nodes.extend(copies);
        active.document.data.edges.extend(edges);
        if let Err(error) = active.validate_edit(previous) {
            self.canvas.error = Some(error.to_string());
            cx.notify();
            return;
        }
        active.drawing.restore(&active.document.data);
        self.change_canvas(cx);
        self.set_canvas_selection(ids.into_values().collect(), cx);
        if reveal {
            self.fit_canvas(true, cx);
        }
    }
    pub(super) fn group_canvas_selection(&mut self, cx: &mut Context<Self>) {
        if !self.apply_canvas_value(cx) {
            return;
        }
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(bounds) = active
            .document
            .data
            .nodes
            .iter()
            .filter(|n| active.selected.contains(&n.id))
            .map(Rect::from)
            .reduce(Rect::union)
        else {
            return;
        };
        let id = active.unique_id("group");
        let mut node = CanvasNode {
            id: id.clone(),
            kind: CanvasNodeKind::Group,
            x: snap((bounds.x - 32) as f64),
            y: snap((bounds.y - 52) as f64),
            width: snap((bounds.width + 64) as f64),
            height: snap((bounds.height + 84) as f64),
            properties: Default::default(),
        };
        node.set_text("label", "New group");
        let previous = active.document.data.clone();
        active.document.data.nodes.insert(0, node);
        if let Err(error) = active.validate_edit(previous) {
            self.canvas.error = Some(error.to_string());
            cx.notify();
            return;
        }
        self.change_canvas(cx);
        self.select_canvas_node(&id, cx);
    }
}

impl CastleApp {
    pub(super) fn render_selection_controls(
        &self,
        active: &super::OpenCanvas,
        insets: &gpui::Edges<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        use super::view::icon_button;
        use crate::theme::*;
        use gpui::{div, prelude::*, px, rgb};
        let edge = active.selected_edge();
        let mut left = f32::INFINITY;
        let mut right = f32::NEG_INFINITY;
        let mut top = f32::INFINITY;
        for node in &active.document.data.nodes {
            if active.selected.contains(&node.id)
                || edge.is_some_and(|e| e.from_node == node.id || e.to_node == node.id)
            {
                let r = active.rect_for(node);
                let start = active.viewport.position(r.x, r.y);
                left = left.min(f32::from(start.x));
                top = top.min(f32::from(start.y));
                right = right.max(f32::from(active.viewport.position(r.x + r.width, r.y).x));
            }
        }
        // The points above the cards stay within reach below the controls.
        let gap = if edge.is_some() {
            10.
        } else {
            super::ports::room(active.viewport.zoom)
        };
        let room = active.scroll.bounds().size;
        // Anchor to the selection in world space, size controls in screen space.
        let size = f32::from(self.metrics().canvas_action);
        // A relation's arrow takes its colour from the task it leaves.
        let palette =
            edge.is_none_or(|edge| super::task_relations::EdgeRelation::of(edge).is_none());
        let width = if palette {
            super::edges::PALETTE_WIDTH
        } else {
            0.
        } + 10.
            + (size + 3.) * if edge.is_some() { 2. } else { 3. };
        let button = |id, name, label, selected| icon_button(id, name, label, selected, size);
        let x = if left.is_finite() {
            (left + right - width) / 2.
        } else {
            4.
        };
        let selected = active
            .selected_node()
            .and_then(|n| n.text("color"))
            .or_else(|| edge.and_then(|e| e.properties.get("color")?.as_str()));
        let min_x = f32::from(insets.left) + 4.;
        let min_y = f32::from(insets.top) + 4.;
        let max_x = f32::from(room.width - insets.right) - width - 4.;
        let max_y = f32::from(room.height - insets.bottom) - size - 16.;
        div()
            .absolute()
            .left(px(x.clamp(min_x, max_x.max(min_x))))
            .top(px((top - size - 10. - gap).clamp(min_y, max_y.max(min_y))))
            .occlude()
            .flex()
            .items_center()
            .p(px(4.))
            .gap(px(3.))
            .bg(rgb(0x101010))
            .border_1()
            .border_color(rgb(LINE))
            .when(palette, |bar| {
                bar.child(self.canvas_color_controls(selected, cx))
            })
            .when(edge.is_none(), |bar| {
                bar.child(
                    button(
                        "duplicate-selection",
                        "duplicate",
                        "Duplicate selection",
                        false,
                    )
                    .debug_selector(|| "canvas-duplicate".into())
                    .on_click(cx.listener(|this, _, _, cx| this.duplicate_canvas_selection(cx))),
                )
            })
            .when(active.selected.len() > 1, |bar| {
                bar.child(
                    button("group-selection", "square", "Group selection", false)
                        .debug_selector(|| "group-canvas-selection".into())
                        .on_click(cx.listener(|this, _, _, cx| this.group_canvas_selection(cx))),
                )
            })
            .when(active.selected.len() <= 1, |bar| {
                bar.child(
                    button(
                        "canvas-properties",
                        if edge.is_some() {
                            "label"
                        } else {
                            "properties"
                        },
                        if edge.is_some() {
                            "Edit connection"
                        } else {
                            "Card properties"
                        },
                        active.details_open,
                    )
                    .debug_selector(|| "canvas-properties".into())
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.canvas.active.as_ref().is_some_and(|a| a.details_open)
                            && !this.apply_canvas_value(cx)
                        {
                            return;
                        }
                        if let Some(active) = &mut this.canvas.active {
                            active.live = None;
                            active.details_open = !active.details_open;
                            if active.details_open
                                && let Some(input) = &active.value
                            {
                                gpui::Focusable::focus_handle(input, cx).focus(window, cx);
                            } else {
                                active.focus.focus(window, cx);
                            }
                            cx.notify();
                        }
                    })),
                )
            })
            .child(
                button("delete-selection", "trash", "Delete selection", false)
                    .on_click(cx.listener(|this, _, _, cx| this.delete_canvas_selection(cx))),
            )
    }
}

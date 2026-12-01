use super::{CastleApp, geometry::snap};
use castle_runtime::{CanvasNode, CanvasNodeKind};
use gpui::Context;
use std::collections::{HashMap, HashSet};

impl CastleApp {
    pub(super) fn set_canvas_selection(&mut self, ids: HashSet<String>, cx: &mut Context<Self>) {
        if !self.apply_canvas_value(cx) {
            return;
        }
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        active.inline_text = false;
        active.value = None;
        active.selected.clear();
        active.selected_edge = None;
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
        if let Some(active) = &self.canvas.active {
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
        let ids = std::mem::take(&mut active.selected);
        active.document.data.nodes.retain(|n| !ids.contains(&n.id));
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
        let mut copies: Vec<_> = active
            .document
            .data
            .nodes
            .iter()
            .filter(|n| active.selected.contains(&n.id))
            .cloned()
            .collect();
        if copies.is_empty() {
            return;
        }
        let mut ids = HashMap::new();
        for n in &mut copies {
            let id = active.unique_id("node");
            ids.insert(std::mem::replace(&mut n.id, id.clone()), id);
            n.x = snap(n.x as f64 + 30.);
            n.y = snap(n.y as f64 + 30.);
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
            e.id = active.unique_id("edge");
        }
        active.remember();
        active.document.data.nodes.extend(copies);
        active.document.data.edges.extend(edges);
        self.change_canvas(cx);
        self.set_canvas_selection(ids.into_values().collect(), cx);
    }
    pub(super) fn group_canvas_selection(&mut self, cx: &mut Context<Self>) {
        if !self.apply_canvas_value(cx) {
            return;
        }
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let mut nodes = active
            .document
            .data
            .nodes
            .iter()
            .filter(|n| active.selected.contains(&n.id));
        let Some(first) = nodes.next() else {
            return;
        };
        let (mut x, mut y, mut right, mut bottom) = (
            first.x,
            first.y,
            first.x + first.width,
            first.y + first.height,
        );
        for n in nodes {
            x = x.min(n.x);
            y = y.min(n.y);
            right = right.max(n.x + n.width);
            bottom = bottom.max(n.y + n.height);
        }
        let id = active.unique_id("group");
        let mut node = CanvasNode {
            id: id.clone(),
            kind: CanvasNodeKind::Group,
            x: snap((x - 32) as f64),
            y: snap((y - 52) as f64),
            width: snap((right - x + 64) as f64),
            height: snap((bottom - y + 84) as f64),
            properties: Default::default(),
        };
        node.set_text("label", "New group");
        active.remember();
        active.document.data.nodes.insert(0, node);
        self.change_canvas(cx);
        self.select_canvas_node(&id, cx);
    }
}

impl CastleApp {
    pub(super) fn render_selection_controls(
        &self,
        active: &super::OpenCanvas,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        use super::canvas_button;
        use gpui::{div, prelude::*, px};
        div()
            .w(px(200.))
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(format!("{} cards selected", active.selected.len()))
            .child(self.canvas_color_controls(None, cx))
            .child(
                canvas_button("group-selection", "Group selection", false)
                    .debug_selector(|| "group-canvas-selection".into())
                    .on_click(cx.listener(|this, _, _, cx| this.group_canvas_selection(cx))),
            )
            .child(
                canvas_button("duplicate-selection", "Duplicate selection", false)
                    .on_click(cx.listener(|this, _, _, cx| this.duplicate_canvas_selection(cx))),
            )
            .child(
                canvas_button("delete-selection", "Delete selection", false)
                    .on_click(cx.listener(|this, _, _, cx| this.delete_canvas_selection(cx))),
            )
    }
}

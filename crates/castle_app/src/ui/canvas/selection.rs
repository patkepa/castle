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
        active.details_open = false;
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
        use super::view::control;
        use crate::theme::*;
        use crate::ui::icons::icon;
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
        let room = active.scroll.bounds().size;
        let zoom = active.viewport.zoom as f32;
        let width = (if edge.is_some() { 225. } else { 260. }) * zoom;
        let button = |id, name, label, selected| {
            control(id, label, selected, 32. * zoom).child(
                icon(name, 16, if selected { ACCENT_HOVER } else { MUTED }).size(px(16. * zoom)),
            )
        };
        let x = if left.is_finite() {
            (left + right - width) / 2.
        } else {
            4.
        };
        let selected = active
            .selected_node()
            .and_then(|n| n.text("color"))
            .or_else(|| edge.and_then(|e| e.properties.get("color")?.as_str()));
        div()
            .absolute()
            .left(px(x.clamp(4., (f32::from(room.width) - width - 4.).max(4.))))
            .top(px(
                (top - 52. * zoom).clamp(4., (f32::from(room.height) - 102.).max(4.))
            ))
            .occlude()
            .flex()
            .items_center()
            .p(px(4. * zoom))
            .gap(px(3. * zoom))
            .bg(rgb(0x101010))
            .border_1()
            .border_color(rgb(LINE))
            .child(self.canvas_color_controls(selected, zoom, cx))
            .when(edge.is_none(), |bar| {
                bar.child(
                    button(
                        "duplicate-selection",
                        "duplicate",
                        "Duplicate selection",
                        false,
                    )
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
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(active) = &mut this.canvas.active {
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

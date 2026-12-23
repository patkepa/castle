//! Relation arrows between task cards. The tasks own their relations; a
//! canvas draws one arrow for each relation between two of its task cards,
//! and keeps those arrows in step with the library. Each arrow is a plain
//! JSON Canvas edge tagged with `castleRelation`, so other Canvas apps still
//! show it.

use std::collections::{HashMap, HashSet};

use castle_runtime::{AppSnapshot, CanvasEdge, JsonCanvas, Task, TaskRelationKind};
use gpui::{Context, Div, MouseButton, div, prelude::*, px, rgb};

use super::{
    CastleApp, OpenCanvas, canvas_button,
    connections::{Connection, Source},
    edge_path::Side,
    geometry::Rect,
    task_cards::task_for_node,
};
use crate::theme::*;

/// The edge property that marks an arrow as a task relation.
pub(super) const RELATION_KEY: &str = "castleRelation";

/// What a relation arrow shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum EdgeRelation {
    /// From a blocker to the task that waits on it.
    Blocks,
    /// From a parent to its sub-task.
    Subtask,
    /// Between related tasks, without a direction.
    Related,
}

impl EdgeRelation {
    fn name(self) -> &'static str {
        match self {
            Self::Blocks => "blocks",
            Self::Subtask => "subtask",
            Self::Related => "related",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "blocks" => Some(Self::Blocks),
            "subtask" => Some(Self::Subtask),
            "related" => Some(Self::Related),
            _ => None,
        }
    }

    pub(super) fn of(edge: &CanvasEdge) -> Option<Self> {
        Self::parse(edge.properties.get(RELATION_KEY)?.as_str()?)
    }

    /// The dash length of the arrow's line, or `None` for a solid line.
    pub(super) fn dash(self) -> Option<f32> {
        match self {
            Self::Blocks => None,
            Self::Subtask => Some(9.),
            Self::Related => Some(3.),
        }
    }

    /// The relation from the arrow's start task's side.
    fn kind(self) -> TaskRelationKind {
        match self {
            Self::Blocks => TaskRelationKind::Blocking,
            Self::Subtask => TaskRelationKind::Child,
            Self::Related => TaskRelationKind::Related,
        }
    }

    /// The sentence the arrow inspector reads, given the two task titles.
    pub(super) fn describe(self, from: &str, to: &str) -> String {
        match self {
            Self::Blocks => format!("{from} must finish before {to}."),
            Self::Subtask => format!("{to} is a sub-task of {from}."),
            Self::Related => format!("{from} and {to} are related."),
        }
    }
}

/// What to change so a canvas shows exactly its tasks' relations.
#[derive(Debug, Default, PartialEq)]
pub(super) struct RelationPlan {
    pub(super) remove: Vec<String>,
    pub(super) add: Vec<(String, String, EdgeRelation)>,
}

impl RelationPlan {
    pub(super) fn is_empty(&self) -> bool {
        self.remove.is_empty() && self.add.is_empty()
    }
}

/// Plans the relation arrows for `cards`, each a node id and the task it
/// shows, in canvas order. A task on several cards is joined from its first.
pub(super) fn plan_relation_edges(data: &JsonCanvas, cards: &[(&str, &Task)]) -> RelationPlan {
    let mut first = HashMap::new();
    for (node, task) in cards {
        first.entry(task.id.as_str()).or_insert(*node);
    }
    let mut wanted = Vec::new();
    for (node, task) in cards {
        if first.get(task.id.as_str()) != Some(node) {
            continue;
        }
        for blocker in &task.blocked_by_task_ids {
            if let Some(from) = first.get(blocker.as_str()) {
                wanted.push((from.to_string(), node.to_string(), EdgeRelation::Blocks));
            }
        }
        if let Some(from) = first.get(task.parent_task_id.as_str()) {
            wanted.push((from.to_string(), node.to_string(), EdgeRelation::Subtask));
        }
        for other in &task.related_task_ids {
            if task.id < *other
                && let Some(to) = first.get(other.as_str())
            {
                wanted.push((node.to_string(), to.to_string(), EdgeRelation::Related));
            }
        }
    }
    let same = |edge: &CanvasEdge, (from, to, relation): &(String, String, EdgeRelation)| {
        EdgeRelation::of(edge) == Some(*relation)
            && ((edge.from_node == *from && edge.to_node == *to)
                || (*relation == EdgeRelation::Related
                    && edge.from_node == *to
                    && edge.to_node == *from))
    };
    let mut kept = HashSet::new();
    let mut plan = RelationPlan::default();
    for edge in &data.edges {
        if EdgeRelation::of(edge).is_none() {
            continue;
        }
        match wanted.iter().position(|want| same(edge, want)) {
            Some(index) if kept.insert(index) => {}
            _ => plan.remove.push(edge.id.clone()),
        }
    }
    plan.add = wanted
        .into_iter()
        .enumerate()
        .filter(|(index, _)| !kept.contains(index))
        .map(|(_, want)| want)
        .collect();
    plan
}

/// The task cards on a canvas, as node ids and their tasks.
fn task_cards<'a>(library: &'a AppSnapshot, data: &'a JsonCanvas) -> Vec<(&'a str, &'a Task)> {
    data.nodes
        .iter()
        .filter_map(|node| Some((node.id.as_str(), task_for_node(library, node)?)))
        .collect()
}

impl OpenCanvas {
    /// Applies `plan`, drawing each new arrow between the facing sides.
    fn apply_relation_plan(&mut self, plan: RelationPlan) {
        self.document
            .data
            .edges
            .retain(|edge| !plan.remove.contains(&edge.id));
        for (from, to, relation) in plan.add {
            let rect = |id: &str| {
                self.document
                    .data
                    .nodes
                    .iter()
                    .find(|node| node.id == id)
                    .map(Rect::from)
            };
            let (Some(from_rect), Some(to_rect)) = (rect(&from), rect(&to)) else {
                continue;
            };
            let (from_side, to_side) = Side::pair(from_rect, to_rect);
            let mut edge = CanvasEdge {
                id: self.unique_id("relation"),
                from_node: from,
                to_node: to,
                properties: Default::default(),
            };
            for (key, value) in [
                ("fromSide", from_side.name()),
                ("toSide", to_side.name()),
                ("fromEnd", "none"),
                (
                    "toEnd",
                    if relation == EdgeRelation::Related {
                        "none"
                    } else {
                        "arrow"
                    },
                ),
                (RELATION_KEY, relation.name()),
            ] {
                edge.properties.insert(key.into(), value.into());
            }
            if relation == EdgeRelation::Blocks {
                edge.properties.insert("color".into(), "2".into());
            }
            self.document.data.edges.push(edge);
        }
    }
}

impl CastleApp {
    /// Brings the open canvas's relation arrows in step with the library.
    /// Runs when a canvas opens and whenever the library changes.
    pub(in crate::ui) fn sync_canvas_task_relations(&mut self, cx: &mut Context<Self>) {
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let Some(active) = self
            .canvas
            .active
            .as_mut()
            .filter(|active| active.local_path.is_none())
        else {
            return;
        };
        let plan = plan_relation_edges(
            &active.document.data,
            &task_cards(library, &active.document.data),
        );
        if plan.is_empty() {
            return;
        }
        if active
            .selected_edge
            .as_ref()
            .is_some_and(|id| plan.remove.contains(id))
        {
            active.selected_edge = None;
            active.value = None;
        }
        active.apply_relation_plan(plan);
        self.change_canvas(cx);
    }

    /// The tasks two cards show, when both are task cards on a canvas in
    /// the library.
    pub(super) fn card_tasks(&self, from: &str, to: &str) -> Option<(String, String)> {
        let library = self.library_state.snapshot()?;
        let active = self
            .canvas
            .active
            .as_ref()
            .filter(|active| active.local_path.is_none())?;
        let task = |id: &str| {
            let node = active
                .document
                .data
                .nodes
                .iter()
                .find(|node| node.id == id)?;
            task_for_node(library, node).map(|task| task.id.clone())
        };
        Some((task(from)?, task(to)?))
    }

    /// Relates the tasks on a wire's two cards as `relation` reads from the
    /// wire's start, or joins the cards with a plain arrow.
    fn relate_wired_cards(&mut self, relation: Option<EdgeRelation>, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Connection::Relate {
            source,
            target,
            side,
            ..
        } = std::mem::take(&mut active.connection)
        else {
            return;
        };
        match relation {
            Some(relation) => {
                if let Some((from, to)) = self.card_tasks(&source.id, &target) {
                    self.add_task_relation(from, relation.kind(), to, cx);
                }
            }
            None => {
                active.remember();
                if let Some(id) = active.append_connection(source, &target, Some(side)) {
                    self.change_canvas(cx);
                    self.select_canvas_edge(&id, cx);
                }
            }
        }
        cx.notify();
    }

    /// Removes the relation a selected arrow shows. Its arrow goes once
    /// the library no longer has it.
    pub(super) fn remove_edge_relation(&mut self, edge_id: &str, cx: &mut Context<Self>) -> bool {
        let Some(active) = &self.canvas.active else {
            return false;
        };
        let Some(edge) = active
            .document
            .data
            .edges
            .iter()
            .find(|edge| edge.id == edge_id)
        else {
            return false;
        };
        let Some(relation) = EdgeRelation::of(edge) else {
            return false;
        };
        let Some((from, to)) = self.card_tasks(&edge.from_node, &edge.to_node) else {
            return false;
        };
        self.remove_task_relation(from, relation.kind(), to, cx);
        true
    }

    /// The menu over a wire joining two task cards: what the arrow means.
    pub(super) fn render_relate_menu(
        &self,
        active: &OpenCanvas,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let Connection::Relate {
            source,
            target,
            x,
            y,
            ..
        } = &active.connection
        else {
            return None;
        };
        let library = self.library_state.snapshot()?;
        let title = |id: &str| {
            active
                .document
                .data
                .nodes
                .iter()
                .find(|node| node.id == id)
                .and_then(|node| task_for_node(library, node))
                .map_or_else(String::new, |task| task.title.clone())
        };
        let (from, to) = (title(&source.id), title(target));
        let mut position = active.viewport.position(*x, *y);
        let room = active.scroll.bounds().size;
        position.x = position
            .x
            .min((room.width - px(250.)).max(px(0.)))
            .max(px(0.));
        position.y = position
            .y
            .min((room.height - px(170.)).max(px(0.)))
            .max(px(0.));
        let choice = |id: &'static str, label: String, relation: Option<EdgeRelation>| {
            canvas_button(id, label, false)
                .debug_selector(move || id.to_owned())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.relate_wired_cards(relation, cx);
                }))
        };
        Some(
            div()
                .absolute()
                .left(position.x)
                .top(position.y)
                .occlude()
                .w(px(240.))
                .bg(rgb(PANEL))
                .border_1()
                .border_color(rgb(LINE))
                .p_2()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child("This arrow means"),
                )
                .child(choice(
                    "canvas-relate-blocks",
                    format!("{from} blocks {to}"),
                    Some(EdgeRelation::Blocks),
                ))
                .child(choice(
                    "canvas-relate-subtask",
                    format!("{to} is a sub-task"),
                    Some(EdgeRelation::Subtask),
                ))
                .child(choice(
                    "canvas-relate-related",
                    "They're related".into(),
                    Some(EdgeRelation::Related),
                ))
                .child(choice("canvas-relate-plain", "Just an arrow".into(), None))
                .child(
                    canvas_button("canvas-relate-cancel", "Cancel", false)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(active) = &mut this.canvas.active {
                                active.connection = Connection::Idle;
                            }
                            cx.notify();
                        })),
                ),
        )
    }
}

/// A wire's start and the card it ends on, kept while the relate menu asks
/// what the arrow means.
pub(super) fn relate(source: Source, target: String, side: Side, x: i64, y: i64) -> Connection {
    Connection::Relate {
        source,
        target,
        side,
        x,
        y,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use castle_runtime::{CanvasNode, CanvasNodeKind};

    fn task(id: &str) -> Task {
        Task {
            id: id.into(),
            ..Default::default()
        }
    }

    fn node(id: &str) -> CanvasNode {
        CanvasNode {
            id: id.into(),
            kind: CanvasNodeKind::File,
            x: 0,
            y: 0,
            width: 100,
            height: 100,
            properties: Default::default(),
        }
    }

    fn relation_edge(id: &str, from: &str, to: &str, relation: &str) -> CanvasEdge {
        let mut edge = CanvasEdge {
            id: id.into(),
            from_node: from.into(),
            to_node: to.into(),
            properties: Default::default(),
        };
        edge.properties.insert(RELATION_KEY.into(), relation.into());
        edge
    }

    #[test]
    fn relations_between_cards_become_arrows_once() {
        let mut design = task("design");
        let mut build = task("build");
        let launch = task("launch");
        design.parent_task_id = "launch".into();
        build.blocked_by_task_ids = vec!["design".into(), "elsewhere".into()];
        design.related_task_ids = vec!["build".into()];
        build.related_task_ids = vec!["design".into()];
        let data = JsonCanvas {
            nodes: vec![node("a"), node("b"), node("c"), node("d")],
            ..Default::default()
        };
        // `d` shows Design again; arrows join its first card only.
        let cards = [
            ("a", &launch),
            ("b", &design),
            ("c", &build),
            ("d", &design),
        ];
        let plan = plan_relation_edges(&data, &cards);
        assert!(plan.remove.is_empty());
        assert_eq!(
            plan.add,
            [
                ("a".into(), "b".into(), EdgeRelation::Subtask),
                ("b".into(), "c".into(), EdgeRelation::Blocks),
                ("c".into(), "b".into(), EdgeRelation::Related),
            ]
        );
    }

    #[test]
    fn arrows_for_relations_gone_from_the_library_are_removed() {
        let mut build = task("build");
        let design = task("design");
        build.related_task_ids = vec!["design".into()];
        let mut data = JsonCanvas {
            nodes: vec![node("a"), node("b")],
            ..Default::default()
        };
        data.edges = vec![
            relation_edge("old", "a", "b", "blocks"),
            relation_edge("kept", "b", "a", "related"),
            relation_edge("twin", "a", "b", "related"),
            CanvasEdge {
                id: "plain".into(),
                from_node: "a".into(),
                to_node: "b".into(),
                properties: Default::default(),
            },
        ];
        let plan = plan_relation_edges(&data, &[("a", &design), ("b", &build)]);
        assert_eq!(plan.remove, ["old", "twin"]);
        assert!(plan.add.is_empty());
    }
}

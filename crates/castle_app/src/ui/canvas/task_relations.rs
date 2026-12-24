//! Relation arrows between task cards. The tasks own their relations; a
//! canvas draws one arrow for each relation between two of its task cards,
//! and keeps those arrows in step with the library. Each arrow is a plain
//! JSON Canvas edge tagged with `castleRelation`, so other Canvas apps still
//! show it.

use std::collections::{HashMap, HashSet};

use castle_runtime::{AppSnapshot, CanvasEdge, JsonCanvas, Task, TaskRelationKind};
use gpui::Context;

use super::{
    CastleApp, OpenCanvas,
    connections::Connection,
    edges::canvas_color,
    task_cards::{face::status_ink, task_for_node},
};

pub(super) mod menu;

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

    /// The mark on the arrow, and beside its name in the menu.
    pub(super) fn glyph(self) -> &'static str {
        match self {
            Self::Blocks => "time",
            Self::Subtask => "diagram-tree",
            Self::Related => "link",
        }
    }

    /// Marks `edge` as an arrow for this relation.
    fn tag(self, edge: &mut CanvasEdge) {
        let end = if self == Self::Related {
            "none"
        } else {
            "arrow"
        };
        for (key, value) in [
            ("fromEnd", "none"),
            ("toEnd", end),
            (RELATION_KEY, self.name()),
        ] {
            edge.properties.insert(key.into(), value.into());
        }
        // Castle colours the arrow by status. Other Canvas apps show this.
        if self == Self::Blocks {
            edge.properties.insert("color".into(), "2".into());
        } else {
            edge.properties.remove("color");
        }
    }

    /// The relation from the arrow's end task's side.
    fn reversed(self) -> TaskRelationKind {
        match self {
            Self::Blocks => TaskRelationKind::BlockedBy,
            Self::Subtask => TaskRelationKind::Parent,
            Self::Related => TaskRelationKind::Related,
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

/// The colours of an arrow leaving a task: that of its status, and at the far
/// end the same, or the other task's for a relation without a direction. An
/// arrow the user coloured keeps its colour unless it is a relation.
pub(super) fn arrow_inks(
    edge: &CanvasEdge,
    from: Option<&Task>,
    to: Option<&Task>,
) -> Option<(u32, u32)> {
    let relation = EdgeRelation::of(edge);
    if relation.is_none() && edge.properties.contains_key("color") {
        return None;
    }
    let start = status_ink(from?.status);
    let end = match (relation, to) {
        (Some(EdgeRelation::Related), Some(to)) => status_ink(to.status),
        _ => start,
    };
    Some((start, end))
}

/// The colour an arrow has without a task to take it from.
pub(super) fn plain_ink(edge: &CanvasEdge) -> u32 {
    let color = edge
        .properties
        .get("color")
        .and_then(|value| value.as_str());
    canvas_color(color, 0x717171)
}

/// Turns `edge` around, keeping the sides it meets each card on.
fn turn(edge: &mut CanvasEdge) {
    std::mem::swap(&mut edge.from_node, &mut edge.to_node);
    let sides = ["fromSide", "toSide"].map(|key| edge.properties.remove(key));
    for (key, side) in ["toSide", "fromSide"].into_iter().zip(sides) {
        if let Some(side) = side {
            edge.properties.insert(key.into(), side);
        }
    }
}

impl OpenCanvas {
    /// Applies `plan`. An arrow whose relation changed becomes the new one in
    /// place, so it keeps its label and stays selected. A new arrow names no
    /// sides, so it follows the cards as they move.
    fn apply_relation_plan(&mut self, plan: RelationPlan) {
        let mut gone = plan.remove.into_iter().collect::<HashSet<_>>();
        for (from, to, relation) in plan.add {
            let relating = self.relating.as_deref();
            let reused = self.document.data.edges.iter_mut().find(|edge| {
                let free = gone.contains(&edge.id)
                    || (relating == Some(&edge.id) && EdgeRelation::of(edge).is_none());
                free && ((edge.from_node == from && edge.to_node == to)
                    || (edge.from_node == to && edge.to_node == from))
            });
            if let Some(edge) = reused {
                gone.remove(&edge.id);
                if edge.from_node != from {
                    turn(edge);
                }
                relation.tag(edge);
                continue;
            }
            let mut edge = CanvasEdge {
                id: self.new_edge_id("relation"),
                from_node: from,
                to_node: to,
                properties: Default::default(),
            };
            relation.tag(&mut edge);
            self.document.data.edges.push(edge);
        }
        self.relating = None;
        self.document
            .data
            .edges
            .retain(|edge| !gone.contains(&edge.id));
        if self
            .selected_edge
            .as_ref()
            .is_some_and(|id| gone.contains(id))
        {
            self.selected_edge = None;
            self.value = None;
            self.relation_menu = None;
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

    /// Makes the arrow `edge_id` mean `relation`, the other way around when
    /// `swap`, or leaves a plain arrow in place of the relation.
    fn change_edge_relation(
        &mut self,
        edge_id: &str,
        relation: Option<EdgeRelation>,
        swap: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(edge) = self.canvas.active.as_ref().and_then(|active| {
            let edges = &active.document.data.edges;
            edges.iter().find(|edge| edge.id == edge_id).cloned()
        }) else {
            return;
        };
        let current = EdgeRelation::of(&edge);
        if current == relation && !swap {
            return;
        }
        let Some((from, to)) = self
            .card_tasks(&edge.from_node, &edge.to_node)
            .filter(|(from, _)| self.task_editable(from))
        else {
            return;
        };
        match (current, relation) {
            (Some(current), Some(next)) => {
                let next = if swap { next.reversed() } else { next.kind() };
                self.change_task_relation(from, to, current.kind(), next, cx);
            }
            (None, Some(next)) => {
                if let Some(active) = &mut self.canvas.active {
                    active.relating = Some(edge.id);
                }
                self.add_task_relation(from, next.kind(), to, cx);
            }
            (Some(current), None) => {
                if let Some(active) = &mut self.canvas.active {
                    active.remember();
                    let edges = &mut active.document.data.edges;
                    if let Some(edge) = edges.iter_mut().find(|edge| edge.id == edge_id) {
                        edge.properties.remove(RELATION_KEY);
                        edge.properties.remove("color");
                    }
                }
                self.change_canvas(cx);
                self.remove_task_relation(from, current.kind(), to, cx);
            }
            (None, None) => {}
        }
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
    #[test]
    fn arrows_take_the_colour_of_the_task_they_leave() {
        let mut design = task("design");
        design.status = castle_runtime::TaskStatus::InProgress;
        let build = task("build");
        let (busy, waiting) = (status_ink(design.status), status_ink(build.status));
        assert_ne!(busy, waiting);
        let inks = |edge: &CanvasEdge| arrow_inks(edge, Some(&design), Some(&build));

        let mut blocks = relation_edge("one", "a", "b", "blocks");
        blocks.properties.insert("color".into(), "2".into());
        assert_eq!(inks(&blocks), Some((busy, busy)));
        // Neither task leads a related pair, so each end shows its own.
        let related = relation_edge("two", "a", "b", "related");
        assert_eq!(inks(&related), Some((busy, waiting)));

        // An arrow without a relation keeps the colour picked for it.
        let mut plain = blocks.clone();
        plain.properties.remove(RELATION_KEY);
        assert_eq!(inks(&plain), None);
        plain.properties.remove("color");
        assert_eq!(inks(&plain), Some((busy, busy)));
        assert_eq!(arrow_inks(&plain, None, Some(&build)), None);
    }
}

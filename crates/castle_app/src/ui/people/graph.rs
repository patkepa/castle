//! Filter the snapshot once. The simulation and the renderer use the same
//! node order, including when a hidden department redirects an edge.
use super::{
    Edge, Kind, PeopleState, RelationshipNode, RelationshipView, matches_query,
    presentation::{Shape, roomy_zoom},
};
use gpui::SharedString;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Connection>,
    query: String,
    people_only: bool,
    pub first_match: Option<String>,
    pub match_count: usize,
    /// The zoom from which there is room for every name.
    pub roomy_zoom: f32,
}

pub(super) struct Node {
    pub index: usize,
    // Click, drag, hover, menus and accessibility all capture these on redraw.
    pub id: SharedString,
    pub label: SharedString,
    pub element_id: SharedString,
    pub matched: bool,
    /// The stone its name is on.
    pub shape: Shape,
}

pub(super) struct Connection {
    pub index: usize,
    // Positions in Graph::nodes, not in the unfiltered snapshot.
    pub source: usize,
    pub target: usize,
}

impl Graph {
    pub fn new(
        view: &RelationshipView,
        people: &PeopleState,
        shape: impl Fn(&RelationshipNode, &SharedString) -> Shape,
    ) -> Self {
        let mut nodes = Vec::new();
        let mut slots = HashMap::new();
        for (index, node) in view.nodes.iter().enumerate() {
            if people.node_visible(node) {
                slots.insert(node.id.as_str(), nodes.len());
                // A name is measured and drawn as a single line.
                let label = node.label.replace(['\n', '\r'], " ").into();
                nodes.push(Node {
                    index,
                    id: node.id.as_str().into(),
                    shape: shape(node, &label),
                    label,
                    element_id: format!("people-graph-node-{}", node.id).into(),
                    matched: false,
                });
            }
        }
        let parents = view
            .edges
            .iter()
            .filter(|edge| edge.kind == Edge::Department)
            .map(|edge| (edge.target.as_str(), edge.source.as_str()))
            .collect::<HashMap<_, _>>();
        let edges = view
            .edges
            .iter()
            .enumerate()
            .filter_map(|(index, edge)| {
                let draw = match edge.kind {
                    Edge::PersonRelation => people.show_relations,
                    Edge::NoteLink => people.show_links,
                    Edge::Department => people.show_connections && people.show_departments,
                    _ => people.show_connections,
                };
                if !draw {
                    return None;
                }
                let mut source = edge.source.as_str();
                if !people.show_departments && edge.kind == Edge::Person {
                    source = parents.get(source).copied().unwrap_or(source);
                }
                Some(Connection {
                    index,
                    source: *slots.get(source)?,
                    target: *slots.get(edge.target.as_str())?,
                })
            })
            .collect();
        let shapes = nodes.iter().map(|node| node.shape);
        Self {
            roomy_zoom: roomy_zoom(shapes, (view.width, view.height)),
            nodes,
            edges,
            ..Self::default()
        }
    }

    pub fn searching(&self) -> bool {
        !self.query.is_empty()
    }

    /// The biggest stone in the graph.
    pub fn largest(&self) -> Shape {
        self.nodes.iter().fold(Shape::default(), |most, node| {
            Shape::new(
                most.width.max(node.shape.width),
                most.height.max(node.shape.height),
            )
        })
    }

    pub fn search(&mut self, view: &RelationshipView, query: &str, people_only: bool) {
        if self.query == query && self.people_only == people_only {
            return;
        }
        self.people_only = people_only;
        query.clone_into(&mut self.query);
        let query = query.to_lowercase();
        for node in &mut self.nodes {
            node.matched = !query.is_empty() && matches_query(&view.nodes[node.index], &query);
        }
        // Split's sidebar counts people and opens the first alphabetically.
        // The full graph also searches groups and uses their graph order.
        let mut results = self
            .nodes
            .iter()
            .filter(|node| query.is_empty() || node.matched)
            .map(|node| &view.nodes[node.index])
            .filter(|node| !people_only || node.kind == Kind::Person);
        self.match_count = results.clone().count();
        let first = if query.is_empty() {
            None
        } else if people_only {
            results.min_by(|a, b| castle_runtime::locale_compare(&a.label, &b.label))
        } else {
            results.next()
        };
        self.first_match = first.map(|node| node.id.clone());
    }
}

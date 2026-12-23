use std::collections::{HashMap, HashSet};

use castle_runtime::{
    RelationshipEdgeKind as Edge, RelationshipNode, RelationshipNodeKind as Kind, RelationshipView,
};

pub(super) struct RelationshipIndex<'a> {
    pub nodes: HashMap<&'a str, &'a RelationshipNode>,
    pub children: HashMap<&'a str, Vec<&'a RelationshipNode>>,
    pub peers: HashSet<&'a str>,
    pub note_links: usize,
}

impl<'a> RelationshipIndex<'a> {
    pub fn new(view: &'a RelationshipView, hierarchy: bool, selected: Option<&str>) -> Self {
        let nodes = view
            .nodes
            .iter()
            .map(|node| (node.id.as_str(), node))
            .collect::<HashMap<_, _>>();
        let mut children = HashMap::<_, Vec<_>>::new();
        let mut peers = HashSet::new();
        let mut note_links = 0;
        if hierarchy || selected.is_some() {
            for edge in &view.edges {
                let (source, target) = (edge.source.as_str(), edge.target.as_str());
                let other = if selected == Some(source) {
                    Some(target)
                } else if selected == Some(target) {
                    Some(source)
                } else {
                    None
                };
                if let Some(other) = other {
                    peers.insert(other);
                    note_links += usize::from(edge.kind == Edge::NoteLink);
                }
                if hierarchy
                    && matches!(
                        edge.kind,
                        Edge::Category | Edge::Company | Edge::Department | Edge::Person
                    )
                    && let Some(node) = nodes.get(target)
                {
                    children.entry(source).or_default().push(*node);
                }
            }
        }
        for children in children.values_mut() {
            children
                .sort_by(|left, right| castle_runtime::locale_compare(&left.label, &right.label));
        }
        Self {
            nodes,
            children,
            peers,
            note_links,
        }
    }

    pub fn children_of(&self, id: &str) -> &[&'a RelationshipNode] {
        self.children.get(id).map_or(&[], Vec::as_slice)
    }
}

pub(super) fn matches_query(node: &RelationshipNode, query: &str) -> bool {
    query.is_empty()
        || [
            node.label.as_str(),
            &node.category_label,
            &node.relation_label,
            &node.alignment_label,
            &node.known_from_label,
            &node.department_label,
            &node.status,
            &node.tags.join(" "),
        ]
        .join(" ")
        .to_lowercase()
        .contains(query)
}

pub(super) fn people<'a>(
    view: &'a RelationshipView,
    excluded: &HashSet<String>,
    query: &str,
) -> Vec<&'a RelationshipNode> {
    let mut people = view
        .nodes
        .iter()
        .filter(|node| {
            node.kind == Kind::Person
                && visible_category(node, excluded)
                && matches_query(node, query)
        })
        .collect::<Vec<_>>();
    people.sort_by(|left, right| castle_runtime::locale_compare(&left.label, &right.label));
    people
}

pub(super) fn visible_category(node: &RelationshipNode, excluded: &HashSet<String>) -> bool {
    node.kind == Kind::Root || node.category_ids.iter().any(|id| !excluded.contains(id))
}

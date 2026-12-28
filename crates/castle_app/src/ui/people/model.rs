use std::collections::{HashMap, HashSet};

use castle_runtime::{
    RelationshipEdgeKind as Edge, RelationshipNode, RelationshipNodeKind as Kind, RelationshipView,
};

#[derive(Default)]
pub(super) struct RelationshipIndex<'a> {
    pub nodes: HashMap<&'a str, &'a RelationshipNode>,
    pub children: HashMap<&'a str, Vec<&'a RelationshipNode>>,
    pub peers: HashSet<&'a str>,
}

impl<'a> RelationshipIndex<'a> {
    pub fn new(view: &'a RelationshipView, hierarchy: bool, selected: Option<&str>) -> Self {
        if !hierarchy && selected.is_none() {
            return Self::default();
        }
        let nodes = view
            .nodes
            .iter()
            .map(|node| (node.id.as_str(), node))
            .collect::<HashMap<_, _>>();
        // The details of a group say what is around it and who is in it.
        let hierarchy = hierarchy
            || selected
                .and_then(|id| nodes.get(id))
                .is_some_and(|node| node.kind != Kind::Person);
        let mut children = HashMap::<_, Vec<_>>::new();
        let mut peers = HashSet::new();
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
        for children in children.values_mut() {
            children
                .sort_by(|left, right| castle_runtime::locale_compare(&left.label, &right.label));
        }
        Self {
            nodes,
            children,
            peers,
        }
    }

    pub fn children_of(&self, id: &str) -> &[&'a RelationshipNode] {
        self.children.get(id).map_or(&[], Vec::as_slice)
    }

    pub fn parent_of(&self, id: &str) -> Option<&'a RelationshipNode> {
        let mut groups = self.children.iter();
        let (parent, _) =
            groups.find(|(_, children)| children.iter().any(|child| child.id == id))?;
        self.nodes.get(parent).copied()
    }

    /// Everyone in a group or in one below it, by name.
    pub fn people_in(&self, id: &str) -> Vec<&'a RelationshipNode> {
        let mut people = HashMap::new();
        let mut groups = vec![id];
        while let Some(group) = groups.pop() {
            for node in self.children_of(group) {
                if node.kind == Kind::Person {
                    people.insert(node.id.as_str(), *node);
                } else {
                    groups.push(&node.id);
                }
            }
        }
        by_name(people.into_values())
    }

    /// The people the selected one is connected to, by name.
    pub fn contacts(&self) -> Vec<&'a RelationshipNode> {
        let peers = self
            .peers
            .iter()
            .filter_map(|id| self.nodes.get(id).copied());
        by_name(peers.filter(|node| node.kind == Kind::Person))
    }
}

fn by_name<'a>(people: impl Iterator<Item = &'a RelationshipNode>) -> Vec<&'a RelationshipNode> {
    let mut people = people.collect::<Vec<_>>();
    people.sort_by(|left, right| castle_runtime::locale_compare(&left.label, &right.label));
    people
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
    by_name(view.nodes.iter().filter(|node| {
        node.kind == Kind::Person && visible_category(node, excluded) && matches_query(node, query)
    }))
}

pub(super) fn visible_category(node: &RelationshipNode, excluded: &HashSet<String>) -> bool {
    node.kind == Kind::Root || node.category_ids.iter().any(|id| !excluded.contains(id))
}

//! World-space broad phase for cards and connections. Viewport changes only query
//! the tree. The renderer still performs exact clipping and preserves file order.
use super::{OpenCanvas, geometry::Rect};
use std::collections::HashMap;

#[derive(Clone, Copy)]
struct Extent {
    min: [f64; 2],
    max: [f64; 2],
}

impl From<Rect> for Extent {
    fn from(r: Rect) -> Self {
        Self {
            min: [r.x as f64, r.y as f64],
            max: [(r.x + r.width) as f64, (r.y + r.height) as f64],
        }
    }
}

impl Extent {
    fn union(mut self, other: Self) -> Self {
        for axis in 0..2 {
            self.min[axis] = self.min[axis].min(other.min[axis]);
            self.max[axis] = self.max[axis].max(other.max[axis]);
        }
        self
    }

    fn overlaps(self, other: Self) -> bool {
        (0..2).all(|axis| self.min[axis] <= other.max[axis] && self.max[axis] >= other.min[axis])
    }
}

#[derive(Clone, Copy)]
enum Item {
    Node(usize),
    Edge(usize),
}

struct Entry {
    bounds: Extent,
    item: Item,
}

enum Branch {
    Leaf(Vec<Entry>),
    Split(Box<Tree>, Box<Tree>),
}

struct Tree {
    bounds: Extent,
    branch: Branch,
}

impl Tree {
    fn build(mut entries: Vec<Entry>) -> Option<Self> {
        let bounds = entries.iter().map(|e| e.bounds).reduce(Extent::union)?;
        let branch = if entries.len() <= 16 {
            Branch::Leaf(entries)
        } else {
            let axis = usize::from(bounds.max[1] - bounds.min[1] > bounds.max[0] - bounds.min[0]);
            let middle = entries.len() / 2;
            entries.select_nth_unstable_by(middle, |a, b| {
                let center = |e: &Entry| e.bounds.min[axis] + e.bounds.max[axis];
                center(a).total_cmp(&center(b))
            });
            let right = entries.split_off(middle);
            Branch::Split(
                Box::new(Self::build(entries).unwrap()),
                Box::new(Self::build(right).unwrap()),
            )
        };
        Some(Self { bounds, branch })
    }

    fn query(&self, area: Extent, nodes: &mut Vec<usize>, edges: &mut Vec<usize>) {
        if !self.bounds.overlaps(area) {
            return;
        }
        match &self.branch {
            Branch::Leaf(entries) => {
                for entry in entries.iter().filter(|e| e.bounds.overlaps(area)) {
                    match entry.item {
                        Item::Node(i) => nodes.push(i),
                        Item::Edge(i) => edges.push(i),
                    }
                }
            }
            Branch::Split(left, right) => {
                left.query(area, nodes, edges);
                right.query(area, nodes, edges);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct SpatialIndex {
    revision: Option<(u64, usize, usize)>,
    tree: Option<Tree>,
    endpoints: Vec<Option<(usize, usize)>>,
    node_ids: HashMap<String, usize>,
}

impl SpatialIndex {
    pub(super) fn candidates(&mut self, canvas: &OpenCanvas) -> (Vec<usize>, Vec<usize>) {
        let data = &canvas.document.data;
        let revision = (canvas.change, data.nodes.len(), data.edges.len());
        if self.revision != Some(revision) {
            self.node_ids = data
                .nodes
                .iter()
                .enumerate()
                .map(|(i, node)| (node.id.clone(), i))
                .collect();
            let mut entries: Vec<_> = data
                .nodes
                .iter()
                .enumerate()
                .map(|(i, node)| Entry {
                    bounds: Rect::from(node).into(),
                    item: Item::Node(i),
                })
                .collect();
            self.endpoints = data
                .edges
                .iter()
                .map(|edge| {
                    Some((
                        *self.node_ids.get(&edge.from_node)?,
                        *self.node_ids.get(&edge.to_node)?,
                    ))
                })
                .collect();
            for (i, pair) in self.endpoints.iter().enumerate() {
                if let Some((a, b)) = pair {
                    // Both endpoints can be outside the viewport while their edge crosses it.
                    let bounds = entries[*a].bounds.union(entries[*b].bounds);
                    entries.push(Entry {
                        bounds,
                        item: Item::Edge(i),
                    });
                }
            }
            self.tree = Tree::build(entries);
            self.revision = Some(revision);
        }
        let room = canvas.scroll.bounds().size;
        if canvas.drag.is_some()
            || canvas.initial_fit
            || room.width <= gpui::px(0.)
            || room.height <= gpui::px(0.)
        {
            return (
                (0..data.nodes.len()).collect(),
                (0..data.edges.len()).collect(),
            );
        }
        let view = canvas.viewport;
        // A control point extends at most 180 world units beyond an anchor,
        // and a label another 125. Hit testing adds a screen-space tolerance.
        let margin = 305. + 8. / view.zoom;
        let area = Extent {
            min: [view.x - margin, view.y - margin],
            max: [
                view.x + f32::from(room.width) as f64 / view.zoom + margin,
                view.y + f32::from(room.height) as f64 / view.zoom + margin,
            ],
        };
        let (mut nodes, mut edges) = (Vec::new(), Vec::new());
        if let Some(tree) = &self.tree {
            tree.query(area, &mut nodes, &mut edges);
        }
        if canvas.inline_text {
            nodes.extend(
                canvas
                    .selected
                    .iter()
                    .filter_map(|id| self.node_ids.get(id))
                    .copied(),
            );
        }
        nodes.sort_unstable();
        nodes.dedup();
        edges.sort_unstable();
        (nodes, edges)
    }

    pub(super) fn endpoints(&self, edge: usize) -> Option<(usize, usize)> {
        self.endpoints[edge]
    }
}

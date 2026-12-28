use std::collections::HashMap;

use castle_runtime::{RelationshipEdgeKind as Edge, RelationshipNode, RelationshipNodeKind};

const MIN_ENERGY: f32 = 0.008;
const LEAF_CAPACITY: usize = 8;
const MAX_TREE_DEPTH: u8 = 12;

type Positions = HashMap<String, (f32, f32)>;

#[derive(Default)]
pub(super) struct Simulation {
    bodies: Vec<Body>,
    index: HashMap<String, usize>,
    springs: Vec<Spring>,
    force: Vec<Vector>,
    bounds: Vector,
    energy: f32,
}

struct Body {
    id: String,
    position: Vector,
    velocity: Vector,
    radius: f32,
    /// Half of the room its stone needs. No other stone may be in it.
    room: Vector,
    center_weight: f32,
}

#[derive(PartialEq)]
struct Spring {
    source: usize,
    target: usize,
    length: f32,
}

impl Simulation {
    pub fn reconcile<'a>(
        &mut self,
        size: (f32, f32),
        nodes: impl Iterator<Item = (&'a RelationshipNode, (f32, f32))> + Clone,
        edges: impl Iterator<Item = (usize, usize, Edge)>,
    ) {
        let springs = edges
            .filter_map(|(source, target, kind)| {
                (source != target).then_some(Spring {
                    source,
                    target,
                    length: 180.
                        * match kind {
                            Edge::Category => 1.22,
                            Edge::Company => 0.96,
                            Edge::Department => 0.82,
                            Edge::PersonRelation => 1.35,
                            Edge::NoteLink => 1.55,
                            Edge::Person => 0.88,
                        },
                })
            })
            .collect::<Vec<_>>();
        // A new library snapshot often changes only note content. Keep a
        // settled layout asleep unless its bodies, bounds or springs changed.
        if (self.bounds.x, self.bounds.y) == size
            && self.springs == springs
            && self
                .bodies
                .iter()
                .map(|body| (&body.id, (body.room.x, body.room.y)))
                .eq(nodes.clone().map(|(node, room)| (&node.id, room)))
        {
            return;
        }
        self.springs = springs;
        self.bounds = Vector::new(size.0, size.1);
        let mut previous = std::mem::take(&mut self.bodies)
            .into_iter()
            .map(|body| (body.id.clone(), body))
            .collect::<HashMap<_, _>>();
        self.index.clear();
        let center = self.bounds * 0.5;
        for (node, room) in nodes {
            let slot = self.bodies.len();
            self.index.insert(node.id.clone(), slot);
            let mut body = previous.remove(&node.id).unwrap_or_else(|| {
                    let root = node.kind == RelationshipNodeKind::Root;
                    let hash = node
                        .id
                        .encode_utf16()
                        .fold(0i32, |hash, ch| {
                            hash.wrapping_mul(31).wrapping_add(i32::from(ch))
                        })
                        .unsigned_abs();
                    let x = center.x + (node.x - center.x) * 0.78 + ((hash % 17) as f32 - 8.) * 1.6;
                    let y = center.y
                        + (node.y - center.y) * 0.86
                        + (((hash >> 4) % 17) as f32 - 8.) * 1.6;
                    Body {
                        id: node.id.clone(),
                        position: if root { center } else { Vector::new(x, y) },
                        velocity: Vector::default(),
                        radius: node_radius(node.kind),
                        room: Vector::default(),
                        center_weight: if root { 4.8 } else { 1. },
                    }
                });
            body.room = Vector::new(room.0, room.1);
            self.bodies.push(body);
        }
        self.force.resize(self.bodies.len(), Vector::default());
        self.reheat();
    }

    pub fn slot(&self, id: &str) -> Option<usize> {
        self.index.get(id).copied()
    }

    pub fn position(&self, id: &str) -> Option<(f32, f32)> {
        let p = self.bodies[self.slot(id)?].position;
        Some((p.x, p.y))
    }

    pub fn positions(&self, pinned: &Positions) -> impl Iterator<Item = (f32, f32)> {
        self.bodies.iter().map(|body| {
            pinned
                .get(&body.id)
                .copied()
                .unwrap_or((body.position.x, body.position.y))
        })
    }

    pub fn extent(&self, pinned: &Positions) -> Option<((f32, f32), (f32, f32))> {
        if self.bodies.is_empty() {
            return None;
        }
        let mut min = Vector::new(f32::INFINITY, f32::INFINITY);
        let mut max = Vector::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
        for (body, (x, y)) in self.bodies.iter().zip(self.positions(pinned)) {
            min.x = min.x.min(x - body.radius);
            min.y = min.y.min(y - body.radius);
            max.x = max.x.max(x + body.radius);
            max.y = max.y.max(y + body.radius);
        }
        Some(((min.x, min.y), (max.x, max.y)))
    }

    pub fn reheat(&mut self) {
        self.energy = 1.;
    }

    pub fn active(&self) -> bool {
        self.bodies.len() > 1 && self.energy >= MIN_ENERGY
    }

    pub fn step(&mut self, pinned: &Positions, grabbed: Option<(&str, f32, f32)>) {
        if !self.active() {
            return;
        }
        let fixed = |id: &str| {
            pinned.get(id).copied().or_else(|| {
                grabbed
                    .filter(|(grabbed_id, _, _)| id == *grabbed_id)
                    .map(|(_, x, y)| (x, y))
            })
        };
        for body in &mut self.bodies {
            if let Some((x, y)) = fixed(&body.id) {
                body.position = Vector::new(x, y);
                body.velocity = Vector::default();
            }
        }

        let tree = Quad::build(
            &self.bodies,
            (0..self.bodies.len()).collect(),
            Vector::default(),
            self.bounds.x.max(self.bounds.y),
            0,
        );
        let center = self.bounds * 0.5;
        for (index, body) in self.bodies.iter().enumerate() {
            self.force[index] = tree.repulsion(index, &self.bodies)
                + (center - body.position) * ((0.22 * 0.0022) * body.center_weight);
        }
        for spring in &self.springs {
            let delta = self.bodies[spring.target].position - self.bodies[spring.source].position;
            let (direction, length) = delta.direction_and_length(spring.source, spring.target);
            let acceleration =
                direction * ((length - spring.length) * (0.9 * 0.021)).clamp(-18., 18.);
            self.force[spring.source] += acceleration;
            self.force[spring.target] += acceleration * -1.;
        }
        let held = self
            .bodies
            .iter()
            .map(|body| fixed(&body.id).is_some())
            .collect::<Vec<_>>();
        for ((body, force), held) in self.bodies.iter_mut().zip(&self.force).zip(&held) {
            if *held {
                continue;
            }
            body.velocity = (body.velocity + *force * self.energy) * 0.84;
            body.velocity = body.velocity.limited(9.);
            let point = body.position + body.velocity;
            let radius = body.radius.min(self.bounds.x.min(self.bounds.y) * 0.25);
            body.position = Vector::new(
                point.x.clamp(radius, self.bounds.x - radius),
                point.y.clamp(radius, self.bounds.y - radius),
            );
        }
        self.make_room(&held);
        self.energy *= 0.987;
    }

    /// Moves stones apart that lie on each other, the shorter way out. Each
    /// step takes them half of the way, so they glide.
    fn make_room(&mut self, held: &[bool]) {
        let left = |body: &Body| body.position.x - body.room.x;
        let mut order = (0..self.bodies.len()).collect::<Vec<_>>();
        order.sort_by(|&a, &b| left(&self.bodies[a]).total_cmp(&left(&self.bodies[b])));
        for (rank, &a) in order.iter().enumerate() {
            for &b in &order[rank + 1..] {
                let (first, second) = (&self.bodies[a], &self.bodies[b]);
                if left(second) >= first.position.x + first.room.x {
                    break;
                }
                let apart = second.position - first.position;
                let lack = Vector::new(
                    first.room.x + second.room.x - apart.x.abs(),
                    first.room.y + second.room.y - apart.y.abs(),
                );
                if lack.x <= 0. || lack.y <= 0. {
                    continue;
                }
                let way = |apart: f32| if apart < 0. { -0.5 } else { 0.5 };
                let push = if lack.x < lack.y {
                    Vector::new(lack.x * way(apart.x), 0.)
                } else {
                    Vector::new(0., lack.y * way(apart.y))
                };
                let (first, second) = match (held[a], held[b]) {
                    (true, true) => continue,
                    (true, false) => (0., 1.),
                    (false, true) => (-1., 0.),
                    (false, false) => (-0.5, 0.5),
                };
                self.bodies[a].position += push * first;
                self.bodies[b].position += push * second;
            }
        }
    }
}

pub(super) fn node_radius(kind: RelationshipNodeKind) -> f32 {
    match kind {
        RelationshipNodeKind::Root => 22.,
        RelationshipNodeKind::Category => 13.,
        RelationshipNodeKind::Company => 9.,
        RelationshipNodeKind::Department => 7.,
        RelationshipNodeKind::Person => 5.2,
    }
}

struct Quad {
    origin: Vector,
    size: f32,
    sum: Vector,
    mass: usize,
    children: [Option<Box<Quad>>; 4],
    leaf: Vec<usize>,
}

impl Quad {
    fn build(bodies: &[Body], ids: Vec<usize>, origin: Vector, size: f32, depth: u8) -> Self {
        let mass = ids.len();
        let sum = ids
            .iter()
            .fold(Vector::default(), |acc, &id| acc + bodies[id].position);
        let mut children = [None, None, None, None];
        let mut leaf = Vec::new();
        if mass <= LEAF_CAPACITY || depth >= MAX_TREE_DEPTH {
            leaf = ids;
        } else {
            let half = size / 2.;
            let mut buckets: [Vec<usize>; 4] = std::array::from_fn(|_| Vec::new());
            for id in ids {
                let delta = bodies[id].position - origin;
                let index = usize::from(delta.x >= half) + 2 * usize::from(delta.y >= half);
                buckets[index].push(id);
            }
            for (index, ids) in buckets
                .into_iter()
                .enumerate()
                .filter(|(_, ids)| !ids.is_empty())
            {
                let offset = Vector::new(
                    if index & 1 == 0 { 0. } else { half },
                    if index & 2 == 0 { 0. } else { half },
                );
                children[index] = Some(Box::new(Self::build(
                    bodies,
                    ids,
                    origin + offset,
                    half,
                    depth + 1,
                )));
            }
        }
        Self {
            origin,
            size,
            sum,
            mass,
            children,
            leaf,
        }
    }

    fn repulsion(&self, index: usize, bodies: &[Body]) -> Vector {
        let source = &bodies[index];
        let center = self.sum * (self.mass as f32).recip();
        let delta = source.position - center;
        let relative = source.position - self.origin;
        let contains =
            (0. ..=self.size).contains(&relative.x) && (0. ..=self.size).contains(&relative.y);
        if !contains && (self.size * 1.25).powi(2) < delta.norm_squared() {
            return repel(delta, self.mass as f32, 0., index, 0);
        }
        if self.leaf.len() > LEAF_CAPACITY {
            let own = self.leaf.binary_search(&index).is_ok();
            let mass = self.mass - usize::from(own);
            let sum = if own {
                self.sum - source.position
            } else {
                self.sum
            };
            return repel(
                source.position - sum * (mass as f32).recip(),
                mass as f32,
                source.radius * 2.,
                index,
                self.leaf[0],
            );
        }
        if !self.leaf.is_empty() {
            return self.leaf.iter().filter(|&&other| other != index).fold(
                Vector::default(),
                |acc, &other| {
                    let target = &bodies[other];
                    acc + repel(
                        source.position - target.position,
                        1.,
                        source.radius + target.radius,
                        index,
                        other,
                    )
                },
            );
        }
        self.children
            .iter()
            .flatten()
            .fold(Vector::default(), |acc, cell| {
                acc + cell.repulsion(index, bodies)
            })
    }
}

fn repel(delta: Vector, mass: f32, separation: f32, source: usize, target: usize) -> Vector {
    let (direction, distance) = delta.direction_and_length(source, target);
    let force = (180. * 5.4) * mass / (distance * distance).max(110.);
    let collision = (separation + 8. - distance).max(0.) * 0.16;
    direction * (force + collision).min(24.)
}

#[derive(Clone, Copy, Default)]
struct Vector {
    x: f32,
    y: f32,
}

impl Vector {
    fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    fn norm_squared(self) -> f32 {
        self.x * self.x + self.y * self.y
    }

    fn direction_and_length(self, source: usize, target: usize) -> (Self, f32) {
        let length = self.norm_squared().sqrt();
        if length > 0.001 {
            (self * length.recip(), length)
        } else {
            let angle = ((source.min(target) * 13 + source.max(target) * 11) % 360) as f32;
            let sign = if source < target { 1. } else { -1. };
            (
                Self::new(angle.to_radians().cos(), angle.to_radians().sin()) * sign,
                0.,
            )
        }
    }

    fn limited(self, max: f32) -> Self {
        let squared = self.norm_squared();
        if squared <= max * max {
            self
        } else {
            self * (max / squared.sqrt())
        }
    }
}

impl std::ops::Add for Vector {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl std::ops::AddAssign for Vector {
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}

impl std::ops::Sub for Vector {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl std::ops::Mul<f32> for Vector {
    type Output = Self;
    fn mul(self, scale: f32) -> Self {
        Self::new(self.x * scale, self.y * scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn simulation(positions: &[(f32, f32)]) -> Simulation {
        let bounds = Vector::new(1200., 800.);
        let bodies = positions
            .iter()
            .enumerate()
            .map(|(index, &(x, y))| Body {
                id: index.to_string(),
                position: Vector::new(x, y),
                velocity: Vector::default(),
                radius: 8.,
                room: Vector::default(),
                center_weight: 1.,
            })
            .collect::<Vec<_>>();
        let index = bodies
            .iter()
            .enumerate()
            .map(|(i, body)| (body.id.clone(), i))
            .collect();
        Simulation {
            index,
            bodies,
            bounds,
            energy: 1.,
            force: vec![Vector::default(); positions.len()],
            ..Simulation::default()
        }
    }

    #[test]
    fn springs_move_free_nodes_while_pins_hold_and_energy_settles() {
        let mut layout = simulation(&[(240., 400.), (900., 400.)]);
        layout.springs.push(Spring {
            source: 0,
            target: 1,
            length: 180.,
        });
        let pins = HashMap::from([("0".to_owned(), (300., 400.))]);
        while layout.active() {
            layout.step(&pins, None);
            assert_eq!(layout.position("0"), Some((300., 400.)));
        }
        let settled = layout.position("1").unwrap();
        assert!(settled.0 < 620.);
        layout.step(&pins, None);
        assert_eq!(layout.position("1"), Some(settled));
        layout.reheat();
        assert!(layout.active());
    }

    #[test]
    fn stones_end_up_beside_each_other() {
        let mut layout = simulation(&[(600., 400.), (610., 404.), (590., 398.), (640., 400.)]);
        for body in &mut layout.bodies {
            body.room = Vector::new(80., 25.);
        }
        let pins = HashMap::from([("0".to_owned(), (600., 400.))]);
        while layout.active() {
            layout.step(&pins, None);
        }
        assert_eq!(layout.position("0"), Some((600., 400.)));
        for (index, first) in layout.bodies.iter().enumerate() {
            for second in &layout.bodies[index + 1..] {
                let apart = second.position - first.position;
                assert!(
                    apart.x.abs() > 159. || apart.y.abs() > 49.,
                    "{} and {} lie on each other",
                    first.id,
                    second.id
                );
            }
        }
    }

    #[test]
    fn coincident_nodes_spread_without_producing_invalid_positions() {
        let mut layout = simulation(&[(600., 400.); 48]);
        let pins = HashMap::from([("0".to_owned(), (600., 400.))]);
        layout.step(&pins, None);
        assert_eq!(layout.position("0"), Some((600., 400.)));
        assert_ne!(layout.position("1"), Some((600., 400.)));
        for _ in 0..24 {
            layout.step(&pins, None);
        }
        for body in layout.bodies {
            assert!((0. ..=1200.).contains(&body.position.x));
            assert!((0. ..=800.).contains(&body.position.y));
        }
    }

    #[test]
    fn a_dragging_pin_takes_precedence_over_the_initial_grab_position() {
        let mut layout = simulation(&[(240., 400.), (320., 400.)]);
        layout.step(&HashMap::new(), Some(("0", 240., 400.)));
        assert_eq!(layout.position("0"), Some((240., 400.)));
        let pins = HashMap::from([("0".to_owned(), (280., 440.))]);
        layout.step(&pins, Some(("0", 240., 400.)));
        assert_eq!(layout.position("0"), Some((280., 440.)));
    }
}

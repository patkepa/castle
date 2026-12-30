//! Where the white block is. Its strips can travel on springs or dissolve
//! in place when a selection appears or clears.

use std::{rc::Rc, time::Instant};

use gpui::{Bounds, Corners, Pixels, Point, SpringConfig, SpringState, point, px};

use super::{
    CORNER, Glitch, Place,
    castle::{self, Part},
    dissolve::Dissolve,
};

/// How high a strip is, roughly, when the block comes apart.
const STRIP_HEIGHT: f32 = 7.;
/// Strips this close to their goal have arrived.
const CLOSE_ENOUGH: f32 = 1.2;
/// A move ends after this many seconds even if its goal keeps moving away.
const LONGEST_MOVE: f32 = 1.4;
/// After a slower frame the strips continue from here instead of skipping ahead.
const SLOWEST_FRAME: f32 = 0.034;

/// Only an item and its page's fallback exchange the white without a flight.
#[derive(Clone, Copy, Default)]
pub(super) enum Role {
    #[default]
    Normal,
    Fallback,
    Item,
}

impl Role {
    fn dissolves_to(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::Item, Self::Fallback) | (Self::Fallback, Self::Item)
        )
    }
}

/// A piece of the block on its way.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Strip {
    pub(super) bounds: Bounds<Pixels>,
    pub(super) corners: Corners<Pixels>,
    /// How far its color edges stick out, and in which direction.
    pub(super) edge: Point<Pixels>,
    /// The castle, for a piece that is still or again in its place there.
    pub(super) castle: Option<Bounds<Pixels>>,
}

#[derive(Default)]
pub(super) struct Block {
    /// The place that has the white, or gets it next, and the part of it in view.
    at: Option<(Place, Bounds<Pixels>)>,
    role: Role,
    dissolve: Option<Dissolve>,
    flight: Option<Flight>,
    /// What the castle comes apart into.
    pub(super) castle: Rc<[Part]>,
    pub(super) glitch: Glitch,
}

impl Block {
    /// Keeps the block at `place` or sends it there. True if it needs another frame.
    pub(super) fn step(
        &mut self,
        place: Option<(Place, Bounds<Pixels>)>,
        role: Role,
        now: Instant,
        jump: bool,
    ) -> bool {
        let words = self.words();
        let previous = std::mem::replace(&mut self.role, role);
        let old = self.at.take();
        let changed = old.as_ref().map(|(p, _)| p) != place.as_ref().map(|(p, _)| p);
        if jump || place.as_ref().is_some_and(|(_, to)| to.is_empty()) {
            self.dissolve = None;
            self.flight = None;
        } else if changed && previous.dissolves_to(role) {
            self.dissolve = Some(Dissolve::start(
                old,
                place.as_ref(),
                self.dissolve.take(),
                now,
            ));
        } else if changed {
            self.dissolve = None;
            if let (Some((old, from)), Some((new, to))) = (old, &place) {
                self.set_off(old, from, new, *to, now);
            } else {
                self.flight = None;
            }
        }
        self.at = place;
        if let Some(dissolve) = &mut self.dissolve {
            // If interrupted mid-flight, let the strips fade exactly where they stopped.
            let finished = dissolve.advance(now, self.at.is_some());
            if !dissolve.leaving() {
                self.flight = None;
            }
            if finished {
                self.dissolve = None;
            }
        } else if let Some(flight) = &mut self.flight
            && let Some((_, to)) = self.at
            && flight.arrives(to, now)
        {
            self.flight = None;
        }
        self.dissolve.is_some() || self.flight.is_some() || self.words() != words
    }

    fn visible(&self) -> Option<&(Place, Bounds<Pixels>)> {
        match &self.dissolve {
            Some(dissolve) if dissolve.leaving() => dissolve.from.as_ref(),
            _ => self.at.as_ref(),
        }
    }

    pub(super) fn brightness(&self) -> f32 {
        self.dissolve.as_ref().map_or(1., Dissolve::shown)
    }

    pub(super) fn dissolving_at(&self, place: &Place) -> Option<f32> {
        let dissolve = self.dissolve.as_ref()?;
        (self.flight.is_none() && self.visible()?.0 == *place).then(|| dissolve.shown())
    }

    /// The pieces of a block on its way, or nothing while it rests.
    pub(super) fn strips(&self) -> Vec<Strip> {
        self.flight.as_ref().map_or_else(Vec::new, |flight| {
            flight.strips(self.glitch.amount().min(1.35))
        })
    }

    /// Where the light comes from.
    pub(super) fn outline(&self) -> Option<Bounds<Pixels>> {
        match &self.flight {
            Some(flight) => Some(flight.outline()),
            None => self.visible().map(|(place, bounds)| match place {
                Place::Castle => castle::lamp(*bounds),
                _ => *bounds,
            }),
        }
    }

    /// Whether the white rests at this place, in one piece.
    pub(super) fn rests_on(&self, place: &Place) -> bool {
        self.flight.is_none()
            && self.dissolve.is_none()
            && self.at.as_ref().is_some_and(|(at, _)| at == place)
    }

    /// Whether the words at this place are on white.
    pub(super) fn is_on(&self, place: &Place) -> bool {
        self.words().iter().flatten().any(|on| on == place)
    }

    fn words(&self) -> [Option<Place>; 2] {
        if self.dissolve.as_ref().is_some_and(|d| !d.covers_words()) {
            return [None, None];
        }
        let at = self.visible().map(|(place, _)| place.clone());
        match &self.flight {
            Some(flight) => [at.filter(|_| flight.covers), flight.leaving.clone()],
            None => [at, None],
        }
    }

    fn set_off(
        &mut self,
        old: Place,
        from: Bounds<Pixels>,
        new: &Place,
        to: Bounds<Pixels>,
        now: Instant,
    ) {
        let first = self.flight.is_none();
        let castle = &self.castle;
        let flight = self.flight.get_or_insert_with(|| {
            let leaves_castle = old == Place::Castle && !castle.is_empty();
            let pieces = if leaves_castle {
                castle
                    .iter()
                    .map(|part| Piece::of_castle(part, from))
                    .collect()
            } else {
                let height = f32::from(from.size.height.max(to.size.height));
                let count = (height / STRIP_HEIGHT).round().clamp(3., 24.) as usize;
                (0..count).map(|i| Piece::new(i, count, from)).collect()
            };
            Flight {
                pieces,
                left_castle: leaves_castle.then_some(from),
                to,
                to_castle: false,
                leaving: None,
                covers: true,
                way: None,
                age: 0.,
                stepped_at: now,
            }
        });
        // It may turn back to words it hasn't left yet.
        let back = flight.leaving.as_ref() == Some(new);
        if flight.covers {
            flight.leaving = Some(old);
        } else if back {
            flight.leaving = None;
        }
        flight.covers = back;
        flight.way = None;
        flight.age = 0.;
        flight.to = to;
        flight.to_castle = *new == Place::Castle;
        if flight.to_castle && flight.pieces.iter().any(|piece| piece.castle.is_none()) {
            flight.recut(castle);
        }
        flight.aim(first, self.glitch);
    }
}

struct Flight {
    pieces: Vec<Piece>,
    /// The castle the white came from. Its pieces stay there until they set off.
    left_castle: Option<Bounds<Pixels>>,
    to: Bounds<Pixels>,
    to_castle: bool,
    /// The words here stay black until enough of the white has left them.
    leaving: Option<Place>,
    /// Whether enough of the white is at the new place for its words to be black.
    covers: bool,
    /// How far the strips had to go in total when they set off.
    way: Option<f32>,
    age: f32,
    stepped_at: Instant,
}

impl Flight {
    /// Whether there are so many pieces that they need more time to set off.
    fn is_castle(&self) -> bool {
        self.pieces.iter().any(|piece| piece.castle.is_some())
    }

    /// Cuts the block into the pieces of the castle, wherever it is right now.
    fn recut(&mut self, castle: &[Part]) {
        if castle.is_empty() {
            return;
        }
        let old = std::mem::take(&mut self.pieces);
        self.pieces = castle
            .iter()
            .map(|part| {
                let mut piece = Piece::of_castle(part, Bounds::default());
                let [_, _, top, bottom] = piece.share;
                let middle = (top + bottom) / 2.;
                let around = old
                    .iter()
                    .find(|old| (old.share[2]..old.share[3]).contains(&middle))
                    .unwrap_or(&old[0]);
                let height = around.share[3] - around.share[2];
                let [left, right, above, below] = around.position();
                let x = |share: f32| left + (right - left) * share;
                let y = |share: f32| above + (below - above) * (share - around.share[2]) / height;
                piece.sides = [x(part.start), x(part.end), y(top), y(bottom)].map(resting);
                piece
            })
            .collect();
    }

    /// Gives every strip its own pace. The ones in front arrive first, and
    /// the last one after a fifth of a second for a neighbor or twice that
    /// for the longest way.
    fn aim(&mut self, first: bool, glitch: Glitch) {
        let count = self.pieces.len() as f32;
        let (to, to_castle, castle) = (self.to, self.to_castle, self.is_castle());
        let (mut x, mut y) = (0., 0.);
        for piece in &self.pieces {
            let ([left, right, top, bottom], goal) = (piece.position(), piece.goal(to, to_castle));
            x += (goal[0] + goal[1] - left - right) / 2. / count;
            y += (goal[2] + goal[3] - top - bottom) / 2. / count;
        }
        let distance = x.hypot(y);
        let (extra, longest_wait) = if castle { (0.05, 0.09) } else { (0., 0.022) };
        let (duration, spread) = match glitch {
            Glitch::Off => (0.85, 0.),
            Glitch::Low => (0.95, 0.28),
            Glitch::Medium => (1., 0.48),
            Glitch::High => (1.15, 0.6),
        };
        let time = (0.18 + 0.2 * (distance / 850.).min(1.)) * duration + extra;
        for piece in &mut self.pieces {
            let middle = (piece.share[2] + piece.share[3]) / 2.;
            let front = if y > 0. { middle } else { 1. - middle };
            let lead = (y.abs() * front + x.abs() * noise(piece.seed))
                / (x.abs() + y.abs()).max(f32::MIN_POSITIVE);
            let lag = (1. - lead).clamp(0., 1.);
            let arrival = time * (1. - spread * lead.clamp(0., 1.));
            piece.wait = if first && glitch != Glitch::Off {
                (arrival * 0.3).min(lag * longest_wait)
            } else {
                0.
            };
            let speed = (2.3 + 1.05 * distance.max(6.).ln()) / (arrival - piece.wait);
            // The side in front is faster, so strips stretch along their way.
            piece.speeds = [
                if x < -1. { speed * 1.3 } else { speed },
                if x > 1. { speed * 1.3 } else { speed },
                speed,
                speed,
            ];
        }
    }

    /// Moves the strips on. True once all of them have arrived.
    fn arrives(&mut self, to: Bounds<Pixels>, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.stepped_at);
        let elapsed = elapsed.as_secs_f32().min(SLOWEST_FRAME);
        self.stepped_at = now;
        self.age += elapsed;
        self.to = to;
        let (mut remaining, mut farthest) = (0., 0_f32);
        for piece in &mut self.pieces {
            let goal = piece.goal(to, self.to_castle);
            let position = piece.position();
            remaining += (0..3).map(|i| (position[i] - goal[i]).abs()).sum::<f32>();
            if piece.wait > 0. {
                piece.wait -= elapsed;
                farthest = f32::MAX;
                continue;
            }
            for (i, side) in piece.sides.iter_mut().enumerate() {
                let speed = piece.speeds[i];
                *side =
                    SpringConfig::new(speed * speed, 2. * speed, 1.).step(*side, goal[i], elapsed);
                farthest = farthest.max((side.position - goal[i]).abs());
            }
        }
        let way = *self.way.get_or_insert(remaining);
        if remaining < way * 0.74 {
            self.leaving = None;
        }
        if remaining < way * 0.42 {
            self.covers = true;
        }
        farthest < CLOSE_ENOUGH || self.age > LONGEST_MOVE
    }

    fn outline(&self) -> Bounds<Pixels> {
        let mean = |of: &dyn Fn([f32; 4]) -> f32| {
            let sum: f32 = self.pieces.iter().map(|piece| of(piece.position())).sum();
            sum / self.pieces.len() as f32
        };
        let middle = mean(&|[_, _, top, bottom]| (top + bottom) / 2.);
        let spread = mean(&|[_, _, top, bottom]| ((top + bottom) / 2. - middle).abs());
        let half = (2. * spread).max(6.);
        Bounds::from_corners(
            point(px(mean(&|side| side[0])), px(middle - half)),
            point(px(mean(&|side| side[1])), px(middle + half)),
        )
    }

    fn strips(&self, intensity: f32) -> Vec<Strip> {
        let last = self.pieces.len() - 1;
        let strip = |(i, piece): (usize, &Piece)| {
            let position = piece.position();
            let [left, right, top, bottom] = position.map(px);
            let bounds = Bounds::from_corners(point(left, top), point(right, bottom));
            if piece.castle.is_some() {
                let goal = piece.goal(self.to, true);
                let off = |i: usize| (position[i] - goal[i]).abs();
                let castle = if piece.wait > 0. {
                    self.left_castle
                } else {
                    let there = off(0) + off(2) < CLOSE_ENOUGH && off(1) + off(3) < CLOSE_ENOUGH;
                    (self.to_castle && there).then_some(self.to)
                };
                return Strip {
                    bounds,
                    corners: Corners::default(),
                    edge: castle.map_or_else(|| piece.edge(intensity), |_| Point::default()),
                    castle,
                };
            }
            let corner = CORNER.min(bounds.size.height).min(bounds.size.width / 2.);
            let above = if i == 0 { corner } else { px(0.) };
            let below = if i == last { corner } else { px(0.) };
            Strip {
                bounds,
                corners: Corners {
                    top_left: above,
                    top_right: above,
                    bottom_right: below,
                    bottom_left: below,
                },
                edge: piece.edge(intensity),
                castle: None,
            }
        };
        self.pieces
            .iter()
            .enumerate()
            .map(strip)
            .filter(|strip| !strip.bounds.is_empty())
            .collect()
    }
}

struct Piece {
    /// The part of a plain block it covers, as shares of the block's size:
    /// left, right, top and bottom.
    share: [f32; 4],
    /// The same for the castle, if it was cut from the castle.
    castle: Option<[f32; 4]>,
    /// Makes it as fast as the strips it moves with.
    seed: f32,
    /// Left, right, top and bottom, each on its own spring.
    sides: [SpringState; 4],
    speeds: [f32; 4],
    /// Seconds until it sets off.
    wait: f32,
}

impl Piece {
    fn new(index: usize, count: usize, block: Bounds<Pixels>) -> Self {
        let (top, bottom) = (index as f32, (index + 1) as f32);
        let share = [0., 1., top / count as f32, bottom / count as f32];
        let middle = (share[2] + share[3]) / 2.;
        Self {
            share,
            castle: None,
            seed: (middle * 97.).round(),
            sides: place(share, block).map(resting),
            speeds: [0.; 4],
            wait: 0.,
        }
    }

    fn of_castle(part: &Part, castle: Bounds<Pixels>) -> Self {
        let [top, bottom] = [part.row, part.row + 1].map(|row| row as f32 / castle::ROWS as f32);
        let shape = [part.left, part.right, top, bottom];
        Self {
            share: [part.start, part.end, top, bottom],
            castle: Some(shape),
            seed: (part.row / 4) as f32,
            sides: place(shape, castle).map(resting),
            speeds: [0.; 4],
            wait: 0.,
        }
    }

    fn position(&self) -> [f32; 4] {
        self.sides.map(|side| side.position)
    }

    /// Where its sides are once the white has arrived in these bounds.
    fn goal(&self, bounds: Bounds<Pixels>, castle: bool) -> [f32; 4] {
        place(self.castle.filter(|_| castle).unwrap_or(self.share), bounds)
    }

    /// Color shows at its edges while it is fast.
    fn edge(&self, intensity: f32) -> Point<Pixels> {
        let [left, right, top, bottom] = self.sides.map(|side| side.velocity);
        let x = ((left + right) * 0.0017).clamp(-5., 5.) * intensity;
        let y = ((top + bottom) * 0.001).clamp(-2., 2.) * intensity;
        if x.abs() + y.abs() > 0.6 {
            point(px(x), px(y))
        } else {
            Point::default()
        }
    }
}

fn place([left, right, top, bottom]: [f32; 4], bounds: Bounds<Pixels>) -> [f32; 4] {
    let (x, y) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    [
        x + width * left,
        x + width * right,
        y + height * top,
        y + height * bottom,
    ]
}

fn resting(position: f32) -> SpringState {
    SpringState {
        position,
        velocity: 0.,
    }
}

/// The same uneven number between 0 and 1 for the same seed every time.
pub(super) fn noise(seed: f32) -> f32 {
    let value = (f64::from(seed) * 12.9898 + 4.1).sin() * 43758.5453;
    (value - value.floor()) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};
    use std::time::Duration;

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    fn task(index: usize) -> Place {
        Place::Task(format!("task-{index}").into())
    }

    /// Rows as in the Tasks list, one below the other.
    fn row(index: usize) -> (Place, Bounds<Pixels>) {
        (
            task(index),
            rect(300., 120. + 56. * index as f32, 832., 53.),
        )
    }

    fn tab() -> (Place, Bounds<Pixels>) {
        (Place::App(1), rect(180., 10., 62., 28.))
    }

    #[test]
    fn selection_dissolves_on_each_stone_without_lighting_the_space_between() {
        let start = Instant::now();
        let time = |ms| start + Duration::from_millis(ms);
        let mut block = Block::default();
        block.step(Some(row(0)), Role::Item, start, true);
        let clear =
            |block: &mut Block, ms| block.step(Some(tab()), Role::Fallback, time(ms), false);
        assert!(clear(&mut block, 0));
        assert!(block.is_on(&task(0)));
        assert!(clear(&mut block, 48));
        assert!(block.strips().is_empty());
        assert_eq!(block.outline(), Some(row(0).1));
        assert!((0.5..1.).contains(&block.dissolving_at(&task(0)).unwrap()));
        assert!(block.dissolving_at(&tab().0).is_none());
        assert!(clear(&mut block, 120));
        assert!(block.brightness() < 0.001);
        assert!(!block.is_on(&task(0)) && !block.is_on(&tab().0));
        assert!(clear(&mut block, 200));
        assert!(block.strips().is_empty());
        assert_eq!(block.outline(), Some(tab().1));
        assert!(block.is_on(&tab().0) && !block.rests_on(&tab().0));
        assert!(!clear(&mut block, 260));
        assert!(block.rests_on(&tab().0));
    }

    #[test]
    fn reselecting_reverses_the_dissolve_and_a_different_item_skips_the_fallback() {
        let start = Instant::now();
        let mut block = Block::default();
        block.step(Some(row(0)), Role::Item, start, true);
        block.step(Some(tab()), Role::Fallback, start, false);
        let now = start + Duration::from_millis(64);
        block.step(Some(tab()), Role::Fallback, now, false);
        let before = block.dissolving_at(&task(0)).unwrap();
        block.step(Some(row(0)), Role::Item, now, false);
        assert_eq!(block.dissolving_at(&task(0)), Some(before));
        let now = now + Duration::from_millis(32);
        block.step(Some(row(0)), Role::Item, now, false);
        assert!(block.dissolving_at(&task(0)).unwrap() > before);
        block.step(Some(tab()), Role::Fallback, now, false);
        block.step(Some(row(1)), Role::Item, now, false);
        assert!(block.dissolving_at(&task(0)).is_some());
        block.step(
            Some(row(1)),
            Role::Item,
            now + Duration::from_millis(130),
            false,
        );
        assert!(block.dissolving_at(&task(1)).is_some());
        assert!(block.strips().is_empty());
    }

    #[test]
    fn clearing_during_a_flight_stops_the_strips_where_they_are() {
        let start = Instant::now();
        let mut block = Block::default();
        block.step(Some(row(0)), Role::Item, start, true);
        block.step(Some(row(6)), Role::Item, start, false);
        let now = start + Duration::from_millis(32);
        block.step(Some(row(6)), Role::Item, now, false);
        let flying = block.strips();
        assert!(!flying.is_empty());
        block.step(None, Role::Fallback, now, false);
        block.step(None, Role::Fallback, now + Duration::from_millis(64), false);
        assert_eq!(block.strips(), flying);
        assert!(block.brightness() < 0.5);
        let end = now + Duration::from_millis(140);
        assert!(!block.step(None, Role::Fallback, end, false));
        assert!(block.outline().is_none() && block.strips().is_empty());
        block.step(Some(row(7)), Role::Item, end, false);
        assert_eq!(block.dissolving_at(&task(7)), Some(0.));
        block.step(Some(row(7)), Role::Item, end, true);
        assert!(block.rests_on(&task(7)));
        block.step(Some(tab()), Role::Normal, end, false);
        assert!(!block.strips().is_empty(), "leaving the page still travels");
    }

    fn resting(place: (Place, Bounds<Pixels>), now: Instant) -> Block {
        let mut block = Block::default();
        while block.step(Some(place.clone()), Role::Normal, now, false) {}
        assert_eq!(block.outline(), Some(place.1));
        block
    }

    /// Sends the block on its way for some frames and returns the time of the last one.
    fn fly(
        block: &mut Block,
        place: (Place, Bounds<Pixels>),
        start: Instant,
        frames: u32,
    ) -> Instant {
        for frame in 0..=frames {
            block.step(
                Some(place.clone()),
                Role::Normal,
                start + Duration::from_millis(16) * frame,
                false,
            );
        }
        start + Duration::from_millis(16) * frames
    }

    fn seconds_between(
        from: (Place, Bounds<Pixels>),
        to: (Place, Bounds<Pixels>),
        rate: u32,
    ) -> f32 {
        let start = Instant::now();
        let mut block = resting(from, start);
        for frame in 0..4 * rate {
            let time = frame as f32 / rate as f32;
            block.step(
                Some(to.clone()),
                Role::Normal,
                start + Duration::from_secs_f32(time),
                false,
            );
            if block.strips().is_empty() {
                assert!(frame > 1, "it has to come apart first");
                assert_eq!(block.outline(), Some(to.1));
                return time;
            }
        }
        panic!("the strips never close up");
    }

    #[test]
    fn the_next_row_is_a_fifth_of_a_second_away() {
        for rate in [60, 120] {
            let seconds = seconds_between(row(0), row(1), rate);
            assert!(seconds <= 0.2, "{seconds} s at {rate} frames a second");
        }
    }

    #[test]
    fn the_far_end_of_the_window_is_under_half_a_second_away() {
        for rate in [60, 120] {
            let seconds = seconds_between(tab(), row(15), rate);
            assert!(seconds <= 0.4, "{seconds} s at {rate} frames a second");
        }
    }

    #[test]
    fn it_comes_apart_where_it_was() {
        let start = Instant::now();
        let mut block = resting(row(0), start);
        assert!(block.step(Some(row(1)), Role::Normal, start, false));
        let strips = block.strips();
        assert_eq!(strips.len(), 8);
        let whole = strips
            .iter()
            .map(|strip| strip.bounds)
            .reduce(|a, b| a.union(&b))
            .unwrap();
        assert_eq!(whole, row(0).1);
        // Only the outside of the block is round.
        let round = |strip: &Strip| {
            let corners = &strip.corners;
            [
                corners.top_left,
                corners.top_right,
                corners.bottom_left,
                corners.bottom_right,
            ]
            .map(|radius| radius > px(0.))
        };
        assert_eq!(round(&strips[0]), [true, true, false, false]);
        assert_eq!(round(&strips[3]), [false; 4]);
        assert_eq!(round(&strips[7]), [false, false, true, true]);
    }

    #[test]
    fn strips_travel_apart_and_carry_color_edges() {
        let start = Instant::now();
        let mut block = resting(row(0), start);
        fly(&mut block, row(4), start, 4);
        let strips = block.strips();
        let spread = strips[7].bounds.bottom() - strips[0].bounds.top();
        assert!(spread > px(80.), "{spread:?}");
        assert!(strips.iter().any(|strip| strip.edge.y > px(0.)));
        assert!(strips.iter().all(|strip| strip.edge.y <= px(2.)));
        let light = block.outline().unwrap().center().y;
        assert!(row(0).1.center().y < light && light < row(4).1.center().y);
    }

    #[test]
    fn turning_around_moves_no_strip_at_that_moment() {
        let start = Instant::now();
        let mut block = resting(row(0), start);
        let now = fly(&mut block, row(4), start, 5);
        let before = block.strips();
        assert!(!before.is_empty());
        assert!(block.step(Some(tab()), Role::Normal, now, false));
        assert_eq!(block.strips(), before);
        fly(&mut block, tab(), now, 30);
        assert_eq!(block.outline(), Some(tab().1));
    }

    #[test]
    fn glitch_off_keeps_the_block_together_without_colored_edges() {
        let start = Instant::now();
        let mut block = resting(row(0), start);
        block.glitch = Glitch::Off;
        fly(&mut block, row(8), start, 4);
        let strips = block.strips();
        assert!(!strips.is_empty());
        assert!(strips.iter().all(|strip| strip.edge == Point::default()));
        for pair in strips.windows(2) {
            assert!((pair[0].bounds.bottom() - pair[1].bounds.top()).abs() < px(0.01));
        }
        assert!(!block.rests_on(&task(8)));
    }

    #[test]
    fn a_jump_leaves_no_strips() {
        let start = Instant::now();
        let mut block = resting(row(0), start);
        block.step(Some(row(5)), Role::Normal, start, true);
        assert_eq!(block.strips(), []);
        assert_eq!(block.outline(), Some(row(5).1));
        assert!(block.is_on(&task(5)) && !block.is_on(&task(0)));

        let now = fly(&mut block, row(0), start, 4);
        assert!(!block.strips().is_empty());
        block.step(Some(row(0)), Role::Normal, now, true);
        assert_eq!(block.strips(), []);
        assert_eq!(block.outline(), Some(row(0).1));
    }

    #[test]
    fn it_goes_along_when_its_place_moves() {
        let start = Instant::now();
        let mut block = resting(row(3), start);
        let (place, bounds) = row(3);
        let scrolled = bounds - point(px(0.), px(30.));
        assert!(!block.step(Some((place, scrolled)), Role::Normal, start, false));
        assert_eq!(block.strips(), []);
        assert_eq!(block.outline(), Some(scrolled));
    }

    #[test]
    fn strips_follow_a_place_that_moves() {
        let start = Instant::now();
        let mut block = resting(tab(), start);
        for frame in 0..60 {
            let (place, bounds) = row(2);
            let slide = px((16. - frame as f32).max(0.));
            let now = start + Duration::from_millis(16) * frame;
            block.step(
                Some((place, bounds + point(slide, px(0.)))),
                Role::Normal,
                now,
                false,
            );
        }
        assert_eq!(block.strips(), []);
        assert_eq!(block.outline(), Some(row(2).1));
    }

    #[test]
    fn a_place_out_of_view_has_the_white_at_once() {
        let start = Instant::now();
        let mut block = resting(row(0), start);
        let hidden = rect(300., 900., 832., 0.);
        block.step(Some((task(20), hidden)), Role::Normal, start, false);
        assert_eq!(block.strips(), []);
        assert_eq!(block.outline(), Some(hidden));
        block.step(Some((task(20), row(3).1)), Role::Normal, start, false);
        assert_eq!(block.strips(), []);
        assert_eq!(block.outline(), Some(row(3).1));

        // A place that leaves the view on the way there ends the move.
        fly(&mut block, row(9), start, 3);
        assert!(!block.strips().is_empty());
        block.step(Some((task(9), hidden)), Role::Normal, start, false);
        assert_eq!(block.strips(), []);
    }

    #[test]
    fn without_a_place_there_is_no_white() {
        let start = Instant::now();
        let mut block = resting(row(0), start);
        assert!(
            block.step(None, Role::Normal, start, false),
            "words have to change back"
        );
        assert!(!block.step(None, Role::Normal, start, false));
        assert_eq!(block.outline(), None);
        assert!(!block.is_on(&task(0)));
        block.step(Some(row(2)), Role::Normal, start, false);
        assert_eq!(block.strips(), []);
        assert_eq!(block.outline(), Some(row(2).1));
    }

    #[test]
    fn words_are_black_only_where_most_of_the_white_is() {
        let start = Instant::now();
        let mut block = resting(row(0), start);
        let mut seen = Vec::new();
        for frame in 0..80 {
            let now = start + Duration::from_millis(4) * frame;
            let another = block.step(Some(row(1)), Role::Normal, now, false);
            let words = (block.is_on(&task(0)), block.is_on(&task(1)));
            if seen.last().is_some_and(|last| *last != words) {
                assert!(another, "words change color in the next frame");
            }
            if seen.last() != Some(&words) {
                seen.push(words);
            }
        }
        assert_eq!(seen, [(true, false), (false, false), (false, true)]);
    }

    #[test]
    fn words_stay_black_until_the_white_turning_away_has_left_them() {
        let start = Instant::now();
        let mut block = resting(row(0), start);
        let mut now = start;
        while !block.is_on(&task(1)) {
            block.step(Some(row(1)), Role::Normal, now, false);
            now += Duration::from_millis(8);
        }
        assert!(!block.strips().is_empty());
        block.step(Some(row(9)), Role::Normal, now, false);
        assert!(block.is_on(&task(1)) && !block.is_on(&task(9)));
        fly(&mut block, row(9), now, 40);
        assert!(!block.is_on(&task(1)) && block.is_on(&task(9)));
    }

    #[test]
    fn turning_back_keeps_the_words_black() {
        let start = Instant::now();
        let mut block = resting(row(0), start);
        let now = fly(&mut block, row(9), start, 2);
        assert!(block.is_on(&task(0)) && !block.strips().is_empty());
        for frame in 0..30 {
            let now = now + Duration::from_millis(8) * frame;
            block.step(Some(row(0)), Role::Normal, now, false);
            assert!(block.is_on(&task(0)), "frame {frame}");
        }
        assert_eq!(block.strips(), []);
    }

    #[test]
    fn a_slow_frame_does_not_skip_the_way() {
        let start = Instant::now();
        let mut block = resting(tab(), start);
        block.step(Some(row(15)), Role::Normal, start, false);
        block.step(
            Some(row(15)),
            Role::Normal,
            start + Duration::from_millis(400),
            false,
        );
        assert!(!block.strips().is_empty());
    }
}

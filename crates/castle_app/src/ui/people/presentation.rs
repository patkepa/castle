//! How people, groups and the lines between them look in the graph. People and
//! groups are stones with their names, as big on the screen at any zoom.
use super::{Edge, Kind};
use crate::{
    theme::*,
    ui::brick::GAP,
};
use gpui::{
    AnyElement, App, Bounds, Context, Entity, FillOptions, FillRule, FontWeight, PathBuilder,
    PathStyle, Pixels, Point, SharedString, StyleRefinement, TextStyle, Window, canvas, point,
    prelude::*, px, rgb, size,
};
use std::collections::{BTreeMap, HashMap};

/// A name that is longer than this is cut off.
const LONGEST: f32 = 240.;
/// The picture in front of a name, and the space after it.
pub(super) const PICTURE: f32 = 22.;
pub(super) const PICTURE_GAP: f32 = 9.;
/// The least space between two stones, half on each side.
const ROOM: f32 = 12.;
/// How much of the graph can be covered by stones before names have to go.
const CROWDED: f32 = 0.35;

/// How big a stone in the graph is, in pixels on the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Shape {
    pub width: f32,
    pub height: f32,
}

impl Shape {
    /// A small brick that stands for a person or group without a name.
    pub fn brick(kind: Kind) -> Self {
        match kind {
            Kind::Person => Self::new(13., 9.),
            _ => Self::new(18., 11.),
        }
    }

    pub fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }

    pub fn around(self, center: Point<f32>) -> Bounds<Pixels> {
        let corner = point(center.x - self.width / 2., center.y - self.height / 2.);
        Bounds::new(corner.map(px), size(px(self.width), px(self.height)))
    }

    /// Half of the room it needs in the graph at this zoom.
    pub fn half_room(self, zoom: f32) -> (f32, f32) {
        let half = |side: f32| (side + ROOM) / 2. / zoom;
        (half(self.width), half(self.height))
    }
}

/// The size and weight of a name, and the space on both sides of it.
pub(super) fn lettering(kind: Kind) -> (f32, FontWeight, f32) {
    match kind {
        Kind::Root => (UI_SIZE, FontWeight::SEMIBOLD, 15.),
        Kind::Person => (UI_SIZE, FontWeight::MEDIUM, 15.),
        _ => (12.5, FontWeight::MEDIUM, 11.),
    }
}

/// Measures the stone a name needs.
pub(super) fn shape(kind: Kind, name: &SharedString, picture: bool, window: &Window) -> Shape {
    let (letters, weight, inset) = lettering(kind);
    let style = TextStyle {
        font_family: UI_FONT.into(),
        font_weight: weight,
        ..TextStyle::default()
    };
    let runs = [style.to_run(name.len())];
    let line = window
        .text_system()
        .shape_line(name.clone(), px(letters), &runs, None);
    let picture = if picture { PICTURE + PICTURE_GAP } else { 0. };
    let width = f32::from(line.width).ceil() + 1. + inset * 2. + picture;
    let height = match kind {
        Kind::Root | Kind::Person => 36.,
        _ => 28.,
    };
    Shape::new(width.min(LONGEST), height)
}

/// The zoom from which stones of these shapes all have room in the graph.
pub(super) fn roomy_zoom(shapes: impl Iterator<Item = Shape>, graph: (f32, f32)) -> f32 {
    let covered: f32 = shapes
        .map(|shape| (shape.width + ROOM) * (shape.height + ROOM))
        .sum();
    (covered / (graph.0 * graph.1 * CROWDED).max(1.)).sqrt()
}

/// How badly a node needs its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Need {
    /// It is selected, pointed at or has the keyboard.
    Always,
    Found,
    /// It is connected to the node that is pointed at.
    Near,
    Group,
    Person,
}

/// Picks the nodes whose names fit when there isn't room for all of them.
/// People only get theirs where it doesn't cover anyone else.
pub(super) fn named(nodes: &[(Point<f32>, Shape, Need)]) -> Vec<bool> {
    const CELL: f32 = 96.;
    let cells = |bounds: Bounds<Pixels>| {
        let cell = |side: Pixels| (f32::from(side) / CELL).floor() as i32;
        let (left, right) = (cell(bounds.left()), cell(bounds.right()));
        let (top, bottom) = (cell(bounds.top()), cell(bounds.bottom()));
        (left..=right).flat_map(move |x| (top..=bottom).map(move |y| (x, y)))
    };
    let mut centers = HashMap::<_, Vec<usize>>::new();
    for (index, (center, _, _)) in nodes.iter().enumerate() {
        let at = Shape::default().around(*center);
        centers.entry(cells(at).next()).or_default().push(index);
    }
    let mut taken = HashMap::<_, Vec<Bounds<Pixels>>>::new();
    let mut order = (0..nodes.len()).collect::<Vec<_>>();
    order.sort_by_key(|&index| nodes[index].2);
    let mut named = vec![false; nodes.len()];
    for index in order {
        let (center, shape, need) = nodes[index];
        let stone = shape.around(center).dilate(px(GAP));
        let blocked = |cell| {
            taken
                .get(&cell)
                .is_some_and(|stones| stones.iter().any(|other| other.intersects(&stone)))
        };
        let covers = |cell| {
            centers.get(&Some(cell)).is_some_and(|others| {
                others
                    .iter()
                    .any(|&other| other != index && stone.contains(&nodes[other].0.map(px)))
            })
        };
        if need != Need::Always
            && (cells(stone).any(blocked) || (need == Need::Person && cells(stone).any(covers)))
        {
            continue;
        }
        named[index] = true;
        for cell in cells(stone) {
            taken.entry(cell).or_default().push(stone);
        }
    }
    named
}

/// Visible rectangle in scaled graph coordinates. Before the first layout
/// there is no reliable clip, so keep everything for that frame.
pub(super) struct Viewport {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Viewport {
    pub fn new(origin: Point<Pixels>, size: gpui::Size<Pixels>) -> Self {
        if size.width <= px(0.) || size.height <= px(0.) {
            return Self {
                left: f32::NEG_INFINITY,
                top: f32::NEG_INFINITY,
                right: f32::INFINITY,
                bottom: f32::INFINITY,
            };
        }
        // Leave room for the stroke and rounding at the clip boundary.
        Self {
            left: -f32::from(origin.x) - 2.,
            top: -f32::from(origin.y) - 2.,
            right: f32::from(size.width - origin.x) + 2.,
            bottom: f32::from(size.height - origin.y) + 2.,
        }
    }

    pub fn contains_node(&self, center: Point<f32>, shape: Shape) -> bool {
        let (width, height) = (shape.width / 2., shape.height / 2.);
        center.x + width >= self.left
            && center.x - width <= self.right
            && center.y + height >= self.top
            && center.y - height <= self.bottom
    }

    pub fn clip_edge(&self, start: Point<f32>, end: Point<f32>) -> Option<ClippedEdge> {
        // Intersect the interval along the segment with each axis of the
        // viewport. GPUI bins the entire path before discarding hidden tiles.
        let mut enter = 0_f32;
        let mut exit = 1_f32;
        for (a, b, low, high) in [
            (start.x, end.x, self.left, self.right),
            (start.y, end.y, self.top, self.bottom),
        ] {
            if a.max(b) < low || a.min(b) > high {
                return None;
            }
            if a.min(b) >= low && a.max(b) <= high {
                continue;
            }
            // A parallel segment has already been accepted or rejected.
            let t1 = (low - a) / (b - a);
            let t2 = (high - a) / (b - a);
            enter = enter.max(t1.min(t2));
            exit = exit.min(t1.max(t2));
        }
        if enter >= exit || start == end {
            return None;
        }
        let delta = end - start;
        let length = delta.x.hypot(delta.y);
        Some(ClippedEdge {
            start,
            direction: delta / length,
            enter: enter * length,
            exit: exit * length,
        })
    }
}

/// How a line looks. Lines to the node that is pointed at are drawn last.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct EdgeStyle {
    active: bool,
    color: u32,
    /// In hundredths of a pixel.
    width: u8,
    dashed: bool,
}

/// `active` lines lead to the node that is pointed at, `faint` ones only to
/// nodes a search didn't find.
pub(super) fn edge_style(kind: Edge, active: bool, faint: bool) -> EdgeStyle {
    let (color, width) = match kind {
        _ if active => (0x9c9c9c, 160),
        _ if faint => (0x1c1c1c, 120),
        Edge::PersonRelation => (0x3a3a3a, 130),
        Edge::NoteLink => (0x3a3a3a, 110),
        _ => (0x2a2a2a, 120),
    };
    EdgeStyle {
        active,
        color,
        width,
        dashed: kind == Edge::NoteLink,
    }
}

#[derive(PartialEq)]
pub(super) struct ClippedEdge {
    start: Point<f32>,
    direction: Point<f32>,
    // Distances from the original node in scaled pixels.
    enter: f32,
    exit: f32,
}

impl ClippedEdge {
    fn segments(&self, dashed: bool, mut emit: impl FnMut(f32, f32)) {
        if !dashed {
            emit(self.enter, self.exit);
            return;
        }
        // Anchor dashes to the source even when it is offscreen. Starting a
        // new dash at the viewport boundary would make dashes slide on pan.
        const PITCH: f32 = 9.;
        const DASH: f32 = 4.;
        let mut distance = (self.enter / PITCH).floor() * PITCH;
        while distance < self.exit {
            if distance + DASH > self.enter {
                emit(distance.max(self.enter), (distance + DASH).min(self.exit));
            }
            distance += PITCH;
        }
    }
}

#[derive(Default, PartialEq)]
pub(super) struct Edges(BTreeMap<EdgeStyle, Vec<ClippedEdge>>);

impl Edges {
    pub fn push(&mut self, style: EdgeStyle, line: ClippedEdge) {
        self.0.entry(style).or_default().push(line);
    }

    pub fn layer(self, moving: bool) -> AnyElement {
        // A live simulation changes the paths on every frame. Avoid creating
        // a new cached view just to replace it on the next step.
        if moving {
            return canvas(
                |_, _, _| (),
                move |bounds, (), window, _| self.paint(bounds.origin, window),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element();
        }
        CachedEdges(self).into_any_element()
    }

    fn paint(&self, origin: Point<Pixels>, window: &mut Window) {
        #[cfg(test)]
        EDGE_PAINTS.set(EDGE_PAINTS.get() + 1);
        for (style, group) in &self.0 {
            style.paint(group, origin, window);
        }
    }
}

#[derive(IntoElement)]
struct CachedEdges(Edges);

#[cfg(test)]
thread_local! {
    pub(super) static EDGE_PAINTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl RenderOnce for CachedEdges {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Keep only the previous frame. Reusing the view lets GPUI replay
        // its binned paths on unrelated redraws. A new view takes effect in
        // this frame, including when a pin or highlight changes in place.
        let layer = window.with_global_id("people-edges".into(), |id, window| {
            window.with_element_state(id, |previous: Option<Entity<Edges>>, _| {
                let layer = previous
                    .filter(|layer| *layer.read(cx) == self.0)
                    .unwrap_or_else(|| cx.new(|_| self.0));
                (layer.clone(), layer)
            })
        });
        // GPUI also invalidates the cached paint on bounds or clip changes.
        layer.cached(
            StyleRefinement::default()
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
        )
    }
}

impl Render for Edges {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layer = cx.entity();
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| layer.read(cx).paint(bounds.origin, window),
        )
        .size_full()
    }
}

impl EdgeStyle {
    fn paint(&self, edges: &[ClippedEdge], origin: Point<Pixels>, window: &mut Window) {
        // Every segment is straight with flat caps. Emit its four corners
        // directly, avoiding a general stroke expansion for each dash. Use
        // nonzero winding so overlapping edges of the same style stay filled.
        let mut path = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
            fill_rule: FillRule::NonZero,
        }));
        let half_width = f32::from(self.width) / 200.;
        for edge in edges {
            let start = origin + edge.start.map(px);
            let direction = edge.direction.map(px);
            let normal = point(-direction.y, direction.x) * half_width;
            edge.segments(self.dashed, |from, to| {
                let a = start + direction * from;
                let b = start + direction * to;
                path.move_to(a + normal);
                path.line_to(b + normal);
                path.line_to(b - normal);
                path.line_to(a - normal);
                path.close();
            });
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, rgb(self.color));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_make_way_for_the_ones_that_matter_more() {
        let name = Shape::new(110., 36.);
        let at = |x: f32, need| (point(x, 100.), name, need);
        // Side by side with room to spare, everyone has a name.
        assert_eq!(
            named(&[at(0., Need::Person), at(130., Need::Person)]),
            [true, true]
        );
        // Closer together, the one that is needed more keeps it.
        assert_eq!(
            named(&[at(0., Need::Person), at(60., Need::Found)]),
            [false, true]
        );
        // What is pointed at always has its name.
        assert_eq!(
            named(&[at(0., Need::Always), at(60., Need::Always)]),
            [true, true]
        );
        // A person's name would hide the brick next to it, a group's may.
        let crowded = |need| named(&[at(0., need), at(20., Need::Person), at(-20., Need::Person)]);
        assert_eq!(crowded(Need::Person), [false; 3]);
        assert_eq!(crowded(Need::Group), [true, false, false]);
    }

    #[test]
    fn clipped_dashes_keep_their_phase_in_both_directions() {
        let viewport = Viewport::new(point(px(-21.), px(-21.)), size(px(16.), px(16.)));
        let segments = |start, end, dashed| {
            let mut segments = Vec::new();
            viewport
                .clip_edge(start, end)
                .unwrap()
                .segments(dashed, |a, b| {
                    segments.push((a, b));
                });
            segments
        };
        // The padded viewport spans 19..39. Both outer dashes are partial.
        let left = point(0., 25.);
        let right = point(128., 25.);
        assert_eq!(segments(left, right, false), [(19., 39.)]);
        assert_eq!(
            segments(left, right, true),
            [(19., 22.), (27., 31.), (36., 39.)]
        );
        // From the bottom the first visible pixel falls in a gap.
        assert_eq!(
            segments(point(25., 128.), point(25., 0.), true),
            [(90., 94.), (99., 103.), (108., 109.)]
        );
    }
}

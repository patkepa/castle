//! The white block that marks where you are, and the stones it lights.
//!
//! GPUI measures the whole window before it paints any of it. Meanwhile the
//! place that should have the white offers itself. The block then takes its
//! next step, so the stones, the light and the strips are painted in agreement.

mod block;
mod castle;
mod course;
mod cursor;
mod dissolve;
mod flick;
mod frames;
mod glitch;
mod guest;
mod keep;
mod light;
mod mark;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

use chrono::NaiveDate;
use gpui::{
    App, BorderStyle, Bounds, Canvas, Corners, Div, Edges, ElementId, Pixels, Point, SharedString,
    Window, canvas, deferred, div, fill, point, prelude::*, px, quad, rgb, rgba,
};
use gpui_kit::base::StyledExt;

use super::motion;
use crate::theme::{LINE, MUTED, QUIET, StatusTone, TEXT};
use block::{Block, Role};
pub(super) use course::aside;
pub(super) use flick::heading;
use frames::FrameTimes;
pub(super) use glitch::Glitch;
pub(super) use guest::{GUEST, Tail, paint_guest, paint_name};
pub(super) use mark::mark;

/// Whether this build shows how long the white's moves take to draw.
pub(super) const SHOWS_FRAME_TIMES: bool = option_env!("CASTLE_FRAME_TIMES").is_some();

/// The ground that shows in the gaps between stones.
pub(super) const GROUND: u32 = 0x000000;
pub(super) const GAP: f32 = 3.;
/// Words on the white, and the quieter ones there.
pub(super) const INK: u32 = 0x000000;
pub(super) const SOFT_INK: u32 = 0x565656;
pub(super) const FADED_INK: u32 = 0x777777;
/// A stone in the pointer's hand, brighter than any it passes over.
pub(super) const HELD: u32 = 0x303030;
/// What pointing at a stone adds, as red, green, blue and opacity.
pub(super) const POINTED: u32 = 0xffffff0d;
/// How much brighter the stone of a selected tab or choice is.
pub(super) const SELECTED: f32 = 20.;
pub(super) const WHITE: u32 = 0xffffff;
const MAGENTA: u32 = 0xff2d9b;
const GREEN: u32 = 0x1fff95;
pub(super) const CORNER: Pixels = px(4.);
/// The corner of a stone that lies in a corner of the window.
pub(super) const OUTER_CORNER: Pixels = px(10.);

/// The grays of what is written on a stone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Inks {
    /// Titles, and words that have to stand out.
    pub title: u32,
    pub body: u32,
    /// Details that are only there for who looks for them.
    pub faint: u32,
    pub line: u32,
    /// The ground of a word or a button, as red, green, blue and opacity.
    pub ground: u32,
    pub pointed: u32,
}

impl Inks {
    pub fn status(self, tone: StatusTone) -> u32 {
        tone.ink(self == Self::ON_WHITE)
    }

    pub const ON_STONE: Self = Self {
        title: TEXT,
        body: QUIET,
        faint: MUTED,
        line: LINE,
        ground: 0xffffff12,
        pointed: 0xffffff24,
    };
    pub const ON_WHITE: Self = Self {
        title: INK,
        body: SOFT_INK,
        faint: FADED_INK,
        line: 0xd0d0d0,
        ground: 0x00000012,
        pointed: 0x00000024,
    };
}

/// Something the white can rest on.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Place {
    App(usize),
    /// The castle on the home screen.
    Castle,
    /// A row of the sidebar.
    Row(ElementId),
    Note(SharedString),
    Folder(SharedString),
    Task(SharedString),
    /// A person or group, in the graph or a list.
    Person(SharedString),
    /// An event in the calendar, or the name of a day there.
    Event(SharedString),
    Day(NaiveDate),
    /// A card on a canvas.
    Card(SharedString),
    SheetCell(usize, usize, usize),
    Video(SharedString),
    /// An answer that Return would give.
    Choice(SharedString),
    /// What an agent is doing now.
    Work,
    /// The text cursor of a note. The number changes when it goes elsewhere
    /// without typing.
    Caret(u64),
}

/// The block, shared by everything it rests on or lights.
#[derive(Clone, Default)]
pub(super) struct Brick(Rc<RefCell<State>>);

/// A dark block that fills its parent and catches the light of the white.
pub(super) struct Stone {
    brick: Brick,
    place: Option<Place>,
    offer: Option<Role>,
    face: Face,
}

#[derive(Clone, Copy)]
struct Face {
    /// How much brighter it is than other stones, even in the dark.
    base: f32,
    /// How much of the light it takes, from 0 to 1.
    share: f32,
    /// A color someone gave it, which only shows through.
    tint: Option<u32>,
    corners: Corners<Pixels>,
}

impl Default for Face {
    fn default() -> Self {
        Self {
            base: 0.,
            share: 1.,
            tint: None,
            corners: Corners::all(CORNER),
        }
    }
}

impl Stone {
    pub(super) fn base(mut self, base: f32) -> Self {
        self.face.base = base;
        self
    }

    pub(super) fn share(mut self, share: f32) -> Self {
        self.face.share = share;
        self
    }

    pub(super) fn tint(mut self, tint: Option<u32>) -> Self {
        self.face.tint = tint;
        self
    }

    pub(super) fn corners(mut self, corners: Corners<Pixels>) -> Self {
        self.face.corners = corners;
        self
    }

    /// Sidebars and details lie back and take little light.
    pub(super) fn back(self) -> Self {
        self.base(-4.).share(0.18)
    }
}

/// Lies over a stone and brightens it while its `group` is pointed at.
pub(super) fn pointed(group: &'static str, corners: Corners<Pixels>) -> Div {
    div()
        .absolute()
        .inset_0()
        .corner_radii(corners)
        .group_hover(group, |stone| stone.bg(rgba(POINTED)))
}

impl IntoElement for Stone {
    type Element = Canvas<()>;

    fn into_element(self) -> Self::Element {
        let Self {
            brick,
            place,
            offer,
            face,
        } = self;
        let measured = brick.clone();
        let offered = offer.zip(place.clone());
        canvas(
            move |bounds, window, _| {
                if let Some((role, place)) = offered {
                    measured.offer_in(place, bounds, window.content_mask().bounds, role);
                }
            },
            move |bounds, _, window, _| {
                if place.as_ref().is_some_and(|place| brick.rests_on(place)) {
                    brick.paint_white(bounds, face.corners, window);
                } else {
                    brick.paint_stone(face, bounds, window);
                    if let Some(place) = place {
                        brick.paint_dissolve(&place, bounds, face.corners, window);
                    }
                }
            },
        )
        .absolute()
        .inset_0()
    }
}

#[derive(Default)]
struct State {
    block: Block,
    passive: bool,
    /// Where the white belongs in this frame, and the part of it in view.
    offer: Option<(Place, Bounds<Pixels>)>,
    role: Role,
    /// Whether the block needs another frame after this one.
    moving: bool,
    /// Whether another app is in front. The white is only an outline then.
    away: bool,
    /// What is missing from the full light, from 0 to 1.
    dimmed: f32,
    times: FrameTimes,
}

impl State {
    /// How much of the light there is, from 0 to 1.
    fn strength(&self) -> f32 {
        (1. - self.dimmed) * self.block.brightness() * if self.away { 0.5 } else { 1. }
    }
}

impl Brick {
    /// A background for its parent. With a `place` it asks for the white.
    pub(super) fn stone(&self, place: Option<Place>) -> Stone {
        Stone {
            brick: self.clone(),
            place,
            offer: Some(Role::Normal),
            face: Face::default(),
        }
    }

    /// Mark the current offer (or none) as the fallback for a selection.
    /// Only changes between this and a selectable stone dissolve in place.
    pub(super) fn selection_fallback(&self) -> impl IntoElement + use<> {
        let brick = self.clone();
        canvas(
            move |_, _, _| {
                let mut state = brick.0.borrow_mut();
                if !state.passive {
                    state.role = Role::Fallback;
                }
            },
            |_, _, _, _| (),
        )
        .absolute()
    }

    /// Keep a deselected stone's identity so the white can dissolve under its content.
    pub(super) fn selectable(&self, place: Place, selected: bool) -> Stone {
        Stone {
            offer: selected.then_some(Role::Item),
            ..self.stone(Some(place))
        }
    }

    /// The selected row of a sidebar. It has the white while nothing on the
    /// page does.
    pub(super) fn row(&self, place: Place) -> Stone {
        self.stone(Some(place))
            .base(16.)
            .share(0.)
            .corners(Corners::all(px(7.)))
    }

    /// A stone with room for something on it.
    pub(super) fn slab(&self) -> Div {
        self.slab_of(self.stone(None))
    }

    pub(super) fn slab_of(&self, stone: Stone) -> Div {
        div().relative().child(stone)
    }

    /// Lets the white rest on a part of a larger stone.
    pub(super) fn spot(&self, place: Place, corner: Pixels) -> impl IntoElement + use<> {
        self.spot_in(place, corner, None)
    }

    /// The same in a `view` that is still unfolding. The white sets off for all
    /// of the place then, and not just for what is uncovered so far.
    pub(super) fn spot_in(
        &self,
        place: Place,
        corner: Pixels,
        view: Option<Bounds<Pixels>>,
    ) -> impl IntoElement + use<> {
        let (measured, painted, offered) = (self.clone(), self.clone(), place.clone());
        canvas(
            move |bounds, window, _| match view {
                Some(view) => measured.offer_in(offered, bounds, view, Role::Normal),
                None => measured.offer(offered, bounds, window),
            },
            move |bounds, _, window, _| painted.paint_at(&place, bounds, corner, window),
        )
        .absolute()
        .inset_0()
    }

    /// Paints small stones over their parent, each at a place of its own, with
    /// a gap around it and as bright as the number beside it.
    pub(super) fn scatter(&self, stones: Vec<(Bounds<Pixels>, f32)>) -> impl IntoElement + use<> {
        let brick = self.clone();
        canvas(
            |_, _, _| (),
            move |area, _, window, _| {
                for (stone, _) in &stones {
                    let around = (*stone + area.origin).dilate(px(GAP));
                    window.paint_quad(fill(around, rgb(GROUND)).corner_radii(CORNER));
                }
                for (stone, base) in stones {
                    let face = Face {
                        base,
                        corners: Corners::all(px(2.)),
                        ..Face::default()
                    };
                    brick.paint_stone(face, stone + area.origin, window);
                }
            },
        )
        .absolute()
        .inset_0()
    }

    /// Puts a stone behind each tab. The white belongs to the selected one, or
    /// to `position` between two of them while a swipe drags it along.
    pub(super) fn tabs(&self, tabs: Div, selected: Option<usize>, position: Option<f32>) -> Div {
        let bounds = Rc::new(Cell::new((Vec::new(), None)));
        let measured = bounds.clone();
        let (offers, painted) = (self.clone(), self.clone());
        let tabs = tabs.on_children_prepainted(move |stones, window, _| {
            let white = position.and_then(|position| motion::highlight(&stones, position));
            if let (Some(index), Some(white)) = (selected, white) {
                offers.offer(Place::App(index), white, window);
            }
            measured.set((stones, white));
        });
        let stones = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let (stones, white) = bounds.take();
                for (index, stone) in stones.into_iter().enumerate() {
                    let mut face = Face::default();
                    if selected == Some(index) {
                        face.base = SELECTED;
                    }
                    painted.paint_stone(face, stone, window);
                }
                if let (Some(index), Some(white)) = (selected, white) {
                    painted.paint_at(&Place::App(index), white, CORNER, window);
                }
            },
        );
        div()
            .relative()
            .flex()
            .flex_none()
            .child(stones.absolute().inset_0())
            .child(tabs)
    }

    /// Bracket the background layer of an interactive navigation transition.
    /// Prepaint and paint both walk the layers in order.
    pub(super) fn passive_layer(&self, passive: bool) -> impl IntoElement + use<> {
        let (measured, painted) = (self.clone(), self.clone());
        canvas(
            move |_, _, _| measured.0.borrow_mut().passive = passive,
            move |_, _, _, _| painted.0.borrow_mut().passive = passive,
        )
        .absolute()
    }

    /// The frontmost sheet has its own selection or none at all.
    pub(super) fn cover(&self) -> impl IntoElement + use<> {
        let brick = self.clone();
        canvas(
            move |_, _, _| {
                let mut state = brick.0.borrow_mut();
                state.offer = None;
                state.role = Role::Normal;
            },
            |_, _, _, _| (),
        )
        .absolute()
    }

    /// Asks for the white. The last offer in a frame gets it.
    pub(super) fn offer(&self, place: Place, bounds: Bounds<Pixels>, window: &Window) {
        self.offer_in(place, bounds, window.content_mask().bounds, Role::Normal);
    }

    fn offer_in(&self, place: Place, bounds: Bounds<Pixels>, view: Bounds<Pixels>, role: Role) {
        let mut state = self.0.borrow_mut();
        if state.passive {
            return;
        }
        // Out of view, the nearest edge of the view stands in for the place.
        let nearest = |corner: Point<Pixels>| {
            point(
                corner.x.max(view.left()).min(view.right()),
                corner.y.max(view.top()).min(view.bottom()),
            )
        };
        let seen = Bounds::from_corners(nearest(bounds.origin), nearest(bounds.bottom_right()));
        state.offer = Some((place, seen));
        state.role = role;
    }

    /// Moves the block on and paints it on its way. This has to come after
    /// everything that asks for the white.
    pub(super) fn flight(&self) -> impl IntoElement + use<> {
        let (measured, painted) = (self.clone(), self.clone());
        canvas(
            move |_, window, cx| {
                let state = &mut *measured.0.borrow_mut();
                let now = cx.background_executor().now();
                state.block.glitch = Glitch::effects(cx);
                state.moving = state.block.step(
                    state.offer.take(),
                    std::mem::take(&mut state.role),
                    now,
                    cx.reduce_motion() || state.away,
                );
                if state.moving {
                    window.request_animation_frame();
                }
            },
            move |_, _, window, cx| painted.paint_strips(window, cx),
        )
        .absolute()
    }

    /// Finds out once what the castle looks like.
    fn know_castle(&self, cx: &App) {
        let castle = &mut self.0.borrow_mut().block.castle;
        if castle.is_empty() {
            *castle = castle::parts(cx);
        }
    }

    /// Whether the white has gone out for a moment.
    fn failing(&self) -> bool {
        self.0.borrow().dimmed > 0.8
    }

    /// Shows how long the frames of the last move took from `start` to the end
    /// of painting, which is why nothing may be painted after this.
    pub(super) fn frame_times(&self, start: Instant) -> impl IntoElement + use<> {
        let brick = self.clone();
        let last_move = self.0.borrow().times.last_move.clone();
        let end = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let state = &mut *brick.0.borrow_mut();
                if state.times.add(start.elapsed(), state.moving) {
                    window.request_animation_frame();
                }
            },
        );
        let label = div()
            .absolute()
            .left_4()
            .bottom_4()
            .bg(rgb(GROUND))
            .text_xs()
            .text_color(rgb(MUTED))
            .children(last_move)
            .child(end.size_0());
        deferred(label).with_priority(usize::MAX)
    }

    /// Whether the words at this place are on white.
    pub(super) fn is_on(&self, place: &Place) -> bool {
        let state = self.0.borrow();
        !state.away && state.dimmed <= 0.8 && state.block.is_on(place)
    }

    /// The grays of the words at this place.
    pub(super) fn inks(&self, place: &Place) -> Inks {
        if self.is_on(place) {
            Inks::ON_WHITE
        } else {
            Inks::ON_STONE
        }
    }

    fn rests_on(&self, place: &Place) -> bool {
        let state = self.0.borrow();
        !state.passive && state.block.rests_on(place)
    }

    /// Paints the white if it rests here, for a place without a stone.
    pub(super) fn paint_at(
        &self,
        place: &Place,
        bounds: Bounds<Pixels>,
        corner: Pixels,
        window: &mut Window,
    ) {
        if self.rests_on(place) {
            self.paint_white(bounds, Corners::all(corner), window);
        } else {
            self.paint_dissolve(place, bounds, Corners::all(corner), window);
        }
    }

    fn paint_dissolve(
        &self,
        place: &Place,
        bounds: Bounds<Pixels>,
        corners: Corners<Pixels>,
        window: &mut Window,
    ) {
        let state = self.0.borrow();
        if !state.passive
            && let Some(shown) = state.block.dissolving_at(place)
        {
            let color = if self.failing() { 0x1c1c1c } else { WHITE };
            dissolve::paint(
                bounds,
                corners,
                rgb(color),
                shown,
                state.block.glitch,
                window,
            );
        }
    }

    /// The gray of words to be read, brighter the closer they are to the
    /// white. `bounds` is where they were in the last frame.
    pub(super) fn reading_gray(&self, bounds: Option<Bounds<Pixels>>) -> u32 {
        let state = self.0.borrow();
        let light = bounds.zip(state.block.outline());
        let light = light.map_or(0., |(words, white)| light::reading(words, white));
        light::reading_gray(light * state.strength())
    }

    fn paint_stone(&self, face: Face, bounds: Bounds<Pixels>, window: &mut Window) {
        if !bounds.intersects(&window.content_mask().bounds) {
            return;
        }
        let (mut brightness, mut lit) = (0., Default::default());
        let state = self.0.borrow();
        if let Some(white) = state.block.outline() {
            brightness = light::light(bounds, white) * face.share * state.strength();
            if face.share == 1. {
                lit = light::edge(bounds, white, brightness);
            }
        }
        drop(state);
        let gray = rgb(u32::from(light::gray(face.base, brightness)) * 0x010101);
        let ground = face
            .tint
            .map_or(gray, |tint| gray.blend(rgba(tint << 8 | 0x2e)));
        let (edges, glow) = lit;
        window.paint_quad(quad(
            bounds,
            face.corners,
            ground,
            edges,
            rgb(WHITE).opacity(glow),
            BorderStyle::Solid,
        ));
    }

    /// The white itself: only its outline while another app is in front, and
    /// nearly dark while the light fails.
    fn paint_white(&self, bounds: Bounds<Pixels>, corners: Corners<Pixels>, window: &mut Window) {
        let (away, failing) = (self.0.borrow().away, self.failing());
        let (ground, line) = match (away, failing) {
            (true, _) => (0x0c0c0c, px(1.5)),
            (_, true) => (0x1c1c1c, px(0.)),
            _ => (WHITE, px(0.)),
        };
        let edges = Edges::all(line);
        let line = rgb(WHITE);
        window.paint_quad(quad(
            bounds,
            corners,
            rgb(ground),
            edges,
            line,
            BorderStyle::Solid,
        ));
    }

    fn paint_strips(&self, window: &mut Window, cx: &App) {
        let state = self.0.borrow();
        let strips = state.block.strips();
        let shown = state.block.brightness();
        for (color, side) in [(MAGENTA, -1.), (GREEN, 1.)] {
            for strip in strips.iter().filter(|strip| strip.edge != Point::default()) {
                window.paint_quad(fill(
                    strip.bounds + strip.edge * side,
                    rgb(color).opacity(shown),
                ));
            }
        }
        for strip in strips {
            if let Some(whole) = strip.castle {
                // Its edges are smooth, so they reach a little further.
                let clip = strip.bounds.extend(Edges {
                    left: px(4.),
                    right: px(4.),
                    ..Default::default()
                });
                castle::paint(whole, clip, WHITE, window, cx);
            } else {
                dissolve::paint(
                    strip.bounds,
                    strip.corners,
                    rgb(WHITE),
                    shown,
                    state.block.glitch,
                    window,
                );
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use gpui::{Bounds, Pixels, Point, Window, px, rgb};

    /// How bright the stone at a point is, from 0 to 255.
    pub(in crate::ui) fn gray(window: &Window, point: Point<Pixels>) -> f32 {
        let point = point.scale(window.scale_factor());
        window
            .painted_quads()
            .iter()
            .rev()
            .filter(|quad| {
                quad.bounds
                    .intersect(&quad.content_mask.bounds)
                    .contains(&point)
            })
            .find_map(|quad| quad.background.as_solid().filter(|color| color.a == 1.))
            .map_or(0., |color| color.l * 255.)
    }

    /// The visible part of the white block, or of each strip while it moves.
    /// Text cursors are white too, but narrower than any strip.
    pub(in crate::ui) fn white(window: &Window) -> Vec<Bounds<Pixels>> {
        let scale = window.scale_factor();
        let mut shapes = Vec::new();
        // One rounded shape is painted in several pieces with the same bounds.
        for quad in window.painted_quads() {
            let visible = quad.bounds.intersect(&quad.content_mask.bounds);
            if quad.background != rgb(0xffffff).into()
                || quad.bounds.size.width.0 < 30. * scale
                || visible.is_empty()
            {
                continue;
            }
            match shapes.iter_mut().find(|(shape, _)| *shape == quad.bounds) {
                Some((_, seen)) => *seen = visible.union(seen),
                None => shapes.push((quad.bounds, visible)),
            }
        }
        shapes
            .into_iter()
            .map(|(_, seen)| seen.map(|value| px(value.0 / scale)))
            .collect()
    }
}

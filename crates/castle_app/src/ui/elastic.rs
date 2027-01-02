//! Rubber banding for touch scroll views.
//!
//! GPUI clamps a scroll view at its ends, so a finger dragging past the top
//! or bottom, or across a list too short to scroll, moves nothing. [`elastic`]
//! wraps a scroll view so that such a drag stretches the content with
//! resistance and springs it back on release, and a fling that reaches an end
//! bounces off it. Only touch scrolling stretches: wheels and trackpads keep
//! GPUI's behavior.
//!
//! The wrapper listens in the capture phase, before the scroll view moves, so
//! it can tell whether the view was already at an end and can take the
//! finger's movement while the content is stretched.

use std::{cell::RefCell, rc::Rc, time::Instant};

use gpui::{
    AnyElement, App, Bounds, ContentMask, DispatchPhase, Div, Element, ElementId, GlobalElementId,
    HitboxBehavior, InspectorElementId, IntoElement, LayoutId, ListState, Pixels, RenderOnce,
    ScrollEvent, ScrollHandle, ScrollSource, Stateful, StatefulInteractiveElement, TouchPhase,
    UniformListScrollHandle, Window, point, px,
};

/// How strongly the content resists stretching. `UIScrollView` uses 0.55.
const RESISTANCE: f32 = 0.55;
/// How fast a spring settles, per second. The critically damped spring
/// settles in about 0.4 s, close to `UIScrollView`.
const SPRING_RATE: f32 = 14.;
/// The fastest fling, in pixels per second, a bounce takes its height from,
/// which keeps a hard fling's bounce to about 65 px.
const MAX_BOUNCE_SPEED: f32 = 2500.;
/// A spring closer to rest than this, in pixels, has settled.
const REST: f32 = 0.5;

/// The stretch of one scroll view, kept across frames like a [`ScrollHandle`].
#[derive(Clone, Default)]
pub(in crate::ui) struct Elastic(Rc<RefCell<Stretch>>);

impl Elastic {
    /// How far the content is drawn from its place, positive when it is
    /// pulled down past the top.
    #[cfg(test)]
    fn offset(&self, now: Instant) -> f32 {
        self.0.borrow().offset(now)
    }
}

/// What the wrapped scroll view reports about its ends.
#[derive(Clone)]
pub(in crate::ui) enum ScrollEdges {
    Handle(ScrollHandle),
    List(ListState),
}

impl From<&ScrollHandle> for ScrollEdges {
    fn from(handle: &ScrollHandle) -> Self {
        Self::Handle(handle.clone())
    }
}

impl From<&UniformListScrollHandle> for ScrollEdges {
    fn from(handle: &UniformListScrollHandle) -> Self {
        Self::Handle(handle.0.borrow().base_handle.clone())
    }
}

impl From<&ListState> for ScrollEdges {
    fn from(state: &ListState) -> Self {
        Self::List(state.clone())
    }
}

impl ScrollEdges {
    fn at_ends(&self) -> Ends {
        match self {
            Self::Handle(handle) => {
                // The offset is negative once scrolled, and is clamped only
                // when the view next lays out.
                let offset = f32::from(handle.offset().y);
                let max = f32::from(handle.max_offset().y);
                Ends {
                    top: offset >= -REST,
                    bottom: offset <= REST - max,
                }
            }
            Self::List(state) => {
                // A virtual list can reach its last row with earlier rows
                // still unmeasured. Use that row when the total is unknown.
                let bottom = state.is_scrolled_to_end().unwrap_or_else(|| {
                    let count = state.item_count();
                    if state.logical_scroll_top().item_ix >= count {
                        return true;
                    }
                    let last = count - 1;
                    state.bounds_for_item(last).is_some_and(|row| {
                        row.bottom() <= state.viewport_bounds().bottom() + px(REST)
                    })
                });
                Ends {
                    top: f32::from(state.scroll_px_offset_for_scrollbar().y) >= -REST,
                    bottom,
                }
            }
        }
    }
}

/// Whether a scroll view rests at its top and at its bottom. A view too short
/// to scroll is at both.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ends {
    top: bool,
    bottom: bool,
}

#[derive(Default)]
struct Stretch {
    /// The finger's travel past the end, positive past the top. The content
    /// moves by the resisted [`band`] of it.
    pull: f32,
    /// The motion back to rest after a release or a bounce.
    spring: Option<Spring>,
    /// A finger is on the screen, rather than momentum moving the view.
    dragging: bool,
    /// The rest of the gesture's momentum is swallowed, because the content
    /// is springing back from a stretch or a bounce.
    absorbing: bool,
    /// When the last scroll step arrived, to measure a fling's speed.
    last_step: Option<Instant>,
    /// The scroll view's height, which sets how far it can stretch.
    extent: f32,
}

/// A critically damped spring towards zero.
#[derive(Clone, Copy, Debug)]
struct Spring {
    from: f32,
    velocity: f32,
    started: Instant,
}

impl Spring {
    fn position(self, now: Instant) -> f32 {
        let t = now.saturating_duration_since(self.started).as_secs_f32();
        (self.from + (self.velocity + SPRING_RATE * self.from) * t) * (-SPRING_RATE * t).exp()
    }

    fn settled(self, now: Instant) -> bool {
        let t = now.saturating_duration_since(self.started).as_secs_f32();
        // A bounce starts at zero, so wait until it has turned back.
        t * SPRING_RATE > 1. && self.position(now).abs() < REST
    }
}

/// The resisted distance the content moves for `pull` of finger travel in a
/// view `extent` tall. Starts at `RESISTANCE` and approaches `extent`.
fn band(pull: f32, extent: f32) -> f32 {
    if extent <= 0. {
        return 0.;
    }
    let travel = pull.abs();
    pull.signum() * (1. - 1. / (travel * RESISTANCE / extent + 1.)) * extent
}

/// The finger travel that [`band`] turns into `offset`.
fn unband(offset: f32, extent: f32) -> f32 {
    if extent <= 0. {
        return 0.;
    }
    let shown = offset.abs().min(extent * 0.99);
    offset.signum() * shown * extent / (RESISTANCE * (extent - shown))
}

impl Stretch {
    fn offset(&self, now: Instant) -> f32 {
        match self.spring {
            Some(spring) => spring.position(now),
            None => band(self.pull, self.extent),
        }
    }

    fn animating(&mut self, now: Instant) -> bool {
        if self.spring.is_some_and(|spring| spring.settled(now)) {
            self.spring = None;
        }
        self.spring.is_some()
    }

    /// Handles one touch scroll step of `delta` pixels, positive when the
    /// finger moves down. Returns whether the stretch took the step, so the
    /// scroll view must not.
    fn step(&mut self, phase: TouchPhase, delta: f32, ends: Ends, now: Instant) -> bool {
        let interval = self
            .last_step
            .replace(now)
            .map_or(1. / 60., |last| now.duration_since(last).as_secs_f32());
        match phase {
            TouchPhase::Started => {
                // A finger catching the content mid-spring holds it there.
                if let Some(spring) = self.spring.take() {
                    self.pull = unband(spring.position(now), self.extent);
                }
                self.dragging = true;
                self.absorbing = false;
                self.drag(delta, ends)
            }
            TouchPhase::Moved if self.dragging => self.drag(delta, ends),
            TouchPhase::Moved if self.absorbing => true,
            TouchPhase::Moved => {
                let outward = (delta > 0. && ends.top) || (delta < 0. && ends.bottom);
                if !outward {
                    return false;
                }
                let speed = delta / interval.max(1. / 120.);
                self.spring = Some(Spring {
                    from: 0.,
                    velocity: speed.clamp(-MAX_BOUNCE_SPEED, MAX_BOUNCE_SPEED),
                    started: now,
                });
                self.absorbing = true;
                true
            }
            TouchPhase::Ended | TouchPhase::Cancelled if self.dragging => {
                self.dragging = false;
                if self.pull == 0. {
                    return false;
                }
                self.spring = Some(Spring {
                    from: band(self.pull, self.extent),
                    velocity: 0.,
                    started: now,
                });
                self.pull = 0.;
                self.absorbing = true;
                true
            }
            TouchPhase::Ended | TouchPhase::Cancelled => std::mem::take(&mut self.absorbing),
        }
    }

    fn drag(&mut self, delta: f32, ends: Ends) -> bool {
        if self.pull != 0. {
            let pull = self.pull + delta;
            // Pushing the content back past its place ends the stretch; the
            // view scrolls from the next step.
            self.pull = if pull.signum() == self.pull.signum() {
                pull
            } else {
                0.
            };
            return true;
        }
        if (delta > 0. && ends.top) || (delta < 0. && ends.bottom) {
            self.pull = delta;
            return true;
        }
        false
    }
}

/// Finish a vertical scrolling div. Use the tracked variant when navigation,
/// keyboard selection or an anchor already owns the scroll position.
pub(in crate::ui) trait ElasticScrollExt {
    fn elastic_scroll(self) -> ScrollDiv;
    fn elastic_scroll_with(self, scroll: &ScrollHandle) -> ElasticScroll;
}

impl ElasticScrollExt for Stateful<Div> {
    fn elastic_scroll(self) -> ScrollDiv {
        ScrollDiv(self)
    }

    fn elastic_scroll_with(self, scroll: &ScrollHandle) -> ElasticScroll {
        let id = Element::id(&self).expect("a stateful div has an id");
        elastic(id, self.overflow_y_scroll().track_scroll(scroll), scroll)
    }
}

#[derive(IntoElement)]
pub(in crate::ui) struct ScrollDiv(Stateful<Div>);

impl RenderOnce for ScrollDiv {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = Element::id(&self.0).expect("a stateful div has an id");
        let handle = window.use_keyed_state(id, cx, |_, _| ScrollHandle::new());
        self.0.elastic_scroll_with(handle.read(cx))
    }
}

/// Wrap a virtual list without changing its layout or scroll position.
pub(in crate::ui) fn elastic(
    id: impl Into<ElementId>,
    child: impl IntoElement,
    edges: impl Into<ScrollEdges>,
) -> ElasticScroll {
    ElasticScroll {
        id: id.into(),
        child: child.into_any_element(),
        edges: edges.into(),
        on_scroll: None,
    }
}

type ScrollListener = Box<dyn Fn(&ScrollEvent, &mut Window, &mut App)>;

pub(in crate::ui) struct ElasticScroll {
    id: ElementId,
    child: AnyElement,
    edges: ScrollEdges,
    on_scroll: Option<ScrollListener>,
}

impl ElasticScroll {
    /// Observe scrolls even when the spring takes the entire movement.
    pub(in crate::ui) fn on_scroll(
        mut self,
        listener: impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_scroll = Some(Box::new(listener));
        self
    }
}

impl Element for ElasticScroll {
    type RequestLayoutState = ();
    type PrepaintState = (gpui::Hitbox, Elastic, Option<ContentMask<Pixels>>);

    fn id(&self) -> Option<ElementId> {
        // Moving a task card between columns relies on the list's original
        // element path. Scope only the spring state, never the children.
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        // Inserted before the child, the hitbox lies behind its content and
        // never takes a tap from it.
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        // A view that leaves the screen mid-drag drops its stretch. Its
        // actual scroll handle can live on in the navigation history.
        let key = (self.id.clone(), "elastic").into();
        let elastic = window.with_global_id(key, |id, window| {
            window.with_element_state(id, |state: Option<Elastic>, _| {
                let state = state.unwrap_or_default();
                (state.clone(), state)
            })
        });
        let offset = {
            let mut stretch = elastic.0.borrow_mut();
            stretch.extent = f32::from(bounds.size.height);
            let now = cx.background_executor().now();
            if cx.reduce_motion() {
                stretch.spring = None;
            } else if stretch.animating(now) {
                window.request_animation_frame();
            }
            stretch.offset(now)
        };
        // Clip the displaced content, but leave shadows and focus rings
        // alone when the view is at rest.
        let mask = (offset != 0.).then_some(ContentMask { bounds });
        window.with_content_mask(mask, |window| {
            window.with_element_offset(point(px(0.), px(offset)), |window| {
                self.child.prepaint(window, cx);
            });
        });
        (hitbox, elastic, mask)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        (hitbox, elastic, mask): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let on_scroll = self.on_scroll.take();
        let hitbox = hitbox.clone();
        let stretch = elastic.clone();
        let edges = self.edges.clone();
        let view = window.current_view();
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture || !hitbox.should_handle_scroll(window) {
                return;
            }
            if let Some(listener) = &on_scroll {
                listener(event, window, cx);
            }
            if event.source != ScrollSource::Touch {
                return;
            }
            let delta = event.delta.pixel_delta(window.line_height());
            if delta.x.abs() > delta.y.abs() {
                return;
            }
            let taken = stretch.0.borrow_mut().step(
                event.touch_phase,
                f32::from(delta.y),
                edges.at_ends(),
                cx.background_executor().now(),
            );
            if taken {
                cx.stop_propagation();
                cx.notify(view);
            }
        });
        window.with_content_mask(*mask, |window| {
            self.child.paint(window, cx);
        });
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const TOP: Ends = Ends {
        top: true,
        bottom: false,
    };
    const MIDDLE: Ends = Ends {
        top: false,
        bottom: false,
    };
    const BOTH: Ends = Ends {
        top: true,
        bottom: true,
    };

    fn stretch() -> Stretch {
        Stretch {
            extent: 800.,
            ..Stretch::default()
        }
    }

    #[test]
    fn band_follows_the_finger_at_first_and_never_reaches_the_extent() {
        assert!((band(4., 800.) - 4. * RESISTANCE).abs() < 0.1);
        assert!(band(10_000., 800.) < 800.);
        assert!(band(-200., 800.) < 0.);
        assert!((unband(band(150., 800.), 800.) - 150.).abs() < 0.01);
    }

    #[test]
    fn dragging_down_at_the_top_stretches_instead_of_scrolling() {
        let now = Instant::now();
        let mut stretch = stretch();
        assert!(stretch.step(TouchPhase::Started, 10., TOP, now));
        assert!(stretch.step(TouchPhase::Moved, 40., TOP, now));
        assert!(stretch.offset(now) > 0.);
        assert!(stretch.offset(now) < 50.);
    }

    #[test]
    fn dragging_in_the_middle_of_a_list_scrolls_it() {
        let now = Instant::now();
        let mut stretch = stretch();
        assert!(!stretch.step(TouchPhase::Started, 10., MIDDLE, now));
        assert!(!stretch.step(TouchPhase::Moved, -10., MIDDLE, now));
        assert!(!stretch.step(TouchPhase::Ended, 0., MIDDLE, now));
        assert_eq!(stretch.offset(now), 0.);
    }

    #[test]
    fn a_list_too_short_to_scroll_stretches_both_ways() {
        let now = Instant::now();
        let mut stretch = stretch();
        assert!(stretch.step(TouchPhase::Started, -20., BOTH, now));
        assert!(stretch.offset(now) < 0.);
    }

    #[test]
    fn pushing_back_past_rest_hands_the_drag_to_the_list() {
        let now = Instant::now();
        let mut stretch = stretch();
        stretch.step(TouchPhase::Started, 20., TOP, now);
        assert!(stretch.step(TouchPhase::Moved, -30., TOP, now));
        assert_eq!(stretch.offset(now), 0.);
        assert!(!stretch.step(TouchPhase::Moved, -10., TOP, now));
    }

    #[test]
    fn releasing_springs_back_and_swallows_momentum() {
        let start = Instant::now();
        let mut stretch = stretch();
        stretch.step(TouchPhase::Started, 60., TOP, start);
        let stretched = stretch.offset(start);
        assert!(stretch.step(TouchPhase::Ended, 0., TOP, start));
        assert!(stretch.step(TouchPhase::Moved, 30., TOP, start));
        let later = start + Duration::from_millis(100);
        assert!(stretch.offset(later) < stretched);
        assert!(stretch.offset(later) > 0.);
        let settled = start + Duration::from_secs(1);
        assert!(!stretch.animating(settled));
        assert_eq!(stretch.offset(settled), 0.);
        assert!(stretch.step(TouchPhase::Ended, 0., TOP, settled));
        assert!(!stretch.step(TouchPhase::Started, -5., MIDDLE, settled));
    }

    #[test]
    fn a_fling_into_the_top_bounces_off_it() {
        let start = Instant::now();
        let mut stretch = stretch();
        stretch.step(TouchPhase::Started, 10., MIDDLE, start);
        stretch.step(TouchPhase::Ended, 30., MIDDLE, start);
        let frame = start + Duration::from_millis(16);
        assert!(!stretch.step(TouchPhase::Moved, 30., MIDDLE, frame));
        let edge = frame + Duration::from_millis(16);
        assert!(stretch.step(TouchPhase::Moved, 30., TOP, edge));
        let peak = edge + Duration::from_secs_f32(1. / SPRING_RATE);
        assert!(stretch.offset(peak) > 10.);
        assert!(stretch.offset(peak) < 70.);
        assert!(!stretch.animating(edge + Duration::from_secs(1)));
    }

    #[test]
    fn catching_a_spring_holds_the_content_where_it_is() {
        let start = Instant::now();
        let mut stretch = stretch();
        stretch.step(TouchPhase::Started, 80., TOP, start);
        stretch.step(TouchPhase::Ended, 0., TOP, start);
        let caught = start + Duration::from_millis(60);
        let shown = stretch.offset(caught);
        stretch.step(TouchPhase::Started, 0., TOP, caught);
        assert!((stretch.offset(caught) - shown).abs() < 0.5);
    }

    #[test]
    fn the_handle_is_shared_between_frames() {
        let elastic = Elastic::default();
        elastic.0.borrow_mut().extent = 800.;
        let now = Instant::now();
        elastic
            .clone()
            .0
            .borrow_mut()
            .step(TouchPhase::Started, 40., TOP, now);
        assert!(elastic.offset(now) > 0.);
    }
}

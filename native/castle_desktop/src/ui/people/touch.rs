//! Touch gestures on the relationship graph, for iPhone and iPad.
//!
//! A finger that lands on empty space owns its touch: it pans the graph
//! freely in both directions and flings it on release, a tap clears the
//! selection, and a double tap zooms in around the finger. Touches that land
//! on a person fall through to the node, so it can still be tapped or held
//! for its menu. Pinching, and the two-finger tap that zooms out, arrive from
//! UIKit through `canvas::magnify`.

use super::*;
use gpui::{Bounds, DispatchPhase, HitboxBehavior, TouchDragEvent, TouchPhase};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

/// How far a finger travels before a touch stops being a tap.
const SLOP: f32 = 8.;
/// Extra reach around a node, so a slightly wide tap still lands on it.
const NODE_REACH: f32 = 6.;
const DOUBLE_TAP_INTERVAL: Duration = Duration::from_millis(300);
const DOUBLE_TAP_SLOP: f32 = 40.;
const DOUBLE_TAP_ZOOM: f32 = 2.;
/// How quickly a fling slows, as an exponential rate per second.
const FLING_FRICTION: f32 = 4.5;
/// Release speeds below this, in points per second, do not fling.
const FLING_MIN_SPEED: f32 = 120.;
const FLING_STOP_SPEED: f32 = 12.;
/// A finger resting this long before it lifts had stopped moving.
const FLING_RESTED: Duration = Duration::from_millis(80);

/// A node's center within the graph, and how close a touch must land to it.
pub(super) type NodeTarget = (Point<Pixels>, Pixels);

#[derive(Default)]
pub(super) struct GraphTouch {
    pan: Option<Pan>,
    fling: Option<Fling>,
    last_tap: Option<(Instant, Point<Pixels>)>,
}

struct Pan {
    start: Point<Pixels>,
    last: Point<Pixels>,
    at: Instant,
    moved: bool,
    /// Smoothed finger speed, in points per second.
    velocity: (f32, f32),
}

struct Fling {
    velocity: (f32, f32),
    at: Instant,
}

impl GraphTouch {
    /// Moves `origin` along a fling for the time since the last frame,
    /// returning whether the fling continues.
    pub(super) fn step_fling(&mut self, origin: &mut Point<Pixels>) -> bool {
        let Some(fling) = &mut self.fling else {
            return false;
        };
        let now = Instant::now();
        // A stalled frame resumes the fling instead of jumping across it.
        let elapsed = now.duration_since(fling.at).as_secs_f32().min(0.05);
        fling.at = now;
        *origin += point(
            px(fling.velocity.0 * elapsed),
            px(fling.velocity.1 * elapsed),
        );
        let decay = (-FLING_FRICTION * elapsed).exp();
        fling.velocity = (fling.velocity.0 * decay, fling.velocity.1 * decay);
        if fling.velocity.0.hypot(fling.velocity.1) < FLING_STOP_SPEED {
            self.fling = None;
        }
        self.fling.is_some()
    }

    pub(super) fn stop_fling(&mut self) {
        self.fling = None;
    }
}

fn distance(a: Point<Pixels>, b: Point<Pixels>) -> f32 {
    let delta = a - b;
    f32::from(delta.x).hypot(f32::from(delta.y))
}

impl CastleApp {
    /// An invisible layer over the graph's viewport that listens for touches.
    pub(super) fn graph_touch_layer(
        &self,
        nodes: Vec<NodeTarget>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let owner = cx.entity().downgrade();
        let nodes = Rc::new(nodes);
        canvas(
            |viewport, window, _| window.insert_hitbox(viewport, HitboxBehavior::Normal),
            move |viewport, hitbox, window, _| {
                let owner = owner.clone();
                let nodes = nodes.clone();
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    // Controls floating over the graph occlude it, so a
                    // touch that starts on one is left for that control.
                    if event.phase == TouchPhase::Started && !hitbox.is_hovered(window) {
                        return;
                    }
                    owner
                        .update(cx, |this, cx| {
                            this.touch_people_graph(event, viewport, &nodes, window, cx)
                        })
                        .ok();
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    fn touch_people_graph(
        &mut self,
        event: &TouchDragEvent,
        viewport: Bounds<Pixels>,
        nodes: &[NodeTarget],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = Instant::now();
        let touch = &mut self.people.touch;
        match event.phase {
            TouchPhase::Started => {
                let start = event.start_position;
                if !viewport.contains(&start) || self.people.editor.is_some() {
                    return;
                }
                let within = start - viewport.origin - self.people.graph_origin;
                if nodes.iter().any(|(center, reach)| {
                    distance(within, *center) <= f32::from(*reach) + NODE_REACH
                }) {
                    return;
                }
                window.prevent_default();
                cx.stop_propagation();
                self.people.drag = None;
                touch.fling = None;
                touch.pan = Some(Pan {
                    start,
                    last: start,
                    at: now,
                    moved: false,
                    velocity: (0., 0.),
                });
                return;
            }
            TouchPhase::Moved => {
                let Some(pan) = &mut touch.pan else {
                    return;
                };
                if !pan.moved && distance(event.position, pan.start) < SLOP {
                    return;
                }
                pan.moved = true;
                let delta = event.position - pan.last;
                let elapsed = now.duration_since(pan.at).as_secs_f32();
                if elapsed > 0. {
                    let sample = (f32::from(delta.x) / elapsed, f32::from(delta.y) / elapsed);
                    pan.velocity = (
                        sample.0 * 0.7 + pan.velocity.0 * 0.3,
                        sample.1 * 0.7 + pan.velocity.1 * 0.3,
                    );
                }
                pan.last = event.position;
                pan.at = now;
                self.people.graph_origin += delta;
                self.people.auto_fit = false;
            }
            TouchPhase::Ended => {
                let Some(pan) = touch.pan.take() else {
                    return;
                };
                if pan.moved {
                    let (x, y) = pan.velocity;
                    if now.duration_since(pan.at) < FLING_RESTED && x.hypot(y) > FLING_MIN_SPEED {
                        touch.fling = Some(Fling {
                            velocity: pan.velocity,
                            at: now,
                        });
                    }
                } else if let Some((at, position)) = touch.last_tap.take()
                    && now.duration_since(at) <= DOUBLE_TAP_INTERVAL
                    && distance(position, event.position) <= DOUBLE_TAP_SLOP
                {
                    self.zoom_people_graph_at(
                        DOUBLE_TAP_ZOOM,
                        event.position - viewport.origin,
                        cx,
                    );
                } else {
                    touch.last_tap = Some((now, event.position));
                    self.people.selected = None;
                }
            }
            TouchPhase::Cancelled => {
                if touch.pan.take().is_none() {
                    return;
                }
            }
        }
        cx.notify();
    }
}

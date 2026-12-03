//! Touch gestures on the relationship graph, for iPhone and iPad.
//!
//! A finger that lands on empty space owns its touch: a tap clears the
//! selection, and a double tap zooms in around the finger. Touches that land
//! on a person fall through to the node, so it can still be tapped or held
//! for its menu. Panning in any direction, with its fling, pinching, and the
//! two-finger tap that zooms out arrive from UIKit through `canvas::magnify`.

use super::*;
use crate::ui::surface_touch::SurfaceTouch;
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

/// A node's center within the graph, and how close a touch must land to it.
pub(super) type NodeTarget = (Point<Pixels>, Pixels);

#[derive(Default)]
pub(super) struct GraphTouch {
    surface: SurfaceTouch,
    tap: Option<Tap>,
    last_tap: Option<(Instant, Point<Pixels>)>,
}

/// A touch on empty space that may still turn out to be a tap.
struct Tap {
    start: Point<Pixels>,
    moved: bool,
}

impl GraphTouch {
    /// Moves `origin` along a fling for the time since the last frame,
    /// returning whether the fling continues.
    pub(super) fn step_fling(&mut self, origin: &mut Point<Pixels>) -> bool {
        let Some(step) = self.surface.step_fling() else {
            return false;
        };
        *origin += step;
        true
    }

    pub(super) fn stop_fling(&mut self) {
        self.surface.stop_fling();
    }
}

fn distance(a: Point<Pixels>, b: Point<Pixels>) -> f32 {
    let delta = a - b;
    f32::from(delta.x).hypot(f32::from(delta.y))
}

#[cfg(all(target_os = "ios", not(test)))]
impl CastleApp {
    /// Whether fingers moving from `position` may pan the graph: the touch
    /// landed on the graph's viewport and was not held for a menu.
    pub(in crate::ui) fn people_graph_may_pan(&self, position: Point<Pixels>) -> bool {
        self.people.editor.is_none()
            && self.people.touch.surface.may_pan()
            && self
                .people_graph_bounds()
                .is_some_and(|bounds| bounds.contains(&position))
    }

    pub(in crate::ui) fn pan_people_graph(&mut self, delta: Point<Pixels>, cx: &mut Context<Self>) {
        self.people.graph_origin += delta;
        self.people.auto_fit = false;
        cx.notify();
    }

    /// Lets the graph coast on after the fingers lift at `velocity`, in
    /// points per second.
    pub(in crate::ui) fn fling_people_graph(
        &mut self,
        velocity: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        self.people.touch.surface.release(velocity);
        cx.notify();
    }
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
                    // Every touch passes here first, even one a control over
                    // the graph claims, so a pan never starts from a control.
                    if phase == DispatchPhase::Capture {
                        if event.phase == TouchPhase::Started {
                            let on_graph = hitbox.should_handle_scroll(window);
                            owner
                                .update(cx, |this, _| {
                                    this.people.touch.surface.touch_started(on_graph);
                                })
                                .ok();
                        }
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
                touch.tap = Some(Tap {
                    start,
                    moved: false,
                });
                return;
            }
            TouchPhase::Moved => {
                if let Some(tap) = &mut touch.tap
                    && distance(event.position, tap.start) >= SLOP
                {
                    tap.moved = true;
                }
                return;
            }
            TouchPhase::Ended => {
                let Some(tap) = touch.tap.take() else {
                    return;
                };
                if tap.moved {
                    return;
                }
                if let Some((at, position)) = touch.last_tap.take()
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
                touch.tap = None;
                return;
            }
        }
        cx.notify();
    }
}

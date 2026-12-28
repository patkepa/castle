//! Touch gestures on the relationship graph, for iPhone and iPad.
//!
//! A finger that lands on empty space owns its touch: a tap clears the
//! selection, and a double tap zooms in around the finger. Nodes handle their
//! own taps and long presses. Node drags, pans, pinches, and two-finger taps
//! arrive from UIKit through `canvas::magnify`.

use super::*;
#[cfg(all(target_os = "ios", not(test)))]
use crate::ui::surface_touch::PanKind;
use crate::ui::surface_touch::SurfaceTouch;
use gpui::{Bounds, DispatchPhase, HitboxBehavior, TouchDragEvent, TouchPhase, canvas};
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

/// Where a node is within the graph.
pub(super) struct NodeTarget {
    #[cfg(all(target_os = "ios", not(test)))]
    pub(super) id: SharedString,
    pub(super) bounds: Bounds<Pixels>,
}

impl NodeTarget {
    fn contains(&self, position: Point<Pixels>) -> bool {
        self.bounds.dilate(px(NODE_REACH)).contains(&position)
    }
}

#[derive(Default)]
pub(super) struct GraphTouch {
    surface: SurfaceTouch,
    tap: Option<Tap>,
    last_tap: Option<(Instant, Point<Pixels>)>,
    #[cfg(all(target_os = "ios", not(test)))]
    node: Option<GraphDrag>,
    #[cfg(all(target_os = "ios", not(test)))]
    extent: (f32, f32),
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
    /// Begins a gesture on the graph or on the node under the original touch.
    pub(in crate::ui) fn begin_people_graph_pan(
        &mut self,
        position: Point<Pixels>,
        multiple_fingers: bool,
    ) -> Option<PanKind> {
        let people = &mut self.people;
        if people.editor.is_some() || !people.graph_visible() {
            return None;
        }
        let start = people.touch.surface.drag_start()?;
        if !people
            .graph_scroll
            .bounds()
            .contains(&if multiple_fingers { position } else { start })
        {
            return None;
        }
        people.touch.tap = None;
        people.touch.last_tap = None;
        people.auto_fit = false;
        people.centering = None;
        let node = people.touch.node.take();
        people.drag = if multiple_fingers { None } else { node };
        Some(if people.drag.is_some() {
            PanKind::Object
        } else {
            PanKind::Surface
        })
    }

    pub(in crate::ui) fn move_people_graph_node(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let (width, height) = self.people.touch.extent;
        self.people.move_graph_drag(position, width, height);
        cx.notify();
    }

    pub(in crate::ui) fn finish_people_graph_node(&mut self, cx: &mut Context<Self>) {
        self.people.drag = None;
        cx.notify();
    }

    pub(in crate::ui) fn pan_people_graph(&mut self, delta: Point<Pixels>, cx: &mut Context<Self>) {
        self.people.graph_origin += delta;
        self.people.centering = None;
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
        _extent: (f32, f32),
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let owner = cx.entity().downgrade();
        #[cfg(all(any(target_os = "macos", target_os = "ios"), not(test)))]
        let pinch_owner = owner.clone();
        let nodes = Rc::new(nodes);
        let room = self.people.graph_scroll.bounds().size;
        canvas(
            move |viewport, window, _cx| {
                #[cfg(all(any(target_os = "macos", target_os = "ios"), not(test)))]
                super::super::canvas::listen_magnify(pinch_owner, window, _cx);
                // Culling uses the last completed layout. Redraw if a resize
                // exposed more of a paused or settled graph.
                if viewport.size.width > room.width || viewport.size.height > room.height {
                    window.request_animation_frame();
                }
                window.insert_hitbox(viewport, HitboxBehavior::Normal)
            },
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
                                    let start = event.start_position;
                                    this.people
                                        .touch
                                        .surface
                                        .touch_started(on_graph.then_some(start));
                                    #[cfg(all(target_os = "ios", not(test)))]
                                    {
                                        let people = &mut this.people;
                                        people.touch.extent = _extent;
                                        let within = start - viewport.origin - people.graph_origin;
                                        people.touch.node = on_graph
                                            .then(|| {
                                                nodes
                                                    .iter()
                                                    .rev()
                                                    .find(|node| node.contains(within))
                                            })
                                            .flatten()
                                            .map(|node| GraphDrag {
                                                start,
                                                target: DragTarget::Node {
                                                    id: node.id.to_string(),
                                                    x: f32::from(node.bounds.center().x)
                                                        / people.zoom,
                                                    y: f32::from(node.bounds.center().y)
                                                        / people.zoom,
                                                },
                                            });
                                    }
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
                if nodes.iter().any(|node| node.contains(within)) {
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

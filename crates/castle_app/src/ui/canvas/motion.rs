//! Short camera moves and reveals for newly created edges.

use super::{CastleApp, OpenCanvas, viewport::CanvasViewport};
use crate::ui::motion::TRAVEL;
use gpui::{Context, Window};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

const REVEAL: Duration = Duration::from_millis(190);

#[derive(Default)]
pub(super) struct CanvasMotion {
    camera: Option<CameraMove>,
    new_edges: HashMap<String, Option<Instant>>,
    now: Option<Instant>,
}

struct CameraMove {
    from: CanvasViewport,
    to: CanvasViewport,
    start: Instant,
}

impl CameraMove {
    /// Blend screen positions. Interpolating world origins separately from
    /// zoom would swing a far-away selection off screen during the move.
    fn at(&self, t: f64) -> CanvasViewport {
        let a = self.from.zoom * (1. - t);
        let b = self.to.zoom * t;
        CanvasViewport {
            x: (self.from.x * a + self.to.x * b) / (a + b),
            y: (self.from.y * a + self.to.y * b) / (a + b),
            zoom: a + b,
        }
    }
}

impl OpenCanvas {
    pub(super) fn new_edge_id(&mut self, prefix: &str) -> String {
        let id = self.unique_id(prefix);
        self.motion.new_edges.insert(id.clone(), None);
        id
    }
}

impl CanvasMotion {
    pub(super) fn stop_camera(&mut self) {
        self.camera = None;
    }

    pub(super) fn reveal(&self, id: &str) -> f32 {
        let Some(Some(start)) = self.new_edges.get(id) else {
            return 1.;
        };
        let t = self
            .now
            .unwrap_or(*start)
            .duration_since(*start)
            .as_secs_f32()
            / REVEAL.as_secs_f32();
        1. - (1. - t).powi(3)
    }
}

impl CastleApp {
    pub(super) fn fit_canvas(&mut self, selection: bool, cx: &mut Context<Self>) {
        self.frame_canvas(selection, false, cx);
    }

    /// Only explicit navigation moves the camera over time. Opening and
    /// restoring a board still establish the viewport before the first draw.
    pub(super) fn focus_canvas(&mut self, selection: bool, cx: &mut Context<Self>) {
        self.frame_canvas(selection, !cx.reduce_motion(), cx);
    }

    fn frame_canvas(&mut self, selection: bool, animate: bool, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if selection && active.selected.is_empty() {
            return;
        }
        let room = active.scroll.bounds().size;
        let nodes = active
            .document
            .data
            .nodes
            .iter()
            .filter(|node| !selection || active.selected.contains(&node.id))
            .map(super::geometry::Rect::from);
        let drawings = if selection {
            None
        } else {
            active.drawing.bounds()
        };
        let target = CanvasViewport::fit_to(
            nodes.chain(drawings),
            f64::from(f32::from(room.width)),
            f64::from(f32::from(room.height)),
        );
        active.touch.stop_fling();
        if animate && !active.initial_fit && active.viewport != target {
            active.motion.camera = Some(CameraMove {
                from: active.viewport,
                to: target,
                start: cx.background_executor().now(),
            });
            active.min_zoom = active.min_zoom.min(target.zoom);
        } else {
            active.motion.stop_camera();
            active.viewport = target;
            active.min_zoom = target.zoom.min(0.25);
        }
        cx.notify();
    }

    pub(in crate::ui) fn animate_canvas(&mut self, window: &Window, cx: &Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let visible = self.route == crate::route::Route::Canvas && !self.library_chooser_visible;
        let snap = !visible || cx.reduce_motion();
        let now = cx.background_executor().now();
        if snap {
            active.motion.new_edges.clear();
        } else if !active.motion.new_edges.is_empty() {
            active.motion.now = Some(now);
            active
                .motion
                .new_edges
                .retain(|_, start| now.duration_since(*start.get_or_insert(now)) < REVEAL);
            if !active.motion.new_edges.is_empty() {
                window.request_animation_frame();
            }
        }
        if let Some(camera) = &active.motion.camera {
            let t = now.duration_since(camera.start).as_secs_f32() / TRAVEL.as_secs_f32();
            if snap || t >= 1. {
                active.viewport = camera.to;
                active.min_zoom = active.viewport.zoom.min(0.25);
                active.motion.stop_camera();
            } else {
                active.viewport = camera.at(gpui::ease_in_out(t) as f64);
                window.request_animation_frame();
            }
        }
        if visible && let Some(step) = active.touch.step_fling() {
            active.pan_canvas(step);
            window.request_animation_frame();
        }
    }
}

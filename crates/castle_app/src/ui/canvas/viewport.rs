use super::{CastleApp, OpenCanvas, geometry::display};
use castle_runtime::CanvasNode;
use gpui::{Context, Pixels, Point, point, px};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CanvasViewport {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) zoom: f64,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(in crate::ui) enum Board {
    Managed(String),
    Local(PathBuf),
}

pub(super) struct SavedView {
    center: (f64, f64),
    zoom: f64,
    min_zoom: f64,
}

impl OpenCanvas {
    pub(super) fn board(&self) -> Board {
        match &self.local_path {
            Some(path) => Board::Local(path.clone()),
            None => Board::Managed(self.document.file.relative_path.clone()),
        }
    }

    pub(super) fn saved_view(&self) -> Option<(Board, SavedView)> {
        let size = self.scroll.bounds().size;
        if self.initial_fit || size.width <= px(0.) || size.height <= px(0.) {
            return None;
        }
        Some((
            self.board(),
            SavedView {
                center: self.canvas_world_point(None),
                zoom: self.viewport.zoom,
                min_zoom: self.min_zoom,
            },
        ))
    }
}

impl CastleApp {
    pub(super) fn restore_canvas_view(&mut self, cx: &mut Context<Self>) {
        let Some(active) = self.canvas.active.as_mut().filter(|a| a.initial_fit) else {
            return;
        };
        active.initial_fit = false;
        if let Some(saved) = self.canvas.views.remove(&active.board()) {
            let size = active.scroll.bounds().size;
            active.viewport = CanvasViewport {
                x: saved.center.0 - f64::from(f32::from(size.width)) / (2. * saved.zoom),
                y: saved.center.1 - f64::from(f32::from(size.height)) / (2. * saved.zoom),
                zoom: saved.zoom,
            };
            active.min_zoom = saved.min_zoom;
            cx.notify();
        } else {
            self.fit_canvas(false, cx);
        }
    }
}

pub(super) fn zoomed_font_size(size: f64, zoom: f64) -> Pixels {
    px((size * zoom) as f32)
}

impl CanvasViewport {
    /// Keep a fitted board fitted. After a manual pan or zoom, keep the same
    /// world point under the center of the canvas as its bounds change.
    pub(super) fn resized(
        self,
        nodes: &[CanvasNode],
        old: gpui::Size<Pixels>,
        new: gpui::Size<Pixels>,
    ) -> Self {
        if old == new
            || old.width <= px(0.)
            || old.height <= px(0.)
            || new.width <= px(0.)
            || new.height <= px(0.)
        {
            return self;
        }
        let fit = |size: gpui::Size<Pixels>| {
            Self::fit_to(
                nodes.iter(),
                f32::from(size.width) as f64,
                f32::from(size.height) as f64,
            )
        };
        if self == fit(old) {
            return fit(new);
        }
        Self {
            x: self.x + f32::from(old.width - new.width) as f64 / (2. * self.zoom),
            y: self.y + f32::from(old.height - new.height) as f64 / (2. * self.zoom),
            zoom: self.zoom,
        }
    }

    pub fn fit(nodes: &[CanvasNode]) -> Self {
        Self::fit_to(nodes.iter(), 740., 510.)
    }

    pub(super) fn fit_to<'a>(
        mut nodes: impl Iterator<Item = &'a CanvasNode>,
        w: f64,
        h: f64,
    ) -> Self {
        let Some(first) = nodes.next() else {
            return Self {
                x: -w / 2.,
                y: -h / 2.,
                zoom: 1.,
            };
        };
        let (mut x, mut y, mut right, mut bottom) = (
            first.x,
            first.y,
            first.x + first.width,
            first.y + first.height,
        );
        for n in nodes {
            x = x.min(n.x);
            y = y.min(n.y);
            right = right.max(n.x + n.width);
            bottom = bottom.max(n.y + n.height);
        }
        let zoom = (((w - 220.).max(40.) / (right - x).max(1) as f64)
            .min((h - 220.).max(40.) / (bottom - y).max(1) as f64))
        .clamp(0.00001, 1.2);
        Self {
            x: (right + x) as f64 / 2. - w / (2. * zoom),
            y: (bottom + y) as f64 / 2. - h / (2. * zoom),
            zoom,
        }
    }
    pub(super) fn world_at(self, location: Point<Pixels>) -> (f64, f64) {
        (
            self.x + f64::from(f32::from(location.x)) / self.zoom,
            self.y + f64::from(f32::from(location.y)) / self.zoom,
        )
    }

    pub(super) fn position(self, x: i64, y: i64) -> Point<Pixels> {
        point(
            px(display((x as f64 - self.x) * self.zoom)),
            px(display((y as f64 - self.y) * self.zoom)),
        )
    }
}

impl OpenCanvas {
    pub(super) fn visible_rect(&self, rect: super::geometry::Rect) -> bool {
        let room = self.scroll.bounds().size;
        if self.initial_fit || room.width <= px(0.) || room.height <= px(0.) {
            return true;
        }
        let origin = self.viewport.position(rect.x, rect.y);
        let end = self
            .viewport
            .position(rect.x + rect.width, rect.y + rect.height);
        end.x >= px(0.) && end.y >= px(0.) && origin.x < room.width && origin.y < room.height
    }

    pub(super) fn canvas_world_point(&self, pointer: Option<Point<Pixels>>) -> (f64, f64) {
        let bounds = self.scroll.bounds();
        let location = pointer.map_or_else(
            || point(bounds.size.width / 2., bounds.size.height / 2.),
            |p| p - bounds.origin,
        ) - self.scroll.offset();
        self.viewport.world_at(location)
    }
}

#[cfg(test)]
mod resize_tests {
    use super::*;
    #[test]
    fn resizing_preserves_a_manual_center_and_updates_a_fitted_board() {
        let old = gpui::size(px(960.), px(760.));
        let new = gpui::size(px(540.), px(480.));
        let view = CanvasViewport {
            x: 125.,
            y: -290.,
            zoom: 0.75,
        };
        let resized = view.resized(&[], old, new);
        let before = view.world_at(point(old.width / 2., old.height / 2.));
        let after = resized.world_at(point(new.width / 2., new.height / 2.));
        assert!((before.0 - after.0).abs() < 1e-9 && (before.1 - after.1).abs() < 1e-9);
        let fit = CanvasViewport::fit_to([].iter(), 960., 760.);
        assert_eq!(
            fit.resized(&[], old, new),
            CanvasViewport::fit_to([].iter(), 540., 480.)
        );
    }
}

use super::{OpenCanvas, geometry::display};
use castle_runtime::CanvasNode;
use gpui::{Pixels, Point, point, px};
#[derive(Clone, Copy, PartialEq)]
pub(super) struct CanvasViewport {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) zoom: f64,
}

// GPUI keys cached glyphs by exact font size. Share glyphs across adjacent
// gesture samples while card bounds, positions and line heights scale continuously.
pub(super) fn zoomed_font_size(size: f64, zoom: f64) -> Pixels {
    let exact = size * zoom;
    px(if exact < 1. {
        exact
    } else {
        (exact * 4.).round() / 4.
    } as f32)
}

impl CanvasViewport {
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

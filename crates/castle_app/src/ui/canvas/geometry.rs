use castle_runtime::CanvasNode;
pub(super) fn display(value: f64) -> f32 {
    value.clamp(-2_000_000., 2_000_000.) as f32
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Rect {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

impl From<&CanvasNode> for Rect {
    fn from(node: &CanvasNode) -> Self {
        Self {
            x: node.x,
            y: node.y,
            width: node.width,
            height: node.height,
        }
    }
}

const SAFE_INTEGER: i64 = 9_007_199_254_740_991;

pub(super) fn canvas_coordinate(value: f64) -> i64 {
    (value.round() as i64).clamp(-SAFE_INTEGER, SAFE_INTEGER)
}

pub(super) fn snap(value: f64) -> i64 {
    canvas_coordinate((value / 10. + 0.5).floor() * 10.)
}

fn snap_toward(origin: i64, delta: i64) -> i64 {
    let target = snap((origin + delta) as f64);
    if (target - origin).signum() == delta.signum() {
        target
    } else {
        origin
    }
}

#[derive(Clone, Copy)]
pub(super) struct Handle {
    pub name: &'static str,
    pub x: i64,
    pub y: i64,
}

impl Handle {
    const fn new(name: &'static str, x: i64, y: i64) -> Self {
        Self { name, x, y }
    }
    pub const ALL: [Self; 8] = [
        Self::new("top-left", -1, -1),
        Self::new("top", 0, -1),
        Self::new("top-right", 1, -1),
        Self::new("right", 1, 0),
        Self::new("bottom-right", 1, 1),
        Self::new("bottom", 0, 1),
        Self::new("bottom-left", -1, 1),
        Self::new("left", -1, 0),
    ];
}

impl Rect {
    pub fn contains(self, other: Self) -> bool {
        other.x >= self.x
            && other.y >= self.y
            && other.x + other.width <= self.x + self.width
            && other.y + other.height <= self.y + self.height
    }

    pub fn union(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self {
            x,
            y,
            width: (self.x + self.width).max(other.x + other.width) - x,
            height: (self.y + self.height).max(other.y + other.height) - y,
        }
    }

    pub fn translated(self, dx: i64, dy: i64) -> Self {
        Self {
            x: canvas_coordinate((self.x + dx) as f64),
            y: canvas_coordinate((self.y + dy) as f64),
            ..self
        }
    }

    pub fn moved(self, dx: i64, dy: i64) -> Self {
        Self {
            x: snap_toward(self.x, dx),
            y: snap_toward(self.y, dy),
            ..self
        }
    }

    pub fn resized(self, handle: Handle, dx: i64, dy: i64, preserve_ratio: bool) -> Self {
        fn size(origin: i64, length: i64, delta: i64, direction: i64, min: i64) -> i64 {
            match direction {
                -1 => (origin + length - snap_toward(origin, delta)).max(min),
                1 => (snap_toward(origin + length, delta) - origin).max(min),
                _ => length,
            }
        }
        let mut width = size(self.x, self.width, dx, handle.x, 140);
        let mut height = size(self.y, self.height, dy, handle.y, 80);
        if preserve_ratio && handle.x != 0 && handle.y != 0 {
            let ratio = self.width as f64 / self.height as f64;
            if width as f64 / height as f64 > ratio {
                height = canvas_coordinate(width as f64 / ratio).max(80);
            } else {
                width = canvas_coordinate(height as f64 * ratio).max(140);
            }
        }
        width = canvas_coordinate(width as f64);
        height = canvas_coordinate(height as f64);
        Self {
            x: if handle.x < 0 {
                canvas_coordinate((self.x + self.width - width) as f64)
            } else {
                self.x
            },
            y: if handle.y < 0 {
                canvas_coordinate((self.y + self.height - height) as f64)
            } else {
                self.y
            },
            width,
            height,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_preserves_off_grid_origin_until_moving_toward_a_grid_line() {
        let rect = Rect {
            x: 12,
            y: -12,
            width: 200,
            height: 100,
        };
        assert_eq!(rect.moved(1, -1).x, 12);
        assert_eq!(rect.moved(7, -7).y, -20);
    }
    #[test]
    fn corner_resize_keeps_opposite_corner_and_aspect_ratio() {
        let rect = Rect {
            x: 10,
            y: 20,
            width: 200,
            height: 100,
        };
        let next = rect.resized(Handle::ALL[0], -40, -5, true);
        assert_eq!((next.x + next.width, next.y + next.height), (210, 120));
        assert_eq!(next.width, next.height * 2);
    }
}

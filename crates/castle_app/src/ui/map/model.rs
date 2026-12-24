use super::Marker;
pub(super) const TILE_SIZE: f64 = 256.;
const MERCATOR_LIMIT: f64 = 85.05112878;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Precision {
    Address,
    City,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Coordinate {
    pub lat: f64,
    pub lon: f64,
    projected: Point,
}

impl Coordinate {
    pub(crate) fn new(lat: Option<f64>, lon: Option<f64>) -> Option<Self> {
        let (lat, lon) = (lat?, lon?);
        if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
            return None;
        }
        let radians = lat.clamp(-MERCATOR_LIMIT, MERCATOR_LIMIT).to_radians();
        let projected = Point {
            x: (lon + 180.) / 360.,
            y: (1. - radians.tan().asinh() / std::f64::consts::PI) / 2.,
        };
        Some(Self {
            lat,
            lon,
            projected,
        })
    }
    pub(super) fn project(self) -> Point {
        self.projected
    }

    fn from_projected(projected: Point) -> Self {
        let lat = (std::f64::consts::PI * (1. - 2. * projected.y))
            .sinh()
            .atan()
            .to_degrees();
        Self {
            lat,
            lon: projected.x * 360. - 180.,
            projected,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy)]
pub(super) struct MapViewport {
    pub width: f64,
    pub height: f64,
}

/// Canvas maps keep the same geographic extent as the card is scaled.
#[derive(Clone, Copy)]
pub(crate) struct PinnedMap {
    pub(super) camera: Camera,
    pub(super) viewport: MapViewport,
}

impl PinnedMap {
    pub(crate) fn new(location: Coordinate, zoom: f64, (width, height): (f64, f64)) -> Self {
        // Bound tile enumeration even for oversized imported cards.
        let reduction = (2048. / width.max(height)).min(1.);
        Self {
            camera: Camera {
                center: location.project(),
                zoom: (zoom + reduction.log2()).clamp(2., 19.),
            },
            viewport: MapViewport {
                width: width * reduction,
                height: height * reduction,
            },
        }
    }

    /// Normalized Mercator center and world width in card units. Ink and
    /// tiles must share the reduction applied to oversized imported cards.
    pub(crate) fn drawing_projection(self, width: f64) -> ((f64, f64), f64) {
        let center = self.camera.center;
        (
            (center.x, center.y),
            self.camera.world() * width / self.viewport.width,
        )
    }

    /// Invert the projection used by pinned_tile_bounds. The pointer travels
    /// a fraction of the displayed map, which can be a scaled-down preview.
    pub(crate) fn pan(self, fraction_x: f64, fraction_y: f64) -> Coordinate {
        let camera = self.camera.pan(
            fraction_x * self.viewport.width,
            fraction_y * self.viewport.height,
        );
        Coordinate::from_projected(camera.center)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Camera {
    pub center: Point,
    pub zoom: f64,
}

impl Camera {
    pub fn fit(locations: &[Marker], viewport: MapViewport) -> Self {
        if locations.is_empty() {
            return Self {
                center: Coordinate::new(Some(52.2297), Some(21.0122))
                    .unwrap()
                    .project(),
                zoom: 5.,
            };
        }
        let max_zoom = if locations
            .iter()
            .any(|location| location.precision == Precision::City)
        {
            10
        } else {
            13
        };
        let mut xs = Vec::new();
        let mut min_y: f64 = 1.;
        let mut max_y: f64 = 0.;
        for location in locations {
            let point = location.coordinate.project();
            xs.push(point.x);
            min_y = min_y.min(point.y);
            max_y = max_y.max(point.y);
        }
        xs.sort_by(f64::total_cmp);
        let gap_end = (0..xs.len())
            .max_by(|a, b| {
                let gap = |end: usize| {
                    let previous = if end == 0 {
                        xs[xs.len() - 1] - 1.
                    } else {
                        xs[end - 1]
                    };
                    xs[end] - previous
                };
                gap(*a).total_cmp(&gap(*b))
            })
            .unwrap_or(0);
        let left = xs[gap_end];
        let right = if gap_end == 0 {
            xs[xs.len() - 1]
        } else {
            xs[gap_end - 1] + 1.
        };
        let zoom = (2..=max_zoom)
            .rev()
            .find(|&zoom| {
                let world = TILE_SIZE * f64::from(1u32 << zoom);
                (right - left) * world <= (viewport.width - 112.).max(40.)
                    && (max_y - min_y) * world <= (viewport.height - 112.).max(40.)
            })
            .unwrap_or(2);
        Self {
            center: Point {
                x: ((left + right) / 2.).rem_euclid(1.),
                y: (min_y + max_y) / 2.,
            },
            zoom: f64::from(zoom),
        }
    }

    pub fn world(self) -> f64 {
        TILE_SIZE * self.zoom.exp2()
    }

    pub fn origin(self, viewport: MapViewport) -> Point {
        Point {
            x: self.center.x * self.world() - viewport.width / 2.,
            y: self.center.y * self.world() - viewport.height / 2.,
        }
    }

    pub fn marker(self, coordinate: Coordinate, viewport: MapViewport) -> Point {
        let p = coordinate.project();
        let dx = (p.x - self.center.x + 0.5).rem_euclid(1.) - 0.5;
        Point {
            x: viewport.width / 2. + dx * self.world(),
            y: viewport.height / 2. + (p.y - self.center.y) * self.world(),
        }
    }

    pub fn coordinate_at(self, point: Point, viewport: MapViewport) -> Option<Coordinate> {
        let origin = self.origin(viewport);
        let x = (origin.x + point.x) / self.world();
        let y = (origin.y + point.y) / self.world();
        if !(0.0..=1.0).contains(&y) {
            return None;
        }
        let latitude = (std::f64::consts::PI * (1. - 2. * y))
            .sinh()
            .atan()
            .to_degrees();
        Coordinate::new(Some(latitude), Some(x.rem_euclid(1.) * 360. - 180.))
    }

    pub fn pan(self, dx: f64, dy: f64) -> Self {
        Self {
            center: Point {
                x: (self.center.x - dx / self.world()).rem_euclid(1.),
                y: (self.center.y - dy / self.world()).clamp(0., 1.),
            },
            ..self
        }
    }

    pub fn zoom_at(self, step: f64, offset: Point) -> Self {
        let zoom = (self.zoom + step).clamp(2., 19.);
        let next = Self { zoom, ..self };
        let scale = self.world().recip() - next.world().recip();
        Self {
            center: Point {
                x: (self.center.x + offset.x * scale).rem_euclid(1.),
                y: (self.center.y + offset.y * scale).clamp(0., 1.),
            },
            ..next
        }
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) struct Tile {
    pub z: u8,
    pub x: i32,
    pub y: i32,
}

impl Camera {
    pub fn level(self) -> u8 {
        self.zoom.round() as u8
    }
    pub fn tile_size(self, level: u8) -> f64 {
        self.world() / (1u32 << level) as f64
    }
}

pub(super) fn visible_tiles(
    camera: Camera,
    viewport: MapViewport,
    level: u8,
) -> Vec<(Tile, Point)> {
    let count = 1i32 << level;
    let size = camera.tile_size(level);
    let origin = camera.origin(viewport);
    let bounds = |offset: f64, length: f64| {
        (offset / size).floor() as i32..((offset + length) / size).ceil() as i32
    };
    let xs = bounds(origin.x, viewport.width);
    let mut tiles = Vec::new();
    for y in bounds(origin.y, viewport.height).filter(|&y| (0..count).contains(&y)) {
        for x in xs.clone() {
            tiles.push((
                Tile {
                    z: level,
                    x: x.rem_euclid(count),
                    y,
                },
                Point {
                    x: f64::from(x) * size - origin.x,
                    y: f64::from(y) * size - origin.y,
                },
            ));
        }
    }
    tiles
}

#[cfg(test)]
mod tests {
    use super::super::Marker;
    use super::*;

    fn location(lat: f64, lon: f64) -> Marker {
        Marker {
            id: String::new(),
            precision: Precision::City,
            coordinate: Coordinate::new(Some(lat), Some(lon)).unwrap(),
            color: 0,
            count: 1,
        }
    }

    #[test]
    fn marker_position_round_trips_across_the_date_line() {
        let sites = [location(12.5, 179.91), location(12.55, -179.92)];
        let view = MapViewport {
            width: 512.,
            height: 240.,
        };
        let camera = Camera::fit(&sites, view);
        for site in sites {
            let p = camera.marker(site.coordinate, view);
            let restored = camera.coordinate_at(p, view).unwrap();
            assert!((site.coordinate.lat - restored.lat).abs() < 1e-8);
            assert!((site.coordinate.lon - restored.lon).abs() < 1e-8);
        }
    }

    #[test]
    fn fit_takes_the_short_arc_across_the_antimeridian() {
        let viewport = MapViewport {
            width: 800.,
            height: 600.,
        };
        let locations = [location(0., 179.5), location(0., -179.5)];
        let camera = Camera::fit(&locations, viewport);
        assert!(camera.zoom >= 8.);
        for location in locations {
            let marker = camera.marker(location.coordinate, viewport);
            assert!((56. ..744.).contains(&marker.x));
            assert_eq!(marker.y, 300.);
        }
        let count = 1 << camera.level();
        let tiles = visible_tiles(camera, viewport, camera.level());
        assert!(tiles.iter().any(|(tile, _)| tile.x == 0));
        assert!(tiles.iter().any(|(tile, _)| tile.x == count - 1));
        assert!(tiles.iter().all(|(tile, _)| (0..count).contains(&tile.y)));
    }

    #[test]
    fn zoom_preserves_the_coordinate_under_the_pointer() {
        let viewport = MapViewport {
            width: 800.,
            height: 600.,
        };
        let locations = [location(52.23, 21.01)];
        let camera = Camera::fit(&locations, viewport);
        let shifted = camera.pan(40., -20.);
        let location = locations[0].coordinate;
        let before = shifted.marker(location, viewport);
        let after = shifted
            .zoom_at(
                2.25,
                Point {
                    x: before.x - 400.,
                    y: before.y - 300.,
                },
            )
            .marker(location, viewport);
        assert!((after.x - before.x).abs() < 1e-6);
        assert!((after.y - before.y).abs() < 1e-6);
    }
}

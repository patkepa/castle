use std::collections::{BTreeMap, HashSet};

use castle_runtime::{RelationshipNode, RelationshipNodeKind, RelationshipView, locale_compare};

pub(super) const TILE_SIZE: f64 = 256.;
const MERCATOR_LIMIT: f64 = 85.05112878;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Precision {
    Address,
    City,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Coordinate {
    pub lat: f64,
    pub lon: f64,
}

impl Coordinate {
    fn new(lat: Option<f64>, lon: Option<f64>) -> Option<Self> {
        let (lat, lon) = (lat?, lon?);
        ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon))
            .then_some(Self { lat, lon })
    }

    pub fn project(self) -> Point {
        let radians = self.lat.clamp(-MERCATOR_LIMIT, MERCATOR_LIMIT).to_radians();
        Point {
            x: (self.lon + 180.) / 360.,
            y: (1. - radians.tan().asinh() / std::f64::consts::PI) / 2.,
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

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Camera {
    pub center: Point,
    pub zoom: u8,
}

impl Camera {
    pub fn fit(locations: &[Location], viewport: MapViewport) -> Self {
        if locations.is_empty() {
            return Self {
                center: Coordinate {
                    lat: 52.2297,
                    lon: 21.0122,
                }
                .project(),
                zoom: 5,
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
            zoom,
        }
    }

    pub fn world(self) -> f64 {
        TILE_SIZE * f64::from(1u32 << self.zoom)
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

    pub fn pan(self, dx: f64, dy: f64) -> Self {
        Self {
            center: Point {
                x: (self.center.x - dx / self.world()).rem_euclid(1.),
                y: (self.center.y - dy / self.world()).clamp(0., 1.),
            },
            ..self
        }
    }

    pub fn zoom_at(self, step: i8, offset: Point) -> Self {
        let zoom = self.zoom.saturating_add_signed(step).clamp(2, 19);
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

pub(super) fn visible_tiles(camera: Camera, viewport: MapViewport) -> Vec<(Tile, Point)> {
    let count = 1i32 << camera.zoom;
    let origin = camera.origin(viewport);
    let bounds = |offset: f64, length: f64| {
        (offset / TILE_SIZE).floor() as i32..((offset + length) / TILE_SIZE).ceil() as i32
    };
    let xs = bounds(origin.x, viewport.width);
    let mut tiles = Vec::new();
    for y in bounds(origin.y, viewport.height).filter(|&y| (0..count).contains(&y)) {
        for x in xs.clone() {
            tiles.push((
                Tile {
                    z: camera.zoom,
                    x: x.rem_euclid(count),
                    y,
                },
                Point {
                    x: f64::from(x) * TILE_SIZE - origin.x,
                    y: f64::from(y) * TILE_SIZE - origin.y,
                },
            ));
        }
    }
    tiles
}

pub(super) struct Location {
    pub id: String,
    pub address: String,
    pub maps_url: String,
    pub precision: Precision,
    pub coordinate: Coordinate,
    pub color: String,
    pub placements: Vec<Placement>,
}

impl Location {
    pub fn people_count(&self) -> usize {
        self.placements
            .iter()
            .map(|p| &p.person_id)
            .collect::<HashSet<_>>()
            .len()
    }
}

pub(super) struct Placement {
    pub id: String,
    pub person_id: String,
    pub note_id: String,
    pub name: String,
    pub label: String,
}

struct Source {
    address: String,
    url: String,
    color: String,
    coordinate: Option<Coordinate>,
    placements: Vec<Placement>,
}

pub(super) fn map_locations(view: &RelationshipView) -> Vec<Location> {
    let mut by_address = BTreeMap::<String, Source>::new();
    let mut add = |node: &RelationshipNode,
                   id: String,
                   label: &str,
                   address: &str,
                   url: &str,
                   coordinate: Option<Coordinate>| {
        let address = address.trim();
        if address.is_empty() || url.is_empty() {
            return;
        }
        let source = by_address
            .entry(address.to_lowercase())
            .or_insert_with(|| Source {
                address: address.to_owned(),
                url: url.to_owned(),
                color: if node.relation_color.is_empty() {
                    node.color.clone()
                } else {
                    node.relation_color.clone()
                },
                coordinate: None,
                placements: Vec::new(),
            });
        source.coordinate = source.coordinate.or(coordinate);
        source.placements.push(Placement {
            id,
            person_id: node.id.clone(),
            note_id: node.note_id.clone(),
            name: node.label.clone(),
            label: label.to_owned(),
        });
    };
    for person in view
        .nodes
        .iter()
        .filter(|node| node.kind == RelationshipNodeKind::Person)
    {
        if person.locations.is_empty() {
            add(
                person,
                format!("{}:location:0", person.note_id),
                "Location",
                &person.location,
                &person.maps_url,
                Coordinate::new(person.latitude, person.longitude),
            );
        } else {
            for location in &person.locations {
                add(
                    person,
                    location.id.clone(),
                    &location.label,
                    &location.address,
                    &location.maps_url,
                    Coordinate::new(location.latitude, location.longitude),
                );
            }
        }
    }

    let mut locations = BTreeMap::<String, Location>::new();
    for (_, source) in by_address {
        let Some(coordinate) = source.coordinate else {
            continue;
        };
        let first = source.address.split(',').next().unwrap_or_default();
        let precision = if first.chars().any(|ch| ch.is_ascii_digit()) {
            Precision::Address
        } else {
            Precision::City
        };
        let tag = if precision == Precision::Address {
            "address"
        } else {
            "city"
        };
        let id = format!("{tag}:{:.6}:{:.6}", coordinate.lat, coordinate.lon);
        locations
            .entry(id.clone())
            .and_modify(|location| {
                location.address.push_str("; ");
                location.address.push_str(&source.address);
            })
            .or_insert_with(|| Location {
                id,
                address: source.address,
                maps_url: source.url,
                precision,
                coordinate,
                color: source.color,
                placements: Vec::new(),
            })
            .placements
            .extend(source.placements);
    }

    let mut locations = locations.into_values().collect::<Vec<_>>();
    for location in &mut locations {
        location
            .placements
            .sort_by(|left, right| locale_compare(&left.name, &right.name));
    }
    locations.sort_by(|left, right| locale_compare(&left.address, &right.address));
    locations
}

#[cfg(test)]
mod tests {
    use super::*;

    fn location(lat: f64, lon: f64) -> Location {
        Location {
            id: String::new(),
            address: String::new(),
            maps_url: String::new(),
            precision: Precision::City,
            coordinate: Coordinate { lat, lon },
            color: String::new(),
            placements: Vec::new(),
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
        assert!(camera.zoom >= 8);
        for location in locations {
            let marker = camera.marker(location.coordinate, viewport);
            assert!((56. ..744.).contains(&marker.x));
            assert_eq!(marker.y, 300.);
        }
        let count = 1 << camera.zoom;
        let tiles = visible_tiles(camera, viewport);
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
                2,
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

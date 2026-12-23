//! Geographic map surface. Hosts supply stable marker IDs and subscribe to
//! MarkerSelected for user selection. Camera and tile updates stay local.
mod model;
mod tiles;

use crate::theme::*;
use gpui::{
    AnyElement, Bounds, Context, EventEmitter, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels,
    Point as UiPoint, RenderImage, ScrollEvent, SharedString, Window, canvas, div, point,
    prelude::*, px, rgb, rgba, size,
};
use gpui_kit::component::button::{Button, ButtonVariants};
use model::{Camera, MapViewport, Point, Tile, visible_tiles};
pub(super) use model::{Coordinate, Precision};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) struct Marker {
    pub id: String,
    pub coordinate: Coordinate,
    pub precision: Precision,
    pub color: u32,
    pub count: usize,
}

pub(super) struct MarkerSelected;
impl EventEmitter<MarkerSelected> for MapView {}

const MAX_REQUESTS: usize = 4;
const MAP_BACKGROUND: u32 = 0x18272c;
const EARTH_CIRCUMFERENCE_M: f64 = 40_075_016.69;

#[derive(Default)]
pub(super) struct MapView {
    root: PathBuf,
    pinned_viewport: Option<MapViewport>,
    pin_scale: f32,
    cached_only: bool,
    markers: Vec<Marker>,
    fitted: Option<Camera>,
    viewport: Option<Bounds<Pixels>>,
    camera: Option<Camera>,
    selected: Option<String>,
    tiles: HashMap<Tile, TileStatus>,
    pending: usize,
    recent: HashMap<Tile, u64>,
    frame: u64,
    drag: Option<(UiPoint<Pixels>, Camera)>,
}

enum TileStatus {
    Loading,
    Ready(Arc<RenderImage>),
    Failed,
}

impl MapView {
    pub fn new(cache_root: &Path, cx: &mut Context<Self>) -> Self {
        cx.on_release(|map, cx| {
            for (_, status) in map.tiles.drain() {
                if let TileStatus::Ready(image) = status {
                    cx.drop_image(image, None);
                }
            }
        })
        .detach();
        Self {
            root: cache_root.join("map-tiles/openstreetmap"),
            ..Self::default()
        }
    }

    /// Canvas owns pointer gestures. Only a selected card may download tiles.
    pub fn pin(
        &mut self,
        location: Coordinate,
        level: u8,
        (width, height): (f64, f64),
        scale: f64,
        cached_only: bool,
    ) {
        // Compute coverage in canvas units. Board zoom only changes the final paint bounds.
        // Bound tile enumeration even for oversized imported cards.
        let reduction = (2048. / width.max(height)).min(1.);
        self.pinned_viewport = Some(MapViewport {
            width: width * reduction,
            height: height * reduction,
        });
        self.pin_scale = scale.min(1.) as f32;
        if self.cached_only && !cached_only {
            self.tiles
                .retain(|_, status| !matches!(status, TileStatus::Failed));
        }
        self.cached_only = cached_only;
        self.camera = Some(Camera {
            center: location.project(),
            zoom: (f64::from(level) + reduction.log2()).max(2.),
        });
    }

    pub fn set_markers(&mut self, markers: Vec<Marker>, cx: &mut Context<Self>) {
        if !markers
            .iter()
            .any(|m| Some(&m.id) == self.selected.as_ref())
        {
            self.selected = None;
        }
        self.markers = markers;
        self.fitted = None;
        cx.notify();
    }

    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn select(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.selected = id;
        cx.notify();
    }

    pub fn focus_marker(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(marker) = self.markers.iter().find(|m| m.id == id) {
            self.camera = Some(Camera {
                center: marker.coordinate.project(),
                zoom: if marker.precision == Precision::City {
                    10.
                } else {
                    13.
                },
            });
            self.select(Some(id.to_owned()), cx);
        }
    }

    pub fn end_drag(&mut self) {
        self.drag = None;
    }
}

impl Render for MapView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pinned = self.pinned_viewport.is_some();
        let viewport = self
            .pinned_viewport
            .or_else(|| self.viewport.map(viewport_for))
            .unwrap_or(MapViewport {
                width: 800.,
                height: 550.,
            });
        let camera = self.camera.unwrap_or_else(|| {
            *self
                .fitted
                .get_or_insert_with(|| Camera::fit(&self.markers, viewport))
        });

        let tile_positions = visible_tiles(camera, viewport, camera.level());
        let images = self.images(&tile_positions, camera, viewport);
        let locations = &self.markers;
        let state = &*self;
        let unavailable = tile_positions
            .iter()
            .any(|(tile, _)| matches!(state.tiles.get(tile), Some(TileStatus::Failed)));
        let any_ready = !images.is_empty();
        let needs_layout = state.viewport;
        let candidates = self.candidates(&tile_positions, camera, viewport);
        // Read the GPUI viewport during prepaint. Defer updates until after paint
        // so resize and pan changes never request tiles for an assumed size.
        let weak = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, _, cx| {
                if (!pinned && needs_layout != Some(bounds)) || !candidates.is_empty() {
                    cx.defer(move |cx| {
                        let _ = weak.update(cx, |this, cx| {
                            if !pinned && this.viewport != Some(bounds) {
                                this.viewport = Some(bounds);
                                this.fitted = None;
                                cx.notify();
                            } else {
                                this.load_map_tiles(candidates, cx);
                            }
                        });
                    });
                }
            },
            move |bounds, (), window, _| {
                for (origin, side, image) in images {
                    let tile = if pinned {
                        pinned_tile_bounds(bounds, viewport, origin, side)
                    } else {
                        let top_left =
                            bounds.origin + point(px(origin.x as f32), px(origin.y as f32));
                        let side = px(side as f32);
                        Bounds::new(top_left, size(side, side))
                    };
                    let _ = window.paint_image(
                        bounds.intersect(&tile),
                        tile,
                        Default::default(),
                        image,
                        0,
                        false,
                    );
                }
            },
        )
        .absolute()
        .top_0()
        .bottom_0()
        .left_0()
        .right_0();

        let surface = div()
            .size_full()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(rgb(MAP_BACKGROUND))
            .overflow_hidden()
            .child(measure);
        if pinned {
            let radius = (8. * self.pin_scale).max(1.);
            return surface
                .child(
                    div()
                        .absolute()
                        .left(gpui::relative(0.5))
                        .top(gpui::relative(0.5))
                        .ml(px(-radius))
                        .mt(px(-radius))
                        .size(px(radius * 2.))
                        .rounded_full()
                        .border(px(radius / 4.))
                        .border_color(rgb(0xffffff))
                        .bg(rgb(0xd73743)),
                )
                .when(unavailable && !any_ready, |map| {
                    map.child(
                        div()
                            .absolute()
                            .top_1()
                            .left_1()
                            .bg(rgb(NAV))
                            .px_1()
                            .text_xs()
                            .child(if self.cached_only {
                                "Select to load map"
                            } else {
                                "Basemap unavailable"
                            }),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .right_0()
                        .px(px(4. * self.pin_scale))
                        .bg(rgb(NAV))
                        .text_size(px(11. * self.pin_scale))
                        .line_height(px(15. * self.pin_scale))
                        .text_color(rgb(TEXT_SECONDARY))
                        .id("pinned-map-attribution")
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(|_, _, cx| {
                            cx.stop_propagation();
                            cx.open_url("https://www.openstreetmap.org/copyright");
                        })
                        .child("© OpenStreetMap contributors"),
                )
                .into_any_element();
        }
        surface
            .id("map-surface")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, _| {
                    this.drag = Some((event.position, camera));
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    if this.drag.take().is_some() {
                        cx.notify();
                    }
                    return;
                }
                if let Some((origin, start)) = this.drag {
                    let delta = event.position - origin;
                    if f64::from(f32::from(delta.x)).hypot(f64::from(f32::from(delta.y))) > 3.
                        || this.camera.is_some()
                    {
                        this.camera = Some(
                            start.pan(f64::from(f32::from(delta.x)), f64::from(f32::from(delta.y))),
                        );
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                let state = this;
                let delta = f32::from(event.delta.pixel_delta(px(24.)).y);

                if delta == 0. || state.drag.is_some() {
                    return;
                }
                cx.stop_propagation();
                let offset = state.viewport.map_or(Point::default(), |bounds| {
                    let position = event.position - bounds.origin;
                    Point {
                        x: f64::from(f32::from(position.x)) - viewport.width / 2.,
                        y: f64::from(f32::from(position.y)) - viewport.height / 2.,
                    }
                });
                state.camera = Some(
                    state
                        .camera
                        .unwrap_or(camera)
                        .zoom_at((f64::from(delta) / 120.).clamp(-1., 1.), offset),
                );
                cx.notify();
            }))
            .children(
                locations
                    .iter()
                    .filter(|location| location.precision == Precision::City)
                    .chain(
                        locations
                            .iter()
                            .filter(|location| location.precision == Precision::Address),
                    )
                    .filter_map(|location| {
                        let marker = camera.marker(location.coordinate, viewport);
                        if marker.x < -30.
                            || marker.x > viewport.width + 30.
                            || marker.y < -30.
                            || marker.y > viewport.height + 30.
                        {
                            return None;
                        }
                        Some(self.render_map_marker(location, marker, camera, cx))
                    }),
            )
            .child(self.render_map_controls(camera, cx))
            .when(unavailable, |map| {
                map.child(
                    div()
                        .absolute()
                        .top_3()
                        .left(px(116.))
                        .px_3()
                        .py_2()
                        .rounded_sm()
                        .bg(rgb(NAV))
                        .child(div().text_sm().text_color(rgb(MUTED)).child(if any_ready {
                            "Some map tiles are unavailable"
                        } else {
                            "Basemap unavailable"
                        }))
                        .child(
                            Button::new("map-retry")
                                .label("Retry")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tiles
                                        .retain(|_, status| !matches!(status, TileStatus::Failed));
                                    cx.notify();
                                })),
                        ),
                )
            })
            .child(
                div().absolute().right_0().bottom_0().bg(rgb(NAV)).child(
                    Button::new("osm-attribution")
                        .ghost()
                        .label("© OpenStreetMap contributors")
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.open_url("https://www.openstreetmap.org/copyright")
                        })),
                ),
            )
            .into_any_element()
    }
}

impl MapView {
    fn render_map_controls(&self, camera: Camera, cx: &mut Context<Self>) -> AnyElement {
        div()
            .absolute()
            .left_3()
            .top_3()
            .p_1()
            .rounded_sm()
            .bg(rgb(NAV))
            .flex()
            .flex_col()
            .gap_1()
            .children(
                [
                    ("Zoom in", "zoom-in", 1.),
                    ("Zoom out", "zoom-out", -1.),
                    ("Fit locations", "zoom-to-fit", 0.),
                ]
                .map(|(label, icon, step)| {
                    Button::new(label)
                        .ghost()
                        .size(px(34.))
                        .accessibility_label(label)
                        .tooltip(label)
                        .child(super::icons::icon(icon, 16, TEXT_SECONDARY))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.camera = (step != 0.).then(|| {
                                this.camera
                                    .unwrap_or(camera)
                                    .zoom_at(step, Point::default())
                            });
                            cx.notify();
                        }))
                }),
            )
            .into_any_element()
    }

    fn render_map_marker(
        &self,
        location: &Marker,
        marker: Point,
        camera: Camera,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = location.count;
        let selected = self.selected.as_ref() == Some(&location.id);
        let city = location.precision == Precision::City;
        let color = if count > 1 { 0xa78bfa } else { location.color };
        let radius = if city {
            (7500. * camera.world()
                / (EARTH_CIRCUMFERENCE_M * location.coordinate.lat.to_radians().cos().max(0.08)))
            .max(18.)
        } else {
            12.
        };
        let id = location.id.clone();
        let badge = if city || count > 1 {
            count.to_string()
        } else {
            "•".to_owned()
        };
        div()
            .absolute()
            .left(px(marker.x as f32))
            .top(px(marker.y as f32))
            .when(city, |mark| {
                mark.child(
                    div()
                        .absolute()
                        .left(px(-radius as f32))
                        .top(px(-radius as f32))
                        .size(px((radius * 2.) as f32))
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(color))
                        .bg(rgba((color << 8) | 0x26)),
                )
            })
            .child(
                div()
                    .id(SharedString::from(format!("map-marker-{id}")))
                    .tab_index(0)
                    .cursor_pointer()
                    .flex()
                    .text_sm()
                    .bg(rgb(if selected { ACTIVE } else { PANEL }))
                    .text_color(rgb(TEXT_SECONDARY))
                    .hover(|item| item.bg(rgb(HOVER)))
                    .focus(|item| item.bg(rgb(HOVER)))
                    .child(badge)
                    .absolute()
                    .left(px(-12.))
                    .top(px(-12.))
                    .size(px(24.))
                    .p_0()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_2()
                    .border_color(rgb(if selected { TEXT } else { color }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select(Some(id.clone()), cx);
                        cx.emit(MarkerSelected);
                    })),
            )
            .into_any_element()
    }

    fn candidates(
        &self,
        positions: &[(Tile, Point)],
        camera: Camera,
        viewport: MapViewport,
    ) -> Vec<Tile> {
        if self.pending >= MAX_REQUESTS {
            return Vec::new();
        }
        let half = camera.tile_size(camera.level()) / 2.;
        let mut missing: Vec<_> = positions
            .iter()
            .filter(|(tile, _)| !self.tiles.contains_key(tile))
            .map(|(tile, p)| {
                let dx = p.x + half - viewport.width / 2.;
                let dy = p.y + half - viewport.height / 2.;
                (*tile, dx * dx + dy * dy)
            })
            .collect();
        missing.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));
        missing
            .into_iter()
            .map(|(tile, _)| tile)
            .take(MAX_REQUESTS - self.pending)
            .collect()
    }

    fn images(
        &mut self,
        positions: &[(Tile, Point)],
        camera: Camera,
        viewport: MapViewport,
    ) -> Vec<(Point, f64, Arc<RenderImage>)> {
        self.frame += 1;
        let mut images = Vec::with_capacity(positions.len());
        let level = camera.level();
        // Reproject only resident tiles behind gaps. Never request speculative levels.
        let incomplete = positions
            .iter()
            .any(|(tile, _)| !matches!(self.tiles.get(tile), Some(TileStatus::Ready(_))));
        let mut paint = |tiles: &[(Tile, Point)], z| {
            let side = camera.tile_size(z);
            for &(tile, origin) in tiles {
                if let Some(TileStatus::Ready(image)) = self.tiles.get(&tile) {
                    images.push((origin, side, image.clone()));
                }
            }
        };
        if incomplete {
            for z in [level - 2, level - 1, level + 1] {
                if (2..=19).contains(&z) {
                    paint(&visible_tiles(camera, viewport, z), z);
                }
            }
        }
        paint(positions, level);
        for &(tile, _) in positions {
            self.recent.insert(tile, self.frame);
        }
        images
    }

    // 128 decoded 256px BGRA tiles use 32 MiB. Keep a larger active viewport intact.
    fn trim_cache(&mut self, cx: &mut Context<Self>) {
        if self.recent.len() <= 128 {
            return;
        }
        let mut old: Vec<_> = self
            .recent
            .iter()
            .filter(|(tile, frame)| {
                **frame != self.frame && !matches!(self.tiles.get(tile), Some(TileStatus::Loading))
            })
            .map(|(&tile, &frame)| (tile, frame))
            .collect();
        old.sort_unstable_by_key(|(_, frame)| *frame);
        for (tile, _) in old.into_iter().take(self.recent.len() - 128) {
            self.recent.remove(&tile);
            if let Some(TileStatus::Ready(image)) = self.tiles.remove(&tile) {
                cx.drop_image(image, None);
            }
        }
    }

    fn load_map_tiles(&mut self, candidates: Vec<Tile>, cx: &mut Context<Self>) {
        let root = self.root.clone();
        let cached_only = self.cached_only;
        let background = cx.background_executor().clone();
        for tile in candidates {
            if self.pending >= MAX_REQUESTS {
                break;
            }
            if self.tiles.contains_key(&tile) {
                continue;
            }
            self.pending += 1;
            self.tiles.insert(tile, TileStatus::Loading);
            let root = root.clone();
            let background = background.clone();
            cx.spawn(async move |this, cx| {
                let result = background
                    .spawn(async move { tiles::load_image(&root, tile, cached_only) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.pending = this.pending.saturating_sub(1);
                    if cached_only && !this.cached_only && result.is_err() {
                        // Selection changed while the disk lookup was pending.
                        this.tiles.remove(&tile);
                    } else {
                        this.tiles
                            .insert(tile, result.map_or(TileStatus::Failed, TileStatus::Ready));
                    }
                    this.trim_cache(cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }
}
// Use this frame's layout for both edges so adjoining tiles share a boundary.
fn pinned_tile_bounds(
    bounds: Bounds<Pixels>,
    viewport: MapViewport,
    origin: Point,
    side: f64,
) -> Bounds<Pixels> {
    let project = |x: f64, y: f64| {
        bounds.origin
            + point(
                bounds.size.width * (x / viewport.width) as f32,
                bounds.size.height * (y / viewport.height) as f32,
            )
    };
    let start = project(origin.x, origin.y);
    let end = project(origin.x + side, origin.y + side);
    Bounds::new(start, size(end.x - start.x, end.y - start.y))
}

fn viewport_for(bounds: Bounds<Pixels>) -> MapViewport {
    MapViewport {
        width: f64::from(f32::from(bounds.size.width)),
        height: f64::from(f32::from(bounds.size.height)),
    }
}

#[cfg(test)]
mod tests;

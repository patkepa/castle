mod model;
mod tiles;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::{Duration, Instant},
};

use castle_runtime::RelationshipView;
use gpui::{
    AnyElement, Bounds, Context, Div, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent,
    Pixels, Point as UiPoint, ScrollWheelEvent, SharedString, canvas, div, img, prelude::*, px,
    rgb, rgba,
};
use url::Url;

use super::{CastleApp, Mode, muted, parse_color, people_button};
use crate::{route::Route, theme::*};
use model::{
    Camera, Location, MapViewport, Point, Precision, TILE_SIZE, Tile, map_locations, visible_tiles,
};

const MAX_REQUESTS: usize = 4;
const MAP_BACKGROUND: u32 = 0x18272c;
const EARTH_CIRCUMFERENCE_M: f64 = 40_075_016.69;

#[derive(Default)]
pub(super) struct MapState {
    viewport: Option<Bounds<Pixels>>,
    camera: Option<Camera>,
    selected: Option<String>,
    tiles: HashMap<Tile, TileStatus>,
    pending: usize,
    drag: Option<(UiPoint<Pixels>, Camera)>,
    last_zoom: Option<Instant>,
}

enum TileStatus {
    Loading,
    Ready(PathBuf),
    Failed,
}

impl MapState {
    pub(super) fn reset(&mut self) {
        self.viewport = None;
        self.camera = None;
        self.selected = None;
        self.end_drag();
    }

    pub(super) fn end_drag(&mut self) {
        self.drag = None;
        self.last_zoom = None;
    }
}

impl CastleApp {
    pub(super) fn render_people_map(&self, view: &RelationshipView, cx: &mut Context<Self>) -> Div {
        let locations = map_locations(view);
        let people_count = locations
            .iter()
            .flat_map(|location| &location.placements)
            .map(|placement| &placement.person_id)
            .collect::<HashSet<_>>()
            .len();
        let cities = locations
            .iter()
            .filter(|location| location.precision == Precision::City)
            .count();
        let addresses = locations.len() - cities;
        let summary = format!(
            "{people_count} {} · {addresses} {} · {cities} {}",
            if people_count == 1 {
                "person"
            } else {
                "people"
            },
            if addresses == 1 {
                "address"
            } else {
                "addresses"
            },
            if cities == 1 {
                "city zone"
            } else {
                "city zones"
            },
        );
        let selected = self
            .people
            .map
            .selected
            .as_ref()
            .and_then(|id| locations.iter().find(|location| &location.id == id));
        let map = self.render_map_surface(&locations, cx);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .px_4()
                    .py_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(muted(summary))
                    .child(muted("● Exact address    ◯ City only")),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(map)
                    .child(self.render_map_locations(&locations, selected, cx)),
            )
    }

    fn render_map_surface(&self, locations: &[Location], cx: &mut Context<Self>) -> AnyElement {
        let state = &self.people.map;
        let viewport = state.viewport.map(viewport_for).unwrap_or(MapViewport {
            width: 800.,
            height: 550.,
        });
        let camera = state
            .camera
            .unwrap_or_else(|| Camera::fit(locations, viewport));
        let tile_positions = visible_tiles(camera, viewport);
        let unavailable = tile_positions
            .iter()
            .any(|(tile, _)| matches!(state.tiles.get(tile), Some(TileStatus::Failed)));
        let any_ready = tile_positions
            .iter()
            .any(|(tile, _)| matches!(state.tiles.get(tile), Some(TileStatus::Ready(_))));
        let needs_layout = state.viewport;
        let requested_camera = state.camera;
        let candidates = if state.drag.is_none() {
            tile_positions
                .iter()
                .map(|(tile, _)| *tile)
                .filter(|tile| !state.tiles.contains_key(tile))
                .take(MAX_REQUESTS.saturating_sub(state.pending))
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };

        // Read the GPUI viewport during prepaint. Start work in the next frame
        // so resize and pan changes never request tiles for an assumed size.
        let weak = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, window, _| {
                if needs_layout != Some(bounds) || !candidates.is_empty() {
                    window.on_next_frame(move |_, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            if this.route != Route::RelationshipGraph
                                || this.people.mode != Mode::Map
                            {
                                return;
                            }
                            if this.people.map.viewport != Some(bounds) {
                                this.people.map.viewport = Some(bounds);
                                cx.notify();
                            } else if this.people.map.camera == requested_camera {
                                this.load_map_tiles(candidates, cx);
                            }
                        });
                    });
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top_0()
        .bottom_0()
        .left_0()
        .right_0();

        div()
            .id("people-map-surface")
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(rgb(MAP_BACKGROUND))
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, _| {
                    this.people.map.drag = Some((event.position, camera));
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    if this.people.map.drag.take().is_some() {
                        cx.notify();
                    }
                    return;
                }
                if let Some((origin, start)) = this.people.map.drag {
                    let delta = event.position - origin;
                    if f64::from(f32::from(delta.x)).hypot(f64::from(f32::from(delta.y))) > 3.
                        || this.people.map.camera.is_some()
                    {
                        this.people.map.camera = Some(
                            start.pan(f64::from(f32::from(delta.x)), f64::from(f32::from(delta.y))),
                        );
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.people.map.drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.people.map.drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_scroll_wheel(cx.listener(move |this, event: &ScrollWheelEvent, _, cx| {
                let state = &mut this.people.map;
                let delta = f32::from(event.delta.pixel_delta(px(24.)).y);
                if delta.abs() < 1.
                    || state
                        .last_zoom
                        .is_some_and(|last| last.elapsed() < Duration::from_millis(100))
                {
                    return;
                }
                state.last_zoom = Some(Instant::now());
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
                        .zoom_at(if delta > 0. { 1 } else { -1 }, offset),
                );
                cx.notify();
            }))
            .child(measure)
            .children(tile_positions.into_iter().map(|(tile, point)| {
                let position = div()
                    .absolute()
                    .left(px(point.x as f32))
                    .top(px(point.y as f32))
                    .size(px(TILE_SIZE as f32));
                if let Some(TileStatus::Ready(path)) = state.tiles.get(&tile) {
                    position.child(img(path.clone()).size_full())
                } else {
                    position.border_1().border_color(rgb(0x26373e))
                }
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
                        .child(muted(if any_ready {
                            "Some map tiles are unavailable"
                        } else {
                            "Basemap unavailable"
                        }))
                        .child(people_button("people-retry-map", "Retry", false).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.people
                                    .map
                                    .tiles
                                    .retain(|_, status| !matches!(status, TileStatus::Failed));
                                cx.notify();
                            }),
                        )),
                )
            })
            .child(
                people_button(
                    "people-osm-attribution",
                    "© OpenStreetMap contributors",
                    false,
                )
                .absolute()
                .right_0()
                .bottom_0()
                .on_click(
                    cx.listener(|_, _, _, cx| {
                        cx.open_url("https://www.openstreetmap.org/copyright")
                    }),
                ),
            )
            .into_any_element()
    }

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
                [("Zoom in", 1), ("Zoom out", -1), ("Fit locations", 0)].map(|(label, step)| {
                    people_button(label, label, false).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.people.map.camera =
                                (step != 0).then(|| camera.zoom_at(step, Point::default()));
                            cx.notify();
                        },
                    ))
                }),
            )
            .into_any_element()
    }

    fn render_map_marker(
        &self,
        location: &Location,
        marker: Point,
        camera: Camera,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = location.people_count();
        let selected = self.people.map.selected.as_ref() == Some(&location.id);
        let city = location.precision == Precision::City;
        let color = if count > 1 {
            0xa78bfa
        } else {
            parse_color(&location.color)
        };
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
                people_button(
                    SharedString::from(format!("people-map-marker-{id}")),
                    badge,
                    selected,
                )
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
                    this.people.map.selected = Some(id.clone());
                    cx.notify();
                })),
            )
            .into_any_element()
    }

    fn load_map_tiles(&mut self, candidates: Vec<Tile>, cx: &mut Context<Self>) {
        if self.people.map.drag.is_some() {
            return;
        }
        let root = self
            .launcher
            .cache_root()
            .join("map-tiles")
            .join("openstreetmap");
        let background = cx.background_executor().clone();
        for tile in candidates {
            if self.people.map.pending >= MAX_REQUESTS {
                break;
            }
            if self.people.map.tiles.contains_key(&tile) {
                continue;
            }
            self.people.map.pending += 1;
            self.people.map.tiles.insert(tile, TileStatus::Loading);
            let root = root.clone();
            let background = background.clone();
            cx.spawn(async move |this, cx| {
                let result = background
                    .spawn(async move { tiles::load_tile(&root, tile) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.people.map.pending = this.people.map.pending.saturating_sub(1);
                    this.people
                        .map
                        .tiles
                        .insert(tile, result.map_or(TileStatus::Failed, TileStatus::Ready));
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn render_map_locations(
        &self,
        locations: &[Location],
        selected: Option<&Location>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut sidebar = div()
            .id("people-map-locations")
            .w(px(288.))
            .flex_none()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .border_l_1()
            .border_color(rgb(LINE))
            .bg(rgb(NAV));
        if let Some(location) = selected {
            sidebar = sidebar
                .child(
                    people_button("people-map-show-all", "All locations", false).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.people.map.selected = None;
                            cx.notify();
                        }),
                    ),
                )
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(location.address.clone()),
                )
                .child(muted(if location.precision == Precision::City {
                    "City area · exact address unknown"
                } else {
                    "Exact address"
                }))
                .child(self.location_zoom(location, "Zoom to location", cx))
                .when_some(
                    Url::parse(&location.maps_url)
                        .ok()
                        .filter(|url| matches!(url.scheme(), "http" | "https")),
                    |sidebar, url| {
                        sidebar.child(
                            people_button("people-map-open-maps", "Open in Maps", false).on_click(
                                cx.listener(move |_, _, _, cx| cx.open_url(url.as_str())),
                            ),
                        )
                    },
                )
                .children(location.placements.iter().map(|placement| {
                    let id = placement.note_id.clone();
                    let other = locations
                        .iter()
                        .filter(|candidate| candidate.id != location.id)
                        .filter(|candidate| {
                            candidate
                                .placements
                                .iter()
                                .any(|other| other.person_id == placement.person_id)
                        });
                    div()
                        .id(SharedString::from(format!(
                            "people-map-placement-{}",
                            placement.id
                        )))
                        .p_2()
                        .rounded_sm()
                        .bg(rgb(PANEL))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            people_button(
                                SharedString::from(format!("people-map-note-{}", placement.id)),
                                placement.name.clone(),
                                false,
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.navigate(Route::Note(id.clone()), cx);
                                    this.focus_shell(window);
                                },
                            )),
                        )
                        .child(muted(placement.label.clone()))
                        .children(other.map(|other| self.location_zoom(other, &other.address, cx)))
                }));
        } else {
            sidebar = sidebar.child(div().font_weight(FontWeight::SEMIBOLD).child("Locations"))
                .when(locations.is_empty(), |pane| pane.child(muted("No mapped locations. Run the location sync to add coordinates to person notes.")))
                .children(locations.iter().map(|location| self.location_zoom(location, &location.address, cx)));
        }
        sidebar.into_any_element()
    }

    fn location_zoom(
        &self,
        location: &Location,
        title: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = location.id.clone();
        let zoom = if location.precision == Precision::City {
            10
        } else {
            13
        };
        let center = location.coordinate.project();
        people_button(
            SharedString::from(format!("people-map-show-{id}")),
            title.to_owned(),
            false,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.people.map.selected = Some(id.clone());
            this.people.map.camera = Some(Camera { center, zoom });
            cx.notify();
        }))
        .into_any_element()
    }
}

fn viewport_for(bounds: Bounds<Pixels>) -> MapViewport {
    MapViewport {
        width: f64::from(f32::from(bounds.size.width)),
        height: f64::from(f32::from(bounds.size.height)),
    }
}

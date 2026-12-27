mod model;

use super::{CastleApp, muted, parse_color, people_button};
use crate::{
    route::Route,
    theme::*,
    ui::map::{Coordinate, MapView, Marker, Precision},
};
use castle_runtime::{AppSnapshot, RelationshipView, SessionEpoch};
use gpui::{AnyElement, Context, Div, Entity, FontWeight, SharedString, div, prelude::*, px, rgb};
use model::{Location, map_locations};
use std::{cell::RefCell, collections::HashSet};
use url::Url;

#[derive(Default)]
pub(super) struct MapState {
    surface: std::cell::OnceCell<Entity<MapView>>,
    data: RefCell<Option<MapData>>,
}

impl MapState {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(super) fn end_drag(&self, cx: &mut Context<CastleApp>) {
        if let Some(surface) = self.surface.get() {
            surface.update(cx, |map, _| map.end_drag());
        }
    }
}

struct MapData {
    key: (SessionEpoch, u64, &'static str),
    locations: Vec<Location>,
    summary: String,
}

impl CastleApp {
    #[cfg(all(any(target_os = "macos", target_os = "ios"), not(test)))]
    pub(in crate::ui) fn people_map_surface(&self) -> Option<&Entity<MapView>> {
        self.people
            .map
            .surface
            .get()
            .filter(|_| self.people.shows_map())
    }

    pub(super) fn render_people_map(
        &self,
        library: &AppSnapshot,
        view: &RelationshipView,
        cx: &mut Context<Self>,
    ) -> Div {
        let map = self.people.map.surface.get_or_init(|| {
            let surface = cx.new(|cx| MapView::new(self.launcher.cache_root(), cx));
            cx.subscribe(&surface, |_, _, _: &crate::ui::map::MarkerSelected, cx| {
                cx.notify()
            })
            .detach();
            surface
        });
        let key = (library.epoch(), library.sequence(), self.people.grouping);
        let mut data = self.people.map.data.borrow_mut();
        if data.as_ref().is_none_or(|data| data.key != key) {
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

            let markers = locations
                .iter()
                .map(|location| Marker {
                    id: location.id.clone(),
                    coordinate: location.coordinate,
                    precision: location.precision,
                    color: parse_color(&location.color),
                    count: location.people_count(),
                })
                .collect();
            map.update(cx, |map, cx| map.set_markers(markers, cx));
            *data = Some(MapData {
                key,
                locations,
                summary,
            });
        }
        let data = data.as_ref().unwrap();
        let locations = &data.locations;
        let selected = map
            .read(cx)
            .selected()
            .and_then(|id| locations.iter().find(|location| location.id == id));
        let pane = div().flex().flex_col().flex_1().min_h_0();
        #[cfg(all(any(target_os = "macos", target_os = "ios"), not(test)))]
        let pane = {
            let owner = cx.weak_entity();
            pane.child(
                gpui::canvas(
                    move |_, window, cx| super::super::canvas::listen_magnify(owner, window, cx),
                    |_, _, _, _| {},
                )
                .absolute(),
            )
        };
        pane.child(
            div()
                .px_4()
                .py_2()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .border_b_1()
                .border_color(rgb(LINE))
                .child(muted(data.summary.clone()))
                .child(muted("● Exact address    ◯ City only")),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(map.clone())
                .child(self.render_map_locations(locations, selected, cx)),
        )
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
                            this.people
                                .map
                                .surface
                                .get()
                                .unwrap()
                                .update(cx, |map, cx| map.select(None, cx));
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
                                    this.focus_shell(window, cx);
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
        people_button(
            SharedString::from(format!("people-map-show-{id}")),
            title.to_owned(),
            false,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.people
                .map
                .surface
                .get()
                .unwrap()
                .update(cx, |map, cx| map.focus_marker(&id, cx));
            cx.notify();
        }))
        .into_any_element()
    }
}

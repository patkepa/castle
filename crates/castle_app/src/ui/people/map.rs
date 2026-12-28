mod model;

use super::{CastleApp, PROFILE_WIDTH, profile::web_address};
use crate::{
    route::Route,
    theme::*,
    ui::{
        brick::GAP,
        controls::{choice_button, panel_button},
        map::{Coordinate, MapView, Marker, Precision},
        panel::{PANEL_INSET, section_heading},
        sentence::count,
    },
};
use castle_runtime::{AppSnapshot, RelationshipView, SessionEpoch};
use gpui::{Context, Div, Entity, SharedString, Stateful, div, prelude::*, px, rgb};
use model::{Location, map_locations};
use std::{cell::RefCell, collections::HashSet};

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

    /// The map, with its places brought up to date with the library.
    fn people_map(
        &self,
        library: &AppSnapshot,
        view: &RelationshipView,
        cx: &mut Context<Self>,
    ) -> Entity<MapView> {
        let map = self.people.map.surface.get_or_init(|| {
            let brick = self.brick.clone();
            let surface =
                cx.new(|cx| MapView::new(self.launcher.cache_root(), cx).with_brick(brick));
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
            let markers = locations
                .iter()
                .map(|location| Marker {
                    id: location.id.clone(),
                    coordinate: location.coordinate,
                    precision: location.precision,
                    count: location.people_count(),
                })
                .collect();
            map.update(cx, |map, cx| map.set_markers(markers, cx));
            *data = Some(MapData {
                key,
                summary: summary(&locations),
                locations,
            });
        }
        map.clone()
    }

    pub(super) fn people_map_summary(
        &self,
        library: &AppSnapshot,
        view: &RelationshipView,
        cx: &mut Context<Self>,
    ) -> String {
        self.people_map(library, view, cx);
        let data = self.people.map.data.borrow();
        data.as_ref()
            .map_or_else(String::new, |data| data.summary.clone())
    }

    pub(super) fn render_people_map(
        &self,
        library: &AppSnapshot,
        view: &RelationshipView,
        cx: &mut Context<Self>,
    ) -> Div {
        let map = self.people_map(library, view, cx);
        let data = self.people.map.data.borrow();
        let locations = data.as_ref().map_or(&[][..], |data| &data.locations);
        let selected = map
            .read(cx)
            .selected()
            .and_then(|id| locations.iter().find(|location| location.id == id));
        let list = div()
            .id("people-map-locations")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(PANEL_INSET))
            .pb(px(24.));
        let list = match selected {
            Some(location) => list.child(self.map_location(location, locations, cx)),
            None => list
                .pt(px(4.))
                .child(section_heading("Places"))
                .when(locations.is_empty(), |list| {
                    list.child(
                        div()
                            .text_color(rgb(MUTED))
                            .child("Nobody has a place on the map yet. Run the location sync to add coordinates to person notes."),
                    )
                })
                .children(locations.iter().map(|location| self.map_row(location, cx))),
        };
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .gap(px(GAP))
            .map(|pane| {
                #[cfg(all(any(target_os = "macos", target_os = "ios"), not(test)))]
                let pane = {
                    let owner = cx.weak_entity();
                    pane.child(
                        gpui::canvas(
                            move |_, window, cx| {
                                super::super::canvas::listen_magnify(owner, window, cx)
                            },
                            |_, _, _, _| {},
                        )
                        .absolute(),
                    )
                };
                pane.child(map)
            })
            .child(
                self.side_panel()
                    .w(px(PROFILE_WIDTH - GAP))
                    .flex_none()
                    .child(list),
            )
    }

    /// One place, and everyone who can be found there.
    fn map_location(
        &self,
        location: &Location,
        locations: &[Location],
        cx: &mut Context<Self>,
    ) -> Div {
        let show_all = panel_button("people-map-show-all", "cross", "All places", cx).on_click(
            cx.listener(|this, _, _, cx| {
                if let Some(map) = this.people.map.surface.get() {
                    map.update(cx, |map, cx| map.select(None, cx));
                }
                cx.notify();
            }),
        );
        let precision = match location.precision {
            Precision::City => "Somewhere in the city",
            _ => "Exact address",
        };
        let id = location.id.clone();
        let zoom = choice_button("people-map-zoom", "Zoom in", true, cx)
            .on_click(cx.listener(move |this, _, _, cx| this.show_on_map(&id, cx)));
        let open = web_address(&location.maps_url).map(|address| {
            choice_button("people-map-open-maps", "Open in Maps", true, cx)
                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&address)))
        });
        let button = |button: gpui_kit::component::button::Button| {
            div()
                .h(px(30.))
                .rounded(px(6.))
                .bg(rgb(BUTTON))
                .child(button.px(px(12.)).rounded(px(6.)))
        };
        div()
            .pt(px(20.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .mr(px(10. - PANEL_INSET))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(HEAD_FONT)
                            .text_size(px(21.))
                            .line_height(px(27.))
                            .child(location.address.clone()),
                    )
                    .child(show_all),
            )
            .child(div().mt(px(6.)).text_color(rgb(MUTED)).child(precision))
            .child(
                div()
                    .mt(px(14.))
                    .flex()
                    .gap(px(6.))
                    .child(button(zoom))
                    .children(open.map(button)),
            )
            .child(section_heading("People here"))
            .children(location.placements.iter().map(|placement| {
                let id = placement.note_id.clone();
                let elsewhere = locations.iter().filter(|other| {
                    let mut people = other.placements.iter();
                    other.id != location.id
                        && people.any(|other| other.person_id == placement.person_id)
                });
                let row = self
                    .link_row(
                        format!("people-map-note-{}", placement.id),
                        placement.name.clone(),
                        placement.label.clone(),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.navigate(Route::Note(id.clone()), cx);
                        this.focus_shell(window, cx);
                    }));
                let others = elsewhere.map(|other| self.map_row(other, cx).pl(px(24.)));
                let others = others.collect::<Vec<_>>();
                div().child(row).children(others)
            }))
    }

    fn map_row(&self, location: &Location, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = location.id.clone();
        let people = location.people_count();
        self.link_row(
            SharedString::from(format!("people-map-show-{id}")),
            location.address.clone(),
            count(people as i64, "1 person", "people"),
        )
        .on_click(cx.listener(move |this, _, _, cx| this.show_on_map(&id, cx)))
    }

    fn show_on_map(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(map) = self.people.map.surface.get() {
            map.update(cx, |map, cx| map.focus_marker(id, cx));
        }
        cx.notify();
    }
}

/// "10 people at 3 addresses and in 5 cities"
fn summary(locations: &[Location]) -> String {
    let people = locations
        .iter()
        .flat_map(|location| &location.placements)
        .map(|placement| &placement.person_id)
        .collect::<HashSet<_>>();
    let cities = locations
        .iter()
        .filter(|location| location.precision == Precision::City)
        .count();
    let addresses = locations.len() - cities;
    let mut places = Vec::new();
    if addresses > 0 {
        places.push(format!(
            "at {}",
            count(addresses as i64, "1 address", "addresses")
        ));
    }
    if cities > 0 {
        places.push(format!("in {}", count(cities as i64, "1 city", "cities")));
    }
    if places.is_empty() {
        return "Nobody is on the map".into();
    }
    let people = count(people.len() as i64, "1 person", "people");
    format!("{people} {}", places.join(" and "))
}

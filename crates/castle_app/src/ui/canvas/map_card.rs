use super::{
    CastleApp, OpenCanvas, TextInput, TextInputKind,
    cards::{CardDialog, CardPurpose},
    geometry::Rect,
};
use crate::{
    theme::*,
    ui::{
        actions::SaveNote,
        map::{Coordinate, MapView},
    },
};
use castle_runtime::{CanvasNode, CanvasNodeKind};
use gpui::{Context, Div, Focusable, SharedString, Window, div, prelude::*, px, rgb};
use gpui_kit::component::button::{Button, ButtonVariants};
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Clone, Debug)]
pub(super) struct Location {
    label: String,
    point: Coordinate,
    zoom: u8,
}

impl Location {
    pub(super) fn read(node: &CanvasNode) -> Option<Self> {
        let element = node.properties.get("castleElement")?;
        if node.kind != CanvasNodeKind::Text
            || element["kind"] != "castle.map"
            || element["version"] != 1
        {
            return None;
        }
        let data = &element["data"];
        let [pin] = data["pins"].as_array()?.as_slice() else {
            return None;
        };
        let zoom = data["zoom"].as_u64()?;
        if !(2..=19).contains(&zoom) {
            return None;
        }
        Some(Self {
            label: node.text("text")?.to_owned(),
            point: Coordinate::new(pin["latitude"].as_f64(), pin["longitude"].as_f64())?,
            zoom: zoom as u8,
        })
    }

    fn write(&self, node: &mut CanvasNode) {
        node.set_text("text", self.label.clone());
        let element = node
            .properties
            .entry("castleElement".to_string())
            .or_insert_with(|| {
                json!({
                    "kind":"castle.map","version":1,"data":{"pins":[{"id":"p1"}]}
                })
            });
        let data = &mut element["data"];
        data["zoom"] = json!(self.zoom);
        let pin = &mut data["pins"][0];
        pin["label"] = json!(self.label);
        pin["latitude"] = json!(self.point.lat);
        pin["longitude"] = json!(self.point.lon);
    }

    fn coordinates(query: &str) -> Option<Result<Self, &'static str>> {
        let (lat, lon) = query.split_once(',')?;
        let lat = lat.trim().parse().ok()?;
        let lon = lon.trim().parse().ok()?;
        Some(
            Coordinate::new(Some(lat), Some(lon))
                .map(|point| Self {
                    label: query.into(),
                    point,
                    zoom: 17,
                })
                .ok_or("Latitude must be within ±90° and longitude within ±180°."),
        )
    }
}

fn places(response: &Value) -> Vec<Location> {
    response["features"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|feature| {
            let coords = &feature["geometry"]["coordinates"];
            let point = Coordinate::new(coords[1].as_f64(), coords[0].as_f64())?;
            let fields = &feature["properties"];
            let mut parts = Vec::new();
            let street = ["street", "housenumber"]
                .iter()
                .filter_map(|k| fields[*k].as_str())
                .collect::<Vec<_>>()
                .join(" ");
            for part in [
                fields["name"].as_str(),
                Some(&street),
                fields["city"].as_str(),
                fields["state"].as_str(),
                fields["country"].as_str(),
            ]
            .into_iter()
            .flatten()
            {
                if !part.is_empty() && !parts.contains(&part) {
                    parts.push(part)
                }
            }
            let zoom = match fields["type"]
                .as_str()
                .or_else(|| fields["osm_value"].as_str())
            {
                Some("country") => 6,
                Some("state" | "county") => 8,
                Some("city" | "town" | "village") => 11,
                Some("district" | "locality") => 14,
                Some("street") => 16,
                _ => 17,
            };
            (!parts.is_empty()).then(|| Location {
                label: parts.join(", "),
                point,
                zoom,
            })
        })
        .take(5)
        .collect()
}

fn lookup(query: &str) -> anyhow::Result<Vec<Location>> {
    let mut url = url::Url::parse("https://photon.komoot.io/api/")?;
    url.query_pairs_mut()
        .append_pair("q", query)
        .append_pair("limit", "5");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .user_agent(concat!(
            "CastleDesktop/",
            env!("CARGO_PKG_VERSION"),
            " (+https://github.com/patkepa/castle)"
        ))
        .timeout_global(Some(Duration::from_secs(10)))
        .max_redirects(0)
        .build()
        .into();
    let bytes = agent
        .get(url.as_str())
        .call()?
        .body_mut()
        .with_config()
        .limit(512 * 1024)
        .read_to_vec()?;
    Ok(places(&serde_json::from_slice(&bytes)?))
}

#[derive(Default)]
pub(super) struct Picker {
    editing: Option<String>,
    selected: Option<Location>,
    results: Vec<Location>,
    status: &'static str,
    loading: bool,
}

impl CastleApp {
    pub(super) fn request_map(
        &mut self,
        bounds: Rect,
        editing: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.apply_canvas_value(cx) {
            return;
        }
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let selected = editing
            .as_ref()
            .and_then(|id| active.document.data.nodes.iter().find(|n| &n.id == id))
            .and_then(Location::read);
        let input = cx.new(|cx| {
            TextInput::new(
                cx,
                TextInputKind::FormField("canvas-map"),
                "Street and city, or latitude, longitude",
            )
        });
        input.focus_handle(cx).focus(window, cx);
        active.card_dialog = Some(CardDialog {
            kind: CanvasNodeKind::Text,
            bounds,
            source: None,
            input,
            purpose: CardPurpose::Map(Picker {
                editing,
                selected,
                ..Default::default()
            }),
        });
        cx.notify();
    }

    fn picker(&mut self) -> Option<&mut Picker> {
        let dialog = self.canvas.active.as_mut()?.card_dialog.as_mut()?;
        let CardPurpose::Map(picker) = &mut dialog.purpose else {
            return None;
        };
        Some(picker)
    }

    pub(super) fn search_map(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self
            .canvas
            .active
            .as_ref()
            .and_then(|a| a.card_dialog.as_ref())
        else {
            return;
        };
        let input = dialog.input.clone();
        let query = input.read(cx).text().trim().to_owned();
        let Some(picker) = self.picker() else { return };
        if picker.loading || query.is_empty() {
            return;
        }
        picker.results.clear();
        picker.selected = None;
        cx.notify();
        if let Some(result) = Location::coordinates(&query) {
            picker.status = "";
            match result {
                Ok(place) => picker.selected = Some(place),
                Err(message) => picker.status = message,
            }
            return;
        }
        picker.loading = true;
        picker.status = "Searching…";
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let (query, result) = background
                .spawn(async move {
                    let result = lookup(&query);
                    (query, result)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(dialog) = this
                    .canvas
                    .active
                    .as_mut()
                    .and_then(|a| a.card_dialog.as_mut())
                    .filter(|d| d.input == input)
                else {
                    return;
                };
                let CardPurpose::Map(picker) = &mut dialog.purpose else {
                    return;
                };
                picker.loading = false;
                if dialog.input.read(cx).text().trim() != query {
                    picker.status = "Search again for the updated location.";
                    cx.notify();
                    return;
                }
                picker.status = match result {
                    Ok(rows) if rows.is_empty() => "No matches. Try adding a city or country.",
                    Ok(rows) => {
                        picker.results = rows;
                        "Choose a location"
                    }
                    Err(_) => "Search unavailable. Try again or enter coordinates.",
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn save_map(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(dialog) = &active.card_dialog else {
            return;
        };
        let CardPurpose::Map(picker) = &dialog.purpose else {
            return;
        };
        let Some(place) = picker.selected.clone() else {
            return;
        };
        let bounds = dialog.bounds;
        let id = if let Some(id) = picker.editing.clone() {
            let Some(index) = active
                .document
                .data
                .nodes
                .iter()
                .position(|node| node.id == id && Location::read(node).is_some())
            else {
                return;
            };
            active.remember();
            place.write(&mut active.document.data.nodes[index]);
            id
        } else {
            let id = active.unique_id("node");
            let mut node = CanvasNode {
                id: id.clone(),
                kind: CanvasNodeKind::Text,
                x: bounds.x,
                y: bounds.y,
                width: bounds.width,
                height: bounds.height,
                properties: Default::default(),
            };
            place.write(&mut node);
            active.remember();
            active.document.data.nodes.push(node);
            id
        };
        active.card_dialog = None;
        active.selected.clear();
        active.value = None;
        active.focus.focus(window, cx);
        self.canvas.error = None;
        self.change_canvas(cx);
        self.select_canvas_node(&id, cx);
    }

    pub(super) fn map_dialog(
        &self,
        dialog: &CardDialog,
        picker: &Picker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let editing = picker.editing.is_some();
        div()
            .flex()
            .flex_col()
            .p_3()
            .gap_2()
            .bg(rgb(PANEL))
            .on_action(cx.listener(|this, _: &SaveNote, _, cx| this.search_map(cx)))
            .child(if editing { "Edit map" } else { "Add map" })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(div().flex_1().min_w_0().child(dialog.input.clone()))
                    .child(
                        Button::new("map-search")
                            .label("Search")
                            .on_click(cx.listener(|this, _, _, cx| this.search_map(cx))),
                    ),
            )
            .child(div().text_xs().text_color(rgb(MUTED)).child(
                "Place names are sent to Photon. Exact coordinates are saved in the canvas.",
            ))
            .when(!picker.status.is_empty(), |form| {
                form.child(div().text_sm().child(picker.status))
            })
            .children(picker.results.iter().enumerate().map(|(index, place)| {
                let location = place.clone();
                Button::new(("place", index))
                    .ghost()
                    .w_full()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(place.label.clone()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(picker) = this.picker() {
                            picker.selected = Some(location.clone());
                            picker.results.clear();
                            picker.status = "";
                            cx.notify();
                        }
                    }))
            }))
            .when_some(picker.selected.as_ref(), |form, location| {
                let (width, height) = map_size(dialog.bounds);
                let scale = (380. / width).min(176. / height).min(2.);
                let surface = self.pinned_map(
                    "preview",
                    location,
                    dialog.bounds,
                    scale,
                    false,
                    (window, cx),
                );
                form.child(div().text_sm().child(location.label.clone()))
                    .child(
                        div().flex().justify_center().child(
                            div()
                                .w(px((width * scale).min(380.) as f32))
                                .max_w_full()
                                .h(px((height * scale).min(176.) as f32))
                                .flex()
                                .child(surface),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_1()
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .text_xs()
                                    .text_color(rgb(MUTED))
                                    .child(format!(
                                        "{:.6}, {:.6}",
                                        location.point.lat, location.point.lon
                                    )),
                            )
                            .children([("−", -1i8), ("+", 1)].map(|(label, step)| {
                                Button::new(label)
                                    .label(label)
                                    .accessibility_label(if step > 0 {
                                        "Zoom in"
                                    } else {
                                        "Zoom out"
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(location) =
                                            this.picker().and_then(|p| p.selected.as_mut())
                                        {
                                            location.zoom = location
                                                .zoom
                                                .saturating_add_signed(step)
                                                .clamp(2, 19);
                                            cx.notify();
                                        }
                                    }))
                            })),
                    )
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .when(picker.selected.is_some(), |row| {
                        row.child(
                            Button::new("save-map")
                                .label(if editing { "Save map" } else { "Add map" })
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.save_map(window, cx)),
                                ),
                        )
                    })
                    .child(Button::new("cancel-map").ghost().label("Cancel").on_click(
                        cx.listener(|this, _, window, cx| {
                            this.cancel_canvas_action(window, cx);
                        }),
                    )),
            )
    }

    fn pinned_map(
        &self,
        id: &str,
        location: &Location,
        bounds: Rect,
        scale: f64,
        cached_only: bool,
        render: (&mut Window, &mut Context<Self>),
    ) -> gpui::Entity<MapView> {
        let (window, cx) = render;
        let key = SharedString::from(format!("canvas-map-{id}"));
        let view = window.use_keyed_state(key, cx, |_, cx| {
            MapView::new(self.launcher.cache_root(), cx)
        });
        view.update(cx, |map, _| {
            map.pin(
                location.point,
                location.zoom,
                map_size(bounds),
                scale,
                cached_only || cfg!(test),
            )
        });
        view
    }

    pub(super) fn map_face(
        &self,
        active: &OpenCanvas,
        node: &CanvasNode,
        place: Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let scale = active.viewport.zoom;
        let rect = active.rect_for(node);
        let selected = active.selected_node().is_some_and(|n| n.id == node.id);
        let id = node.id.clone();
        let show_edit = selected
            && rect.width as f64 * scale >= 180.
            && rect.height as f64 * scale >= 110.
            && active.tool.is_none()
            && !active.connection.picking();
        div()
            .size_full()
            .relative()
            .flex()
            .child(self.pinned_map(
                &format!("node-{id}"),
                &place,
                rect,
                scale,
                !selected,
                (window, cx),
            ))
            .when(show_edit, |card| {
                card.child(
                    div()
                        .absolute()
                        .top_1()
                        .right_1()
                        .rounded_sm()
                        .bg(rgb(NAV))
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(Button::new("edit-map").ghost().label("Edit").on_click(
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.request_map(rect, Some(id.clone()), window, cx)
                            }),
                        )),
                )
            })
    }
}

// One canvas unit of border on each edge. The map fills the whole card.
fn map_size(rect: Rect) -> (f64, f64) {
    (
        (rect.width as f64 - 2.).max(1.),
        (rect.height as f64 - 2.).max(1.),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::canvas::{PlacementTool, interaction_tests::canvas_window};
    use castle_runtime::JsonCanvas;
    use gpui_kit::test::TestWindowExt;

    #[test]
    fn search_results_use_longitude_first_and_choose_an_area_for_the_place() {
        let results = places(&json!({"features":[
            {"geometry":{"coordinates":[21.0122,52.2297]},"properties":{"name":"Warsaw","city":"Warsaw","country":"Poland","type":"city"}},
            {"geometry":{"coordinates":[21.01,52.2]},"properties":{"street":"Marszałkowska","housenumber":"1","city":"Warsaw","type":"house"}},
            {"geometry":{"coordinates":[21,91]}}
        ]}));
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].label, "Warsaw, Poland");
        assert_eq!(results[0].point.lat, 52.2297);
        assert_eq!(results[1].label, "Marszałkowska 1, Warsaw");
        assert!(results[0].zoom < results[1].zoom);
    }

    #[test]
    fn map_round_trips_coordinates_and_preserves_extension_fields() {
        assert!(Location::coordinates("Marszałkowska, Warsaw").is_none());
        for invalid in ["NaN, 0", "91,0", "0,181"] {
            assert!(Location::coordinates(invalid).unwrap().is_err());
        }
        let mut board=JsonCanvas::parse(r#"{"nodes":[{"id":"map","type":"text","text":"","x":1,"y":1,"width":480,"height":320}]}"#).unwrap();
        let mut place = Location::coordinates("-33.87, 151.21").unwrap().unwrap();
        place.write(&mut board.nodes[0]);
        board.nodes[0].properties.get_mut("castleElement").unwrap()["data"]["pins"][0]["extra"] =
            json!(42);
        place.zoom = 12;
        place.write(&mut board.nodes[0]);
        let board = JsonCanvas::parse(&board.serialize().unwrap()).unwrap();
        let saved = Location::read(&board.nodes[0]).unwrap();
        assert_eq!(
            (saved.point.lat, saved.point.lon, saved.zoom),
            (-33.87, 151.21, 12)
        );
        assert_eq!(
            board.nodes[0].properties["castleElement"]["data"]["pins"][0]["extra"],
            42
        );
    }

    #[gpui::test]
    fn map_placement_and_edit_are_independent_undo_steps(cx: &mut gpui::TestAppContext) {
        let (app, cx, _dir) = canvas_window(cx);
        let bounds = PlacementTool::Map.bounds((240., 160.), (240., 160.));
        cx.update(|window, cx| {
            app.update(cx, |this, cx| {
                this.place_canvas_tool(PlacementTool::Map, bounds, window, cx);
            })
        });
        cx.run_until_parked();
        for (index, query) in ["52.23, 21.01", "51.51, -0.12"].into_iter().enumerate() {
            cx.update(|window, cx| {
                app.update(cx, |this, cx| {
                    if index == 1 {
                        let id = this
                            .canvas
                            .active
                            .as_ref()
                            .unwrap()
                            .selected_node()
                            .unwrap()
                            .id
                            .clone();
                        this.request_map(bounds, Some(id), window, cx);
                    }
                    let dialog = this
                        .canvas
                        .active
                        .as_ref()
                        .unwrap()
                        .card_dialog
                        .as_ref()
                        .unwrap();
                    dialog
                        .input
                        .update(cx, |input, cx| input.set_text(query, cx));
                    this.search_map(cx);
                });
                window.render_frame(cx);
                app.update(cx, |this, cx| {
                    this.save_map(window, cx);
                    let active = this.canvas.active.as_ref().unwrap();
                    assert_eq!(active.document.data.nodes.len(), 3);
                    assert_eq!(active.selected_text(), Some(query));
                })
            });
            cx.update(|window, cx| window.render_frame(cx));
            cx.run_until_parked();
        }
        app.update(cx, |this, cx| {
            this.canvas_history_step(false, cx);
            assert_eq!(
                this.canvas.active.as_ref().unwrap().document.data.nodes[2].text("text"),
                Some("52.23, 21.01")
            );
            this.canvas_history_step(false, cx);
            assert_eq!(
                this.canvas
                    .active
                    .as_ref()
                    .unwrap()
                    .document
                    .data
                    .nodes
                    .len(),
                2
            );
        });
    }
}

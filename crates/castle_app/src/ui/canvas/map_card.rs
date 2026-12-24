use super::{
    CastleApp, OpenCanvas, TextInput, TextInputKind,
    cards::{CardDialog, CardPurpose},
    geometry::Rect,
};
use crate::{
    theme::*,
    ui::{
        actions::SaveNote,
        map::{Coordinate, MapView, PinnedMap},
    },
};
use castle_runtime::{CanvasNode, CanvasNodeKind};
use gpui::{
    Context, CursorStyle, Div, Focusable, MouseButton, Pixels, Point, SharedString, Size, Window,
    div, prelude::*, px, rgb, size,
};
use gpui_kit::{
    base::Link,
    component::{
        Disableable,
        button::{Button, ButtonVariants},
    },
};
use serde_json::{Value, json};
use std::time::Duration;

mod preview;
mod zoom;
pub(super) use zoom::ZoomState;

#[derive(Clone, Debug)]
pub(super) struct Location {
    label: String,
    point: Coordinate,
    zoom: f64,
}

impl OpenCanvas {
    /// Include the in-flight camera so ink follows the tiles before release.
    pub(super) fn drawing_map(&self, node: &CanvasNode) -> Option<((f64, f64), f64)> {
        let place = Location::read(node)?;
        let center = self
            .drag
            .as_ref()
            .and_then(|drag| drag.map_pan_for(&node.id))
            .and_then(|pan| pan.point)
            .unwrap_or(place.point);
        let size = map_size(self.rect_for(node));
        Some(PinnedMap::new(center, place.zoom, size).drawing_projection(size.0))
    }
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
        let level = data["zoom"].as_u64()?;
        let fraction = data["zoomFraction"].as_f64().unwrap_or_default();
        let zoom = level as f64 + fraction;
        if !(0.0..1.0).contains(&fraction) || !(2.0..=19.0).contains(&zoom) {
            return None;
        }
        Some(Self {
            label: node.text("text")?.to_owned(),
            point: Coordinate::new(pin["latitude"].as_f64(), pin["longitude"].as_f64())?,
            zoom,
        })
    }

    fn write(&self, node: &mut CanvasNode) {
        let changed_label = node.text("text") != Some(self.label.as_str());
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
        // Keep version 1's integer level readable by older Castle builds.
        data["zoom"] = json!(self.zoom as u8);
        if self.zoom.fract() != 0. {
            data["zoomFraction"] = json!(self.zoom.fract());
        } else if let Some(fields) = data.as_object_mut() {
            fields.remove("zoomFraction");
        }
        let pin = &mut data["pins"][0];
        if changed_label || pin.get("label").is_none() {
            pin["label"] = json!(self.label);
        }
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
                    zoom: 17.,
                })
                .ok_or("Latitude must be within ±90° and longitude within ±180°."),
        )
    }

    fn coordinate_text(&self) -> String {
        format!("{:.6}, {:.6}", self.point.lat, self.point.lon)
    }

    fn move_pin(&mut self, point: Coordinate) {
        self.point = point;
        // Keep a place name or custom caption. A coordinate caption should
        // still describe the saved pin in other JSON Canvas readers.
        if matches!(Self::coordinates(&self.label), Some(Ok(_))) {
            self.label = self.coordinate_text();
        }
    }

    fn zoom_by(&mut self, step: f64) {
        self.zoom = (self.zoom + step).clamp(2., 19.);
    }
}

// Keep the move grip stable in screen pixels at every canvas zoom.
const GRIP_INSET: f32 = 8.;
const GRIP_WIDTH: f32 = 64.;
const CONTROL_HEIGHT: f32 = 28.;

fn fits_controls(rect: Rect, scale: f64) -> bool {
    rect.width as f64 * scale >= 180. && rect.height as f64 * scale >= 110.
}

pub(super) struct MapPan {
    start: PinnedMap,
    display: Size<Pixels>,
    point: Option<Coordinate>,
}

impl super::elements::BodyDrag for MapPan {
    fn update(&mut self, dx: f32, dy: f32) {
        self.update(gpui::point(px(dx), px(dy)));
    }

    fn finish(self: Box<Self>, app: &mut CastleApp, id: &str, cx: &mut Context<CastleApp>) {
        app.finish_map_pan(id, *self, cx);
    }
}

impl MapPan {
    fn new(place: &Location, rect: Rect, display: Size<Pixels>) -> Self {
        Self {
            start: PinnedMap::new(place.point, place.zoom, map_size(rect)),
            display,
            point: None,
        }
    }

    pub(super) fn for_card(
        active: &OpenCanvas,
        node: &CanvasNode,
        start: Point<Pixels>,
    ) -> Option<Self> {
        let place = Location::read(node)?;
        let rect = Rect::from(node);
        let scale = active.viewport.zoom;
        let (width, height) = map_size(rect);
        let (x, y) = active.canvas_world_point(Some(start));
        let inside = |position: f64, origin: i64, length: f32| {
            let offset = ((position - origin as f64 - 1.) * scale) as f32;
            (GRIP_INSET..=GRIP_INSET + length).contains(&offset)
        };
        if fits_controls(rect, scale)
            && inside(x, rect.x, GRIP_WIDTH)
            && inside(y, rect.y, CONTROL_HEIGHT)
        {
            return None;
        }
        let display = size(px((width * scale) as f32), px((height * scale) as f32));
        Some(Self::new(&place, rect, display))
    }

    pub(super) fn update(&mut self, offset: Point<Pixels>) {
        let (dx, dy) = (f32::from(offset.x), f32::from(offset.y));
        self.point = (dx.hypot(dy) >= 3.).then(|| {
            let fraction = |delta: f32, length: Pixels| {
                f64::from(delta) / f64::from(f32::from(length).max(1.))
            };
            self.start.pan(
                fraction(dx, self.display.width),
                fraction(dy, self.display.height),
            )
        });
    }
}

pub(super) fn map_credit(id: &'static str) -> Link {
    Link::new(id)
        .debug_selector(move || id.into())
        .href("https://www.openstreetmap.org/copyright")
        .open_with(|url, _, _, cx| cx.open_url(url))
        .accessibility_label("OpenStreetMap copyright and license")
        .text_size(px(11.))
        .line_height(px(15.))
        .text_color(rgb(TEXT_SECONDARY))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .hover(|link| link.underline())
        .child("© OpenStreetMap")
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
                Some("country") => 6.,
                Some("state" | "county") => 8.,
                Some("city" | "town" | "village") => 11.,
                Some("district" | "locality") => 14.,
                Some("street") => 16.,
                _ => 17.,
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
    drag: Option<(Point<Pixels>, MapPan)>,
    preview: gpui::ScrollHandle,
    results: Vec<Location>,
    status: &'static str,
    loading: bool,
}

enum MapEdit {
    Pin(Coordinate),
    ZoomButton(f64),
    ZoomGesture(f64),
}

impl CastleApp {
    pub(super) fn finish_map_pan(&mut self, id: &str, pan: MapPan, cx: &mut Context<Self>) {
        if let Some(point) = pan.point {
            self.adjust_map(id, MapEdit::Pin(point), cx);
        } else {
            cx.notify();
        }
    }

    fn adjust_map(&mut self, id: &str, edit: MapEdit, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(index) = active
            .document
            .data
            .nodes
            .iter()
            .position(|node| node.id == id)
        else {
            return;
        };
        let Some(mut place) = Location::read(&active.document.data.nodes[index]) else {
            return;
        };
        let original = (place.point.lat, place.point.lon, place.zoom);
        match edit {
            MapEdit::Pin(point) => place.move_pin(point),
            MapEdit::ZoomButton(step) | MapEdit::ZoomGesture(step) => place.zoom_by(step),
        }
        if original == (place.point.lat, place.point.lon, place.zoom) {
            return;
        }
        let sync_caption = active.selected.contains(id)
            && active.selected.len() == 1
            && active.selected_text() != Some(&place.label)
            && !active.has_draft(cx);
        if !matches!(edit, MapEdit::ZoomGesture(_))
            || !active.map_zoom.continue_edit(id, active.change)
        {
            active.remember();
        }
        place.write(&mut active.document.data.nodes[index]);
        if sync_caption {
            self.revert_canvas_field(cx);
        }
        self.change_canvas(cx);
    }

    fn map_zoom_buttons(id: Option<&str>, zoom: f64, cx: &mut Context<Self>) -> [Button; 2] {
        [("−", -1., 2.), ("+", 1., 19.)].map(|(label, step, limit)| {
            let id = id.map(str::to_owned);
            Button::new(label)
                .disabled(zoom == limit)
                .accessibility_label(if step > 0. {
                    "Zoom map in"
                } else {
                    "Zoom map out"
                })
                .when(id.is_some(), |button| {
                    button.ghost().p_0().size(px(CONTROL_HEIGHT))
                })
                .child(
                    div()
                        .text_size(px(15.))
                        .debug_selector(move || format!("map-zoom-{step}"))
                        .child(label),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(id) = &id {
                        this.adjust_map(id, MapEdit::ZoomButton(step), cx);
                    } else if let Some(place) = this.picker().and_then(|p| p.selected.as_mut()) {
                        place.zoom_by(step);
                        cx.notify();
                    }
                }))
        })
    }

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
        picker.drag = None;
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
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(if editing { "Edit map" } else { "Add map" })
                    .child(map_credit("picker-map-credit")),
            )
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
                let mut location = location.clone();
                if let Some(point) = picker.drag.as_ref().and_then(|(_, pan)| pan.point) {
                    location.move_pin(point);
                }
                let (width, height) = map_size(dialog.bounds);
                let scale = (380. / width).min(176. / height).min(2.);
                let surface = self.pinned_map(
                    "preview",
                    &location,
                    dialog.bounds,
                    scale,
                    false,
                    (window, cx),
                );
                form.child(div().text_sm().child(location.label.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child("Drag to position the pin. Scroll or pinch to zoom."),
                    )
                    .child(
                        div().flex().justify_center().child(
                            div()
                                .id("canvas-map-preview")
                                .debug_selector(|| "canvas-map-preview".into())
                                .track_scroll(&picker.preview)
                                .relative()
                                .cursor(if picker.drag.is_some() {
                                    CursorStyle::ClosedHand
                                } else {
                                    CursorStyle::OpenHand
                                })
                                .w(px((width * scale).min(380.) as f32))
                                .max_w_full()
                                .h(px((height * scale).min(176.) as f32))
                                .flex()
                                .child(surface)
                                .child(preview::input(dialog.bounds, cx)),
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
                                    .child(location.coordinate_text()),
                            )
                            .children(Self::map_zoom_buttons(None, location.zoom, cx)),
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
        mut place: Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let scale = active.viewport.zoom;
        let rect = active.rect_for(node);
        let selected = active.selected.len() == 1 && active.selected.contains(&node.id);
        let id = node.id.clone();
        let interactive = selected && active.map_interactive();
        let pan = active.drag.as_ref().and_then(|drag| drag.map_pan_for(&id));
        if let Some(point) = pan.and_then(|pan| pan.point) {
            place.point = point;
        }
        div()
            .debug_selector({
                let id = id.clone();
                move || format!("canvas-map-{id}")
            })
            .size_full()
            .relative()
            .flex()
            .when(interactive, |card| {
                card.cursor(if pan.is_some() {
                    CursorStyle::ClosedHand
                } else {
                    CursorStyle::OpenHand
                })
            })
            .child(self.pinned_map(
                &format!("node-{id}"),
                &place,
                rect,
                scale,
                !selected,
                (window, cx),
            ))
            .when(interactive && fits_controls(rect, scale), |card| {
                card.child(
                    div()
                        .debug_selector(|| "canvas-map-move".into())
                        .absolute()
                        .top(px(GRIP_INSET))
                        .left(px(GRIP_INSET))
                        .w(px(GRIP_WIDTH))
                        .h(px(CONTROL_HEIGHT))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_sm()
                        .bg(rgb(NAV))
                        .text_size(px(11.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .child("Move card"),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(GRIP_INSET))
                        .right(px(GRIP_INSET))
                        .flex()
                        .rounded_sm()
                        .bg(rgb(NAV))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .children(Self::map_zoom_buttons(Some(&id), place.zoom, cx))
                        .child(
                            Button::new("edit-map")
                                .ghost()
                                .h(px(CONTROL_HEIGHT))
                                .w(px(40.))
                                .p_0()
                                .accessibility_label("Edit map")
                                .child(div().text_size(px(12.)).child("Edit"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.request_map(rect, Some(id.clone()), window, cx)
                                })),
                        ),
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
mod tests;

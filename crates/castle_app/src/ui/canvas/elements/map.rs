//! A map owns only the pins in its node. The shared map owns camera and tiles.
mod pins;

use super::*;
use crate::ui::map::{self, MapView, MarkerSelected, PinEdit};
use gpui::{Entity, Subscription};
use std::{cell::Cell, rc::Rc};

pub(super) struct Map;
impl Widget for Map {
    fn id(&'static self) -> &'static str {
        "castle.map"
    }
    fn spec(&'static self) -> InsertSpec {
        InsertSpec::widget(self.id(), "Map", "map-marker", (480, 320))
    }
    fn initial(&self) -> Value {
        serde_json::json!({"pins":[]})
    }
    fn validate(&self, data: &Value) -> Result<()> {
        pins::validate(data)
    }
    fn matches(&self, data: &Value, query: &str) -> bool {
        pins::list(data).iter().any(|p| {
            p["label"]
                .as_str()
                .is_some_and(|s| s.to_lowercase().contains(query))
        })
    }
    fn preview(&self, data: &Value, zoom: f32) -> Div {
        let pins = pins::list(data);
        let label = if pins.is_empty() {
            "Interact to add a location".to_owned()
        } else {
            let labels = pins
                .iter()
                .take(3)
                .filter_map(|p| p["label"].as_str())
                .collect::<Vec<_>>()
                .join("  ·  ");
            if pins.len() > 3 {
                format!("{labels}  +{}", pins.len() - 3)
            } else {
                labels
            }
        };
        let points = map::preview_positions(&pins::markers(data));
        let dot = px(10. * zoom);
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(rgb(0x161616))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .children((1..8).map(|n| {
                        div()
                            .absolute()
                            .left(gpui::relative(n as f32 / 8.))
                            .h_full()
                            .w(px(zoom))
                            .bg(gpui::rgba(0xffffff0a))
                    }))
                    .children((1..4).map(|n| {
                        div()
                            .absolute()
                            .top(gpui::relative(n as f32 / 4.))
                            .w_full()
                            .h(px(zoom))
                            .bg(gpui::rgba(0xffffff0a))
                    }))
                    .when(points.is_empty(), |pane| {
                        pane.flex().justify_center().items_center().child(glyph(
                            "map-marker",
                            24. * zoom,
                            MUTED,
                        ))
                    })
                    .children(points.into_iter().map(|(x, y)| {
                        div()
                            .absolute()
                            .left(gpui::relative(x))
                            .top(gpui::relative(y))
                            .ml(-dot / 2.)
                            .mt(-dot / 2.)
                            .rounded(dot * 0.25)
                            .size(dot)
                            .bg(rgb(TEXT))
                    })),
            )
            .child(
                div()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .text_size(px(12. * zoom))
                    .text_color(rgb(QUIET))
                    .truncate()
                    .line_height(px(17. * zoom))
                    .child(super::super::CanvasText::new(label, zoom.into())),
            )
    }
    fn mount(
        &'static self,
        node_id: &str,
        data: &Value,
        app: &CastleApp,
        cx: &mut Context<CastleApp>,
    ) -> Box<dyn Instance> {
        let surface = cx.new(|cx| {
            let mut view = MapView::editable(app.launcher.cache_root(), cx);
            view.set_markers(pins::markers(data), cx);
            view
        });
        let id = node_id.to_owned();
        let edits = cx.subscribe(&surface, move |this, _, edit: &PinEdit, cx| {
            let result = this.edit_widget(
                &id,
                |data| match edit {
                    PinEdit::Place(point) => pins::add(data, None, point.lat, point.lon),
                    PinEdit::Move(id, point) => pins::update(data, id, None, point.lat, point.lon),
                },
                cx,
            );
            if let Err(e) = result {
                this.canvas.error = Some(e.to_string());
            }
            cx.notify();
        });
        let selection = cx.subscribe(&surface, |_, _, _: &MarkerSelected, cx| cx.notify());
        Box::new(MapInstance {
            surface,
            list: Default::default(),
            _subscriptions: [edits, selection],
        })
    }
}

struct MapInstance {
    surface: Entity<MapView>,
    list: Rc<Cell<bool>>,
    _subscriptions: [Subscription; 2],
}

impl Instance for MapInstance {
    fn refresh(&self, data: &Value, cx: &mut Context<CastleApp>) {
        self.surface
            .update(cx, |view, cx| view.set_markers(pins::markers(data), cx));
    }
    fn contains(&self, point: Point<Pixels>, cx: &App) -> bool {
        !self.list.get() && self.surface.read(cx).contains(point)
    }
    fn magnify(&self, point: Point<Pixels>, delta: f64, cx: &mut Context<CastleApp>) {
        self.surface
            .update(cx, |map, cx| map.magnify(point, delta, cx));
    }
    #[cfg(all(target_os = "ios", not(test)))]
    fn pan(&self, delta: Point<Pixels>, cx: &mut Context<CastleApp>) {
        self.surface.update(cx, |map, cx| map.pan_by(delta, cx));
    }
    fn cancel(&self, cx: &mut Context<CastleApp>) -> bool {
        self.list.replace(false) || self.surface.update(cx, |map, cx| map.cancel_edit(cx))
    }

    fn render(&self, node: &CanvasNode, cx: &mut Context<CastleApp>) -> Div {
        let pins = pins::list(node.element().unwrap().unwrap().data);
        let list = self.list.clone();
        let surface = self.surface.clone();
        let placing = surface.read(cx).placing();
        let selected = surface
            .read(cx)
            .selected()
            .and_then(|id| pins.iter().find(|p| p["id"] == id));
        let body = if list.get() {
            self.locations(node, pins, cx)
        } else {
            div()
                .relative()
                .flex()
                .flex_1()
                .min_h_0()
                .max_w(px(2048.))
                .max_h(px(2048.))
                .child(surface.clone())
                .when_some(selected, |area, pin| {
                    let pin = pin.clone();
                    area.child(
                        div()
                            .absolute()
                            .top_2()
                            .left(px(62.))
                            .right_2()
                            .flex()
                            .justify_end()
                            .child(
                                div()
                                    .rounded(px(6.))
                                    .bg(rgb(RAISED))
                                    .max_w_full()
                                    .overflow_hidden()
                                    .child(
                                        action(
                                            "edit-selected-pin",
                                            pin["label"]
                                                .as_str()
                                                .unwrap()
                                                .chars()
                                                .take(30)
                                                .collect::<String>(),
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                edit_form(this, Some(&pin), window, cx)
                                            }),
                                        ),
                                    ),
                            ),
                    )
                })
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(body)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_1()
                    .py_1()
                    .bg(rgb(RAISED))
                    .child(
                        action("map-place", if placing { "Cancel pin" } else { "Drop pin" })
                            .on_click(cx.listener({
                                let list = list.clone();
                                move |_, _, _, cx| {
                                    list.set(false);
                                    surface.update(cx, |map, cx| map.toggle_placement(cx));
                                    cx.notify();
                                }
                            })),
                    )
                    .child(action("map-enter", "Coordinates").on_click(
                        cx.listener(move |this, _, window, cx| edit_form(this, None, window, cx)),
                    ))
                    .child(
                        action(
                            "map-list",
                            if list.get() {
                                "Map".to_owned()
                            } else {
                                format!("Pins ({})", pins.len())
                            },
                        )
                        .on_click(cx.listener(move |_, _, _, cx| {
                            list.set(!list.get());
                            cx.notify();
                        })),
                    ),
            )
    }
}

impl MapInstance {
    fn locations(&self, node: &CanvasNode, pins: &[Value], cx: &mut Context<CastleApp>) -> Div {
        div().flex_1().min_h_0().child(
            div()
                .id("map-location-list")
                .occlude()
                .size_full()
                .overflow_y_scroll()
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .text_size(px(12.5))
                        .text_color(rgb(MUTED))
                        .child("Exact coordinates are saved in this canvas."),
                )
                .when(pins.is_empty(), |list| {
                    list.child(
                        div()
                            .p_3()
                            .text_size(px(UI_SIZE))
                            .text_color(rgb(MUTED))
                            .child("Drop a pin or enter coordinates."),
                    )
                })
                .children(pins.iter().enumerate().map(|(i, pin)| {
                    let pin = pin.clone();
                    let id = pin["id"].as_str().unwrap().to_owned();
                    let title = pin["label"].as_str().unwrap().to_owned();
                    let node_id = node.id.clone();
                    let surface = self.surface.clone();
                    let list = self.list.clone();
                    let focus_id = id.clone();
                    div()
                        .flex()
                        .items_center()
                        .px_2()
                        .py(px(6.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(UI_SIZE))
                                .overflow_hidden()
                                .child(div().truncate().child(title.clone()))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(rgb(MUTED))
                                        .truncate()
                                        .child(format!(
                                            "{}, {}",
                                            pin["latitude"], pin["longitude"]
                                        )),
                                ),
                        )
                        .child(
                            action(("focus-pin", i), "Focus")
                                .accessibility_label(format!("Focus {title}"))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    list.set(false);
                                    surface.update(cx, |map, cx| map.focus_marker(&focus_id, cx));
                                    cx.notify();
                                })),
                        )
                        .child(
                            action(("edit-pin", i), "Edit")
                                .accessibility_label(format!("Edit {title}"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    edit_form(this, Some(&pin), window, cx)
                                })),
                        )
                        .child(
                            action(("remove-pin", i), "Remove")
                                .accessibility_label(format!("Remove {title}"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Err(e) = this.edit_widget(
                                        &node_id,
                                        |data| pins::remove(data, &id),
                                        cx,
                                    ) {
                                        this.canvas.error = Some(e.to_string());
                                        cx.notify();
                                    }
                                })),
                        )
                })),
        )
    }
}

fn edit_form(
    app: &mut CastleApp,
    pin: Option<&Value>,
    window: &mut Window,
    cx: &mut Context<CastleApp>,
) {
    let id = pin.and_then(|p| p["id"].as_str()).map(str::to_owned);
    let initial = |name: &str| pin.map(|p| p[name].to_string()).unwrap_or_default();
    app.widget_form(
        if id.is_some() {
            "Edit location"
        } else {
            "Add location"
        },
        [
            (
                "Label",
                pin.and_then(|p| p["label"].as_str())
                    .unwrap_or_default()
                    .into(),
            ),
            ("Latitude", initial("latitude")),
            ("Longitude", initial("longitude")),
        ],
        Box::new(move |data, fields| {
            let lat = fields[1].parse().context("Enter a decimal latitude")?;
            let lon = fields[2].parse().context("Enter a decimal longitude")?;
            match &id {
                Some(id) => pins::update(data, id, Some(&fields[0]), lat, lon),
                None => pins::add(data, Some(&fields[0]), lat, lon),
            }
        }),
        window,
        cx,
    );
}

use castle_runtime::CanvasEdge;
use gpui::{Context, Div, SharedString, div, prelude::*, px, rgb};

use super::{CastleApp, FieldInput, OpenCanvas, canvas_button};
use crate::{
    theme::*,
    ui::text_input::{TextInput, TextInputKind},
};

const SWATCH: f32 = 24.;
pub(super) const PALETTE_WIDTH: f32 = SWATCH * 7. + 6. + 8. + 1.;

impl CastleApp {
    pub(super) fn select_canvas_edge(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if active.selected_edge.as_deref() == Some(id) {
            return;
        }
        if active.has_draft(cx) {
            self.canvas.error =
                Some("Apply or revert the current field before changing selection.".into());
            cx.notify();
            return;
        }
        let Some(edge) = active.document.data.edges.iter().find(|edge| edge.id == id) else {
            return;
        };
        let label = edge
            .properties
            .get("label")
            .and_then(|label| label.as_str())
            .unwrap_or_default()
            .to_owned();
        let input = cx.new(|cx| {
            let mut input = TextInput::new(
                cx,
                TextInputKind::FormField("canvas-edge-label"),
                "Connector label",
            );
            input.set_text(label, cx);
            input
        });
        cx.observe(&input, |_, _, cx| cx.notify()).detach();
        active.details_open = false;
        active.inline_text = false;
        active.live = None;
        active.selected.clear();
        active.selected_edge = Some(id.to_owned());
        active.value = Some(FieldInput::Plain(input));
        active.connection = Default::default();
        cx.notify();
    }

    pub(super) fn apply_edge_label(
        &mut self,
        input: Option<String>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(label) = input else { return false };
        let property = (!label.trim().is_empty()).then_some(label.as_str());
        self.set_edge_property("label", property, cx);
        if property.is_none()
            && let Some(input) = self
                .canvas
                .active
                .as_ref()
                .and_then(|active| active.value.as_ref())
        {
            input.set_text("", cx);
        }
        true
    }

    fn set_edge_property(
        &mut self,
        key: &'static str,
        value: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(id) = active.selected_edge.as_ref() else {
            return;
        };
        let Some(index) = active
            .document
            .data
            .edges
            .iter()
            .position(|edge| &edge.id == id)
        else {
            return;
        };
        let current = active.document.data.edges[index]
            .properties
            .get(key)
            .and_then(|value| value.as_str());
        if current == value {
            return;
        }
        active.remember();
        let properties = &mut active.document.data.edges[index].properties;
        if let Some(value) = value {
            properties.insert(key.to_owned(), value.into());
        } else {
            properties.remove(key);
        }
        self.canvas.error = None;
        self.change_canvas(cx);
    }

    fn set_canvas_color(&mut self, color: Option<&'static str>, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if active.selected_edge.is_some() {
            self.set_edge_property("color", color, cx);
            return;
        }
        if !active
            .document
            .data
            .nodes
            .iter()
            .any(|n| active.selected.contains(&n.id) && n.text("color") != color)
        {
            return;
        }
        active.remember();
        for node in &mut active.document.data.nodes {
            if active.selected.contains(&node.id) {
                if let Some(color) = color {
                    node.set_text("color", color);
                } else {
                    node.properties.remove("color");
                }
            }
        }
        self.change_canvas(cx);
    }

    pub(super) fn delete_canvas_edge(&mut self, cx: &mut Context<Self>) {
        // A relation's arrow goes with the relation, once the library drops it.
        if let Some(id) = self
            .canvas
            .active
            .as_ref()
            .and_then(|active| active.selected_edge.clone())
            && self.remove_edge_relation(&id, cx)
        {
            return;
        }
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(id) = active.selected_edge.take() else {
            return;
        };
        active.remember();
        active.value = None;
        active.document.data.edges.retain(|edge| edge.id != id);
        self.change_canvas(cx);
    }

    pub(super) fn canvas_color_controls(
        &self,
        selected: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .gap(px(1.))
            .px(px(4.))
            .items_center()
            .border_r_1()
            .border_color(rgb(LINE))
            .children(
                [
                    (None, "Default"),
                    (Some("1"), "Red"),
                    (Some("2"), "Orange"),
                    (Some("3"), "Yellow"),
                    (Some("4"), "Green"),
                    (Some("5"), "Blue"),
                    (Some("6"), "Purple"),
                ]
                .map(|(color, label)| {
                    super::view::control(label, label, false, SWATCH)
                        .child(
                            div()
                                .size(px(16.))
                                .rounded_full()
                                .border(px(if color == selected { 2. } else { 1. }))
                                .border_color(rgb(if color == selected { TEXT } else { MUTED }))
                                .bg(rgb(canvas_color(color, NAV))),
                        )
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.set_canvas_color(color, cx)),
                        )
                }),
            )
    }

    /// The titles of the tasks an arrow joins, when it joins two.
    pub(super) fn edge_titles(
        &self,
        active: &OpenCanvas,
        edge: &CanvasEdge,
    ) -> Option<(String, String)> {
        let library = self.library_state.snapshot()?;
        let title = |id: &str| {
            let nodes = &active.document.data.nodes;
            let node = nodes.iter().find(|node| node.id == id)?;
            super::task_cards::task_for_node(library, node).map(|task| task.title.clone())
        };
        Some((title(&edge.from_node)?, title(&edge.to_node)?))
    }

    pub(super) fn render_edge_inspector(
        &self,
        active: &OpenCanvas,
        edge: &CanvasEdge,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let property = |key| edge.properties.get(key).and_then(|value| value.as_str());
        let relation = super::task_relations::EdgeRelation::of(edge);
        let described = relation
            .zip(self.edge_titles(active, edge))
            .map(|(relation, (from, to))| relation.describe(&from, &to));
        let sides = [
            (None, "Auto"),
            (Some("top"), "Top"),
            (Some("right"), "Right"),
            (Some("bottom"), "Bottom"),
            (Some("left"), "Left"),
        ];
        let ends = [(Some("none"), "None"), (Some("arrow"), "Arrow")];
        div()
            .id("canvas-edge-inspector")
            .w(px(235.))
            .flex_none()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .overflow_y_scroll()
            .p_3()
            .bg(rgb(NAV))
            .border_l_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(if described.is_some() {
                        "Task relation"
                    } else {
                        "Connector"
                    }),
            )
            .when_some(described.clone(), |pane, described| {
                pane.child(
                    div()
                        .text_sm()
                        .text_color(rgb(TEXT_SECONDARY))
                        .child(described),
                )
            })
            .when_some(active.value.as_ref(), |pane, input| {
                pane.child(input.clone())
            })
            .child(div().flex().gap_2().child(
                canvas_button("apply-canvas-edge-label", "Apply label", true).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.apply_canvas_value(cx);
                    }),
                ),
            ))
            .when(active.has_draft(cx), |pane| {
                pane.child(
                    canvas_button("revert-canvas-edge-label", "Revert label", false)
                        .on_click(cx.listener(|this, _, _, cx| this.revert_canvas_field(cx))),
                )
            })
            .child(self.render_edge_choices(
                "From side",
                "fromSide",
                property("fromSide"),
                &sides,
                cx,
            ))
            .child(self.render_edge_choices("To side", "toSide", property("toSide"), &sides, cx))
            .child(self.render_edge_choices(
                "Start cap",
                "fromEnd",
                property("fromEnd").or(Some("none")),
                &ends,
                cx,
            ))
            .child(self.render_edge_choices(
                "End cap",
                "toEnd",
                property("toEnd").or(Some("arrow")),
                &ends,
                cx,
            ))
            .when(relation.is_none(), |pane| {
                pane.child(self.canvas_color_controls(property("color"), cx))
            })
            .child(
                canvas_button(
                    "delete-canvas-edge",
                    if described.is_some() {
                        "Remove relation"
                    } else {
                        "Delete connector"
                    },
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| this.delete_canvas_edge(cx))),
            )
    }

    fn render_edge_choices(
        &self,
        label: &'static str,
        property: &'static str,
        current: Option<&str>,
        choices: &[(Option<&'static str>, &'static str)],
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_xs().text_color(rgb(MUTED)).child(label))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .children(choices.iter().copied().map(|(value, label)| {
                        canvas_button(
                            SharedString::from(format!("canvas-edge-{property}-{label}")),
                            label,
                            current == value,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_edge_property(property, value, cx)
                        }))
                    })),
            )
    }
}

pub(super) fn canvas_color(value: Option<&str>, fallback: u32) -> u32 {
    match value {
        Some("1") => 0xe06c75,
        Some("2") => 0xd89448,
        Some("3") => 0xd9bd54,
        Some("4") => 0x66ad79,
        Some("5") => 0x56a9c7,
        Some("6") => 0x9578e5,
        Some(hex) => hex
            .strip_prefix('#')
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .unwrap_or(fallback),
        None => fallback,
    }
}

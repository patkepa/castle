use castle_runtime::CanvasEdge;
use gpui::{BoxShadow, Context, Div, SharedString, Stateful, div, prelude::*, px, rgb};

use super::{CastleApp, FieldInput, OpenCanvas, canvas_button};
use crate::{
    theme::*,
    ui::{
        ink::swatch,
        panel::{PANEL_INSET, section_heading},
        text_input::{TextInput, TextInputKind},
    },
};

const SWATCH: f32 = 24.;
pub(super) const PALETTE_WIDTH: f32 = SWATCH * 7. + 6. + 8.;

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
                    let chosen = color == selected;
                    super::view::control(label, label, false, SWATCH)
                        .child(swatch(canvas_color(color, RAISED)).when(chosen, |block| {
                            // A second block around the one in use.
                            block.shadow(vec![
                                BoxShadow::new(px(0.), px(0.), rgb(TEXT).into())
                                    .spread_radius(px(3.5)),
                                BoxShadow::new(px(0.), px(0.), rgb(RAISED).into())
                                    .spread_radius(px(2.)),
                            ])
                        }))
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
    ) -> Stateful<Div> {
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
        self.canvas_details(
            "canvas-edge-inspector",
            if described.is_some() {
                "Task relation"
            } else {
                "Connection"
            },
        )
        .children(described.clone().map(|text| div().text_color(rgb(QUIET)).child(text)))
        .when_some(active.value.as_ref(), |pane, input| {
            pane.child(input.clone())
        })
        .child(
            div()
                .flex()
                .gap(px(6.))
                .child(
                    canvas_button("apply-canvas-edge-label", "Apply label", true).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.apply_canvas_value(cx);
                        }),
                    ),
                )
                .when(active.has_draft(cx), |row| {
                    row.child(
                        canvas_button("revert-canvas-edge-label", "Revert label", false)
                            .on_click(cx.listener(|this, _, _, cx| this.revert_canvas_field(cx))),
                    )
                }),
        )
        .child(self.render_edge_choices(
            "From side",
            "fromSide",
            property("fromSide"),
            &sides,
            cx,
        ))
        .child(self.render_edge_choices("To side", "toSide", property("toSide"), &sides, cx))
        .child(self.render_edge_choices(
            "Start",
            "fromEnd",
            property("fromEnd").or(Some("none")),
            &ends,
            cx,
        ))
        .child(self.render_edge_choices(
            "End",
            "toEnd",
            property("toEnd").or(Some("arrow")),
            &ends,
            cx,
        ))
        .when(relation.is_none(), |pane| {
            pane.child(self.color_section(property("color"), cx))
        })
        .child(
            div().flex().ml(px(-11.)).mt(px(14.)).child(
                canvas_button(
                    "delete-canvas-edge",
                    if described.is_some() {
                        "Remove relation"
                    } else {
                        "Delete connection"
                    },
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| this.delete_canvas_edge(cx))),
            ),
        )
    }

    /// What can be changed about a card or line, for the stone beside the board.
    pub(super) fn canvas_details(&self, id: &'static str, title: &str) -> Stateful<Div> {
        div()
            .id(id)
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .px(px(PANEL_INSET))
            .py(px(18.))
            .gap(px(12.))
            .child(
                div()
                    .font_family(HEAD_FONT)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_size(px(16.))
                    .line_height(px(22.))
                    .text_color(rgb(TEXT))
                    .child(title.to_owned()),
            )
    }

    pub(super) fn color_section(&self, selected: Option<&str>, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .child(section_heading("Color").mt(px(6.)))
            // The blocks start where the words do.
            .child(self.canvas_color_controls(selected, cx).ml(px(-8.)))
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
            .child(section_heading(label).mt(px(6.)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .ml(px(-10.))
                    .gap(px(2.))
                    .children(choices.iter().copied().map(|(value, label)| {
                        canvas_button(
                            SharedString::from(format!("canvas-edge-{property}-{label}")),
                            label,
                            current == value,
                        )
                        .px(px(10.))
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

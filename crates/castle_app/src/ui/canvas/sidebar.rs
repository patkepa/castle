use gpui::{Context, Div, SharedString, div, prelude::*};
use gpui_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
};

use super::*;
use crate::ui::{
    icons::icon,
    sidebar::{sidebar_label, sidebar_message},
};

impl CastleApp {
    pub(in crate::ui) fn canvas_sidebar_actions(&self, cx: &mut Context<Self>) -> Div {
        let create = self.sidebar_row(
            "canvas-new",
            Some(icon("plus", 14, MUTED).into_any_element()),
            "New canvas",
            false,
        );
        div().child(
            self.first_sidebar_row(create, true, false)
                .debug_selector(|| "canvas-new".into())
                .on_click(cx.listener(|this, _, window, cx| this.begin_new_canvas(window, cx)))
                .map(|row| self.lift_row(row)),
        )
    }

    pub(in crate::ui) fn canvas_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let open = self
            .canvas
            .active
            .as_ref()
            .map(|active| active.document.file.relative_path.as_str());
        div()
            .child(
                sidebar_label("Canvases").child(
                    Button::new("canvas-refresh")
                        .ghost()
                        .xsmall()
                        .accessibility_label("Refresh canvases")
                        .tooltip("Refresh canvases")
                        .child(icon("refresh", 12, MUTED))
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_canvas_catalog(cx))),
                ),
            )
            .when(self.canvas.files.is_empty(), |list| {
                list.child(sidebar_message(if self.canvas.loading {
                    "Reading your canvases…"
                } else {
                    "No canvases in this project"
                }))
            })
            .children(self.canvas.files.iter().map(|file| {
                let path = file.relative_path.clone();
                let label = board_title(&file.name);
                let selected = open == Some(path.as_str());
                self.sidebar_row(
                    SharedString::from(format!("canvas-board-{path}")),
                    None,
                    label,
                    selected,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    // Reopening the shown canvas would drop its undo history.
                    if !selected {
                        this.open_canvas(path.clone(), cx);
                    }
                }))
                .map(|row| self.lift_row(row))
            }))
    }
}

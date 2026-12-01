use super::PlacementTool;
use super::{CastleApp, OpenCanvas, canvas_button, canvas_file_name};
use crate::{
    theme::*,
    ui::{actions::*, icons::icon},
};
use castle_runtime::{AppSnapshot, CanvasNodeKind};
use gpui::{Context, Div, FontWeight, SharedString, div, prelude::*, px, rgb};
impl CastleApp {
    pub(in crate::ui) fn render_canvas(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .key_context("CastleCanvas")
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let Some(active) = &this.canvas.active else {
                    return;
                };
                if this.canvas.creating
                    || active.card_dialog.is_some()
                    || active.value.as_ref().is_some_and(|input| {
                        gpui::Focusable::focus_handle(input, cx).is_focused(window)
                    })
                    || event.keystroke.modifiers.modified()
                {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "v" => this.choose_canvas_tool(None, cx),
                    "t" => {
                        this.choose_canvas_tool(Some(PlacementTool::Card(CanvasNodeKind::Text)), cx)
                    }
                    "l" => {
                        this.choose_canvas_tool(Some(PlacementTool::Card(CanvasNodeKind::Link)), cx)
                    }
                    "f" => {
                        this.choose_canvas_tool(Some(PlacementTool::Card(CanvasNodeKind::File)), cx)
                    }
                    "m" => this.toggle_canvas_media_placement(cx),
                    "space" => {
                        if let Some(active) = &mut this.canvas.active {
                            active.space_pan = true;
                        }
                        cx.notify();
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .on_key_up(cx.listener(|this, event: &gpui::KeyUpEvent, _, cx| {
                if event.keystroke.key == "space"
                    && let Some(active) = &mut this.canvas.active
                {
                    active.space_pan = false;
                    cx.notify();
                }
            }))
            .on_action(
                cx.listener(|this, _: &CanvasSelectAll, _, cx| this.select_all_canvas_nodes(cx)),
            )
            .on_action(
                cx.listener(|this, _: &CanvasDuplicate, _, cx| this.duplicate_canvas_selection(cx)),
            )
            .on_action(
                cx.listener(|this, _: &CanvasDelete, _, cx| this.delete_canvas_selection(cx)),
            )
            .on_action(cx.listener(|this, _: &CanvasFitAll, _, cx| this.fit_canvas(false, cx)))
            .on_action(cx.listener(|this, _: &CanvasFitSelection, _, cx| this.fit_canvas(true, cx)))
            .on_action(
                cx.listener(|this, _: &CanvasUndo, _, cx| this.canvas_history_step(false, cx)),
            )
            .on_action(
                cx.listener(|this, _: &CanvasRedo, _, cx| this.canvas_history_step(true, cx)),
            )
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.render_canvas_library(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .when_some(self.canvas.error.as_ref(), |canvas, error| {
                        canvas.child(
                            div()
                                .p_3()
                                .text_sm()
                                .text_color(rgb(DANGER))
                                .border_b_1()
                                .border_color(rgb(LINE))
                                .child(error.clone()),
                        )
                    })
                    .when(self.canvas.creating, |canvas| {
                        canvas.child(self.render_create_canvas(cx))
                    })
                    .when(self.canvas.opening, |canvas| {
                        canvas.child(div().p_3().text_sm().child("Opening canvas…"))
                    })
                    .when_some(
                        self.canvas.active.as_ref().filter(|_| !self.canvas.opening),
                        |canvas, active| canvas.child(self.render_open_canvas(library, active, cx)),
                    )
                    .when(
                        self.canvas.active.is_none()
                            && !self.canvas.opening
                            && !self.canvas.creating,
                        |canvas| {
                            canvas.child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(rgb(MUTED))
                                    .child("Open a library canvas or create one."),
                            )
                        },
                    ),
            )
    }

    fn render_canvas_library(&self, cx: &mut Context<Self>) -> Div {
        let path = self
            .canvas
            .active
            .as_ref()
            .filter(|active| active.local_path.is_none())
            .map(|active| active.document.file.relative_path.as_str());
        div()
            .w(px(208.))
            .min_h_0()
            .flex_none()
            .flex()
            .flex_col()
            .bg(rgb(NAV))
            .border_r_1()
            .border_color(rgb(LINE))
            .p_3()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Canvases"))
                    .child(
                        canvas_button("refresh-canvases", "Refresh", false).on_click(
                            cx.listener(|this, _, _, cx| this.refresh_canvas_catalog(cx)),
                        ),
                    ),
            )
            .child(
                canvas_button("new-canvas", "New canvas", true)
                    .on_click(cx.listener(|this, _, window, cx| this.begin_new_canvas(window, cx))),
            )
            .child(
                canvas_button("open-local-canvas", "Open local .canvas", false)
                    .on_click(cx.listener(|this, _, _, cx| this.pick_local_canvas(cx))),
            )
            .child(
                div()
                    .id("managed-canvases")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when(self.canvas.loading, |list| {
                        list.child(
                            div()
                                .py_2()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .child("Reading your canvases…"),
                        )
                    })
                    .children(self.canvas.files.iter().map(|file| {
                        let relative = file.relative_path.clone();
                        let title = file
                            .name
                            .rsplit_once('.')
                            .map_or(file.name.as_str(), |(name, _)| name)
                            .replace('_', " ");
                        canvas_button(
                            SharedString::from(format!("managed-canvas-{}", file.relative_path)),
                            title,
                            Some(file.relative_path.as_str()) == path,
                        )
                        .flex_col()
                        .items_start()
                        .my_1()
                        .truncate()
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .truncate()
                                .child(file.relative_path.clone()),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_managed_canvas(relative.clone(), false, cx)
                        }))
                    })),
            )
    }

    fn render_create_canvas(&self, cx: &mut Context<Self>) -> Div {
        let name = canvas_file_name(self.canvas.name.read(cx).text());
        div()
            .p_4()
            .gap_2()
            .flex()
            .flex_wrap()
            .items_center()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(self.canvas.name.clone())
            .child(div().text_xs().text_color(rgb(MUTED)).child(name))
            .child(
                canvas_button("confirm-create-canvas", "Create canvas", true)
                    .on_click(cx.listener(|this, _, _, cx| this.save_canvas_action(cx))),
            )
            .child(
                canvas_button("cancel-create-canvas", "Cancel", false).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.cancel_canvas_action(window, cx);
                    },
                )),
            )
    }

    fn render_open_canvas(
        &self,
        library: &AppSnapshot,
        active: &OpenCanvas,
        cx: &mut Context<Self>,
    ) -> Div {
        let status = if self.canvas.importing {
            "Importing media…"
        } else if active.saving {
            "Saving…"
        } else if active.dirty(cx) {
            "Unsaved changes"
        } else {
            "Saved"
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                div()
                    .px_4()
                    .py_2()
                    .gap_2()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(active.document.file.name.clone()),
                    )
                    .child(div().text_xs().text_color(rgb(MUTED)).child(status))
                    .child(div().flex_1())
                    .when(!active.undo.is_empty(), |bar| {
                        bar.child(canvas_button("canvas-undo", "Undo", false).on_click(
                            cx.listener(|this, _, _, cx| this.canvas_history_step(false, cx)),
                        ))
                    })
                    .when(!active.redo.is_empty(), |bar| {
                        bar.child(canvas_button("canvas-redo", "Redo", false).on_click(
                            cx.listener(|this, _, _, cx| this.canvas_history_step(true, cx)),
                        ))
                    })
                    .when(active.local_path.is_none(), |bar| {
                        bar.child(
                            canvas_button("canvas-import", "Import media…", false).on_click(
                                cx.listener(|this, _, _, cx| this.pick_canvas_media(None, cx)),
                            ),
                        )
                        .child(
                            canvas_button("canvas-save", "Save", false).on_click(
                                cx.listener(|this, _, _, cx| this.save_canvas_action(cx)),
                            ),
                        )
                    })
                    .child(
                        canvas_button(
                            "canvas-export",
                            if active.local_path.is_some() {
                                "Export…"
                            } else {
                                "Export copy…"
                            },
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.export_canvas(cx))),
                    )
                    .when(
                        active.dirty(cx) && !active.saving && !self.canvas.importing,
                        |bar| {
                            bar.child(
                                canvas_button("canvas-discard", "Discard changes…", false)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(active) = &mut this.canvas.active {
                                            active.autosave = None;
                                        }
                                        this.canvas.confirm_reload = true;
                                        cx.notify();
                                    })),
                            )
                        },
                    ),
            )
            .when_some(active.card_dialog.as_ref(), |canvas, dialog| {
                canvas.child(self.render_card_dialog(dialog, library, cx))
            })
            .when(self.canvas.confirm_reload, |canvas| {
                canvas.child(
                    div()
                        .px_4()
                        .py_2()
                        .flex()
                        .items_center()
                        .gap_3()
                        .bg(rgb(PANEL))
                        .child("Discard unsaved changes and reopen the saved file?")
                        .child(
                            canvas_button("canvas-confirm-reload", "Discard and reopen", true)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.reload_current_canvas(cx);
                                })),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .child(self.render_canvas_surface(library, active, cx))
                            .when(active.tool.is_some(), |stage| {
                                stage.child(
                                    div()
                                        .px_3()
                                        .py_1()
                                        .text_xs()
                                        .text_color(rgb(MUTED))
                                        .child("Click to place or drag to size. Esc to cancel."),
                                )
                            })
                            .child(self.render_canvas_tools(active, cx)),
                    )
                    .when(active.selected.len() > 1, |row| {
                        row.child(self.render_selection_controls(active, cx))
                    })
                    .when_some(active.selected_node(), |row, node| {
                        row.child(self.render_canvas_inspector(library, active, node, cx))
                    })
                    .when_some(active.selected_edge(), |row, edge| {
                        row.child(self.render_edge_inspector(active, edge, cx))
                    }),
            )
    }
}

impl CastleApp {
    fn render_canvas_tools(&self, active: &OpenCanvas, cx: &mut Context<Self>) -> Div {
        let tools = [
            ("Select", "V", None),
            ("Text", "T", Some(PlacementTool::Card(CanvasNodeKind::Text))),
            ("File", "F", Some(PlacementTool::Card(CanvasNodeKind::File))),
            ("Media", "M", Some(PlacementTool::Media)),
            ("Link", "L", Some(PlacementTool::Card(CanvasNodeKind::Link))),
            (
                "Group",
                "",
                Some(PlacementTool::Card(CanvasNodeKind::Group)),
            ),
        ];
        div()
            .p_2()
            .flex()
            .flex_wrap()
            .gap_1()
            .items_center()
            .border_t_1()
            .border_color(rgb(LINE))
            .children(
                tools
                    .into_iter()
                    .filter(|(_, _, tool)| {
                        *tool != Some(PlacementTool::Media) || active.local_path.is_none()
                    })
                    .map(|(label, key, tool)| {
                        canvas_button(label, label, active.tool == tool)
                            .when(!key.is_empty(), |button| {
                                button
                                    .child(div().ml_1().text_xs().text_color(rgb(MUTED)).child(key))
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if tool == Some(PlacementTool::Media) {
                                    this.toggle_canvas_media_placement(cx);
                                } else {
                                    this.choose_canvas_tool(tool, cx);
                                }
                                if let Some(active) = &this.canvas.active {
                                    active.focus.focus(window, cx);
                                }
                            }))
                    }),
            )
            .child(div().flex_1())
            .children(
                [
                    ("minus", Some(0.85)),
                    ("canvas-zoom", None),
                    ("plus", Some(1.15)),
                ]
                .map(|(id, factor)| {
                    let label = if factor.is_some() {
                        icon(id, 16, TEXT_SECONDARY).into_any_element()
                    } else {
                        div()
                            .child(format!("{:.0}%", active.viewport.zoom * 100.))
                            .into_any_element()
                    };
                    canvas_button(id, label, false).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(active) = &mut this.canvas.active {
                            active
                                .zoom_canvas(None, factor.map_or(1., |f| active.viewport.zoom * f));
                            cx.notify();
                        }
                    }))
                }),
            )
            .child(
                canvas_button("canvas-fit", "Fit", false)
                    .on_click(cx.listener(|this, _, _, cx| this.fit_canvas(false, cx))),
            )
    }
}

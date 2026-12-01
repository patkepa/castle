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
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let width = f32::from(window.viewport_size().width);
        let compact = width <= 760.;
        div()
            .relative()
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
            .when(compact, |page| page.flex_col())
            .child(self.render_canvas_library(width, cx))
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
                    .when(self.canvas.opening, |canvas| {
                        canvas.child(div().p_3().text_sm().child("Opening canvas…"))
                    })
                    .when_some(
                        self.canvas.active.as_ref().filter(|_| !self.canvas.opening),
                        |canvas, active| {
                            canvas.child(self.render_open_canvas(library, active, window, cx))
                        },
                    )
                    .when(
                        self.canvas.active.is_none()
                            && !self.canvas.opening
                            && !self.canvas.creating,
                        |canvas| canvas.child(self.canvas_welcome(cx)),
                    ),
            )
            .when(self.canvas.creating, |page| {
                page.child(self.canvas_dialog(self.render_create_canvas(cx), cx))
            })
            .when_some(
                self.canvas
                    .active
                    .as_ref()
                    .and_then(|a| a.card_dialog.as_ref()),
                |page, dialog| {
                    page.child(self.canvas_dialog(self.render_card_dialog(dialog, library, cx), cx))
                },
            )
    }

    fn canvas_welcome(&self, cx: &mut Context<Self>) -> Div {
        let loading = self.canvas.loading;
        let mark = div()
            .size(px(64.))
            .flex()
            .items_center()
            .justify_center()
            .border_1()
            .border_color(rgb(ACCENT))
            .bg(rgb(NAV))
            .child(icon(
                if loading { "refresh" } else { "grid-view" },
                28,
                ACCENT_HOVER,
            ));
        let actions = div()
            .flex()
            .gap_2()
            .child(
                canvas_button("welcome-create", "Create canvas", true)
                    .on_click(cx.listener(|this, _, w, cx| this.begin_new_canvas(w, cx))),
            )
            .child(
                canvas_button("welcome-open", "Open .canvas", false)
                    .on_click(cx.listener(|this, _, _, cx| this.pick_local_canvas(cx))),
            );
        let heading = if loading {
            "Reading your canvases…"
        } else {
            "Map ideas in open space"
        };
        let description = "Create text, note, link, and group cards, then connect them in the open JSON Canvas format used by Obsidian.";
        div()
            .relative()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .flex_col()
            .gap_3()
            .child(super::surface::canvas_grid(24., 0., 0.))
            .child(mark)
            .child(
                div()
                    .text_size(px(23.))
                    .text_color(rgb(TEXT))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(heading),
            )
            .child(
                div()
                    .max_w(px(460.))
                    .text_center()
                    .text_color(rgb(MUTED))
                    .text_size(px(11.))
                    .child(description),
            )
            .when(!loading, |welcome| welcome.child(actions))
    }

    fn render_canvas_library(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let path = self
            .canvas
            .active
            .as_ref()
            .filter(|active| active.local_path.is_none())
            .map(|active| active.document.file.relative_path.as_str());
        let now = chrono::Utc::now();
        let compact = width <= 760.;
        let create = canvas_button("new-canvas", icon("plus", 16, TEXT), true)
            .h(px(38.))
            .justify_center()
            .gap_2()
            .rounded_none()
            .border_1()
            .border_color(rgb(0x304e71))
            .bg(rgb(0x101720))
            .text_size(px(11.))
            .text_color(rgb(TEXT))
            .font_weight(FontWeight::SEMIBOLD)
            .child("New canvas")
            .on_click(cx.listener(|this, _, window, cx| this.begin_new_canvas(window, cx)));
        let mut open = Some(
            canvas_button(
                "open-local-canvas",
                icon("folder-open", 16, TEXT_SECONDARY),
                false,
            )
            .h(px(38.))
            .justify_center()
            .gap_2()
            .bg(rgb(NAV))
            .border_t_1()
            .border_color(rgb(LINE))
            .text_size(px(10.))
            .child("Open local .canvas")
            .on_click(cx.listener(|this, _, _, cx| this.pick_local_canvas(cx))),
        );
        div()
            .w(px(if width <= 1000. { 176. } else { 232. }))
            .flex_none()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(rgb(NAV))
            .border_r_1()
            .border_color(rgb(LINE))
            .px(px(10.))
            .pt(px(12.))
            .pb(px(10.))
            .when(compact, |panel| {
                panel.flex_row().w_full().h(px(92.)).p(px(7.)).gap_2()
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .when(compact, |col| col.w(px(125.)).gap_1())
                    .child(create)
                    .when_some(if compact { open.take() } else { None }, |col, button| {
                        col.child(button)
                    }),
            )
            .when(!compact, |panel| {
                panel.child(
                    div()
                        .h(px(40.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_2()
                        .text_size(px(9.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(MUTED))
                        .child("CANVASES")
                        .child(
                            icon_button(
                                "refresh-canvases",
                                "refresh",
                                "Refresh canvases",
                                false,
                                30.,
                            )
                            .on_click(
                                cx.listener(|this, _, _, cx| this.refresh_canvas_catalog(cx)),
                            ),
                        ),
                )
            })
            .child(
                div()
                    .id("managed-canvases")
                    .flex_1()
                    .min_h_0()
                    .when(!compact, |list| list.overflow_y_scroll())
                    .when(compact, |list| {
                        list.flex().gap_1().min_w_0().overflow_x_scroll()
                    })
                    .when(self.canvas.files.is_empty(), |list| {
                        list.child(div().p_2().text_size(px(10.)).text_color(rgb(MUTED)).child(
                            if self.canvas.loading {
                                "Reading your canvases…"
                            } else {
                                "Create the first .canvas file in this library."
                            },
                        ))
                    })
                    .children(self.canvas.files.iter().map(|file| {
                        let relative = file.relative_path.clone();
                        let selected = Some(relative.as_str()) == path;
                        let age = now - file.modified_at;
                        let date = if age.num_minutes() < 1 {
                            "Just now".into()
                        } else if age.num_hours() < 1 {
                            format!("{}m ago", age.num_minutes())
                        } else if age.num_days() < 1 {
                            format!("{}h ago", age.num_hours())
                        } else {
                            file.modified_at.format("%b %-d").to_string()
                        };
                        let location = relative.rsplit_once('/').map_or_else(
                            || date.clone(),
                            |(folder, _)| format!("{} · {date}", folder.replace('/', " / ")),
                        );
                        let title = file
                            .name
                            .trim_end_matches(".canvas")
                            .split('_')
                            .map(|word| {
                                let mut chars = word.chars();
                                chars.next().map_or_else(String::new, |first| {
                                    first.to_uppercase().collect::<String>() + chars.as_str()
                                })
                            })
                            .collect::<Vec<_>>()
                            .join(" ");
                        div()
                            .id(SharedString::from(format!("managed-canvas-{relative}")))
                            .tab_index(0)
                            .cursor_pointer()
                            .h(px(54.))
                            .when(compact, |row| row.flex_none().w(px(150.)).h(px(75.)))
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .px(px(11.))
                            .border_l_2()
                            .border_color(rgb(if selected { ACCENT } else { NAV }))
                            .when(selected, |row| row.bg(rgb(HOVER)))
                            .hover(|row| row.bg(rgb(HOVER)))
                            .focus(|row| row.bg(rgb(ACTIVE)))
                            .child(icon("grid-view", 16, if selected { ACCENT } else { MUTED }))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(9.))
                                            .text_color(rgb(MUTED))
                                            .child(location),
                                    ),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_managed_canvas(relative.clone(), false, cx)
                            }))
                    })),
            )
            .when_some(open, |panel, button| panel.child(button))
    }

    fn canvas_dialog(&self, form: Div, cx: &mut Context<Self>) -> Div {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .bg(gpui::rgba(0x000000b8))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, w, cx| {
                    cx.stop_propagation();
                    this.cancel_canvas_action(w, cx);
                }),
            )
            .child(
                div()
                    .w(px(410.))
                    .max_w_full()
                    .bg(rgb(CANVAS))
                    .border_1()
                    .border_color(rgb(LINE))
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(form),
            )
    }

    fn render_create_canvas(&self, cx: &mut Context<Self>) -> Div {
        let name = canvas_file_name(self.canvas.name.read(cx).text());
        div()
            .p_4()
            .gap_2()
            .flex()
            .flex_col()
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("New canvas"),
            )
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(MUTED))
                    .child("Saved as an Obsidian-compatible .canvas file."),
            )
            .child(div().mt_2().text_size(px(10.)).child("Name"))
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
        window: &mut gpui::Window,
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
                    .h(px(48.))
                    .flex_none()
                    .px(px(12.))
                    .gap(px(2.))
                    .flex()
                    .items_center()
                    .bg(rgb(NAV))
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(icon("grid-view", 16, TEXT))
                    .child(
                        div()
                            .ml_2()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(active.document.file.name.clone()),
                    )
                    .when(status != "Saved", |bar| {
                        bar.child(
                            div()
                                .text_size(px(10.))
                                .text_color(rgb(MUTED))
                                .child(status),
                        )
                    })
                    .children(
                        [
                            ("undo", false, active.undo.is_empty()),
                            ("redo", true, active.redo.is_empty()),
                        ]
                        .map(|(name, redo, disabled)| {
                            icon_button(name, name, if redo { "Redo" } else { "Undo" }, false, 32.)
                                .when(disabled, |b| b.opacity(0.3).cursor_default())
                                .when(!disabled, |b| {
                                    b.on_click(cx.listener(move |this, _, _, cx| {
                                        this.canvas_history_step(redo, cx)
                                    }))
                                })
                        }),
                    )
                    .child(div().h(px(26.)).mx_1().border_l_1().border_color(rgb(LINE)))
                    .child(
                        icon_button(
                            "canvas-menu",
                            "more",
                            "Canvas actions",
                            active.document_menu,
                            32.,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(active) = &mut this.canvas.active {
                                active.document_menu = true;
                                cx.notify();
                            }
                        })),
                    )
                    .child(
                        icon_button("canvas-fit-header", "maximize", "Zoom to fit", false, 32.)
                            .on_click(cx.listener(|this, _, _, cx| this.fit_canvas(false, cx))),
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
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .child(self.render_canvas_surface(library, active, window, cx))
                    .child(self.render_canvas_tools(active, cx))
                    .when_some(active.tool, |stage, tool| {
                        let target = match tool {
                            PlacementTool::Media => "an image or PDF",
                            PlacementTool::Card(CanvasNodeKind::Text) => "a text card",
                            PlacementTool::Card(CanvasNodeKind::Link) => "a web link",
                            PlacementTool::Card(CanvasNodeKind::Group) => "a group",
                            PlacementTool::Card(CanvasNodeKind::File) => "a note card",
                        };
                        stage.child(
                            div()
                                .absolute()
                                .left_2()
                                .top_2()
                                .px_3()
                                .py_2()
                                .bg(rgb(NAV))
                                .border_1()
                                .border_color(rgb(LINE))
                                .text_size(px(11.))
                                .child(format!(
                                    "Click to place, or drag to size {target}   ·   Esc to cancel"
                                )),
                        )
                    })
                    .child(self.render_canvas_zoom(active, cx))
                    .when(
                        !active.inline_text
                            && (!active.selected.is_empty() || active.selected_edge.is_some()),
                        |stage| stage.child(self.render_selection_controls(active, cx)),
                    )
                    .when(active.details_open, |stage| {
                        stage.child(
                            div()
                                .absolute()
                                .top_2()
                                .right_2()
                                .bottom(px(76.))
                                .flex()
                                .occlude()
                                .when_some(active.selected_node(), |pane, node| {
                                    pane.child(
                                        self.render_canvas_inspector(library, active, node, cx),
                                    )
                                })
                                .when_some(active.selected_edge(), |pane, edge| {
                                    pane.child(self.render_edge_inspector(active, edge, cx))
                                }),
                        )
                    })
                    .when(active.document_menu, |stage| {
                        stage.child(self.canvas_document_menu(active, cx))
                    }),
            )
    }

    fn canvas_document_menu(&self, active: &OpenCanvas, cx: &mut Context<Self>) -> Div {
        div()
            .absolute()
            .top_0()
            .right_2()
            .occlude()
            .flex()
            .flex_col()
            .p_1()
            .bg(rgb(NAV))
            .border_1()
            .border_color(rgb(LINE))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_canvas_menu(cx)))
            .when(active.local_path.is_none(), |menu| {
                menu.child(canvas_button("canvas-save", "Save canvas", false).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.close_canvas_menu(cx);
                        this.save_canvas_action(cx);
                    }),
                ))
                .child(
                    canvas_button("canvas-import", "Import media…", false).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.close_canvas_menu(cx);
                            this.pick_canvas_media(None, cx);
                        },
                    )),
                )
            })
            .child(
                canvas_button("canvas-export", "Export .canvas…", false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.close_canvas_menu(cx);
                        this.export_canvas(cx);
                    },
                )),
            )
            .child(
                canvas_button("canvas-add-group", "Place group", false).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.close_canvas_menu(cx);
                        this.choose_canvas_tool(
                            Some(PlacementTool::Card(CanvasNodeKind::Group)),
                            cx,
                        );
                        if let Some(active) = &this.canvas.active {
                            active.focus.focus(window, cx);
                        }
                    },
                )),
            )
    }

    fn close_canvas_menu(&mut self, cx: &mut Context<Self>) {
        if let Some(active) = &mut self.canvas.active {
            active.document_menu = false;
            cx.notify();
        }
    }

    fn render_canvas_tools(&self, active: &OpenCanvas, cx: &mut Context<Self>) -> Div {
        let tools = [
            ("select", "Select (V)", None),
            (
                "document",
                "Text card (T)",
                Some(PlacementTool::Card(CanvasNodeKind::Text)),
            ),
            (
                "clipboard",
                "Note or file (F)",
                Some(PlacementTool::Card(CanvasNodeKind::File)),
            ),
            ("media", "Image or PDF (M)", Some(PlacementTool::Media)),
            (
                "link",
                "Web link (L)",
                Some(PlacementTool::Card(CanvasNodeKind::Link)),
            ),
        ];
        let count = if active.local_path.is_some() { 4. } else { 5. };
        let room = f32::from(active.scroll.bounds().size.width);
        let compact = room > 0. && room < count * 48. + 340.;
        let size = if compact { 36. } else { 48. };
        let width = count * size + 2.;
        div()
            .absolute()
            .when(compact, |bar| bar.left(px(6.)))
            .when(!compact, |bar| {
                bar.left(gpui::relative(0.5)).ml(px(-width / 2.))
            })
            .bottom(px(15.))
            .flex()
            .bg(rgb(0x101010))
            .border_1()
            .border_color(rgb(LINE))
            .occlude()
            .children(
                tools
                    .into_iter()
                    .filter(|(_, _, tool)| {
                        *tool != Some(PlacementTool::Media) || active.local_path.is_none()
                    })
                    .map(|(name, label, tool)| {
                        icon_button(name, name, label, active.tool == tool, size)
                            .border_r_1()
                            .border_color(rgb(if active.tool == tool { ACCENT } else { LINE }))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if tool == Some(PlacementTool::Media) {
                                    this.toggle_canvas_media_placement(cx)
                                } else {
                                    this.choose_canvas_tool(tool, cx)
                                }
                                if let Some(active) = &this.canvas.active {
                                    active.focus.focus(window, cx)
                                }
                            }))
                    }),
            )
    }

    fn render_canvas_zoom(&self, active: &OpenCanvas, cx: &mut Context<Self>) -> Div {
        let room = f32::from(active.scroll.bounds().size.width);
        div()
            .absolute()
            .right(px(14.))
            .bottom(px(if room > 0. && room < 360. { 62. } else { 15. }))
            .occlude()
            .flex()
            .bg(rgb(0x101010))
            .border_1()
            .border_color(rgb(LINE))
            .children(
                [
                    ("minus", "Zoom out", Some(0.85)),
                    ("canvas-zoom", "Reset zoom to 100%", None),
                    ("plus", "Zoom in", Some(1.15)),
                ]
                .map(|(name, label, factor)| {
                    let b = if factor.is_some() {
                        icon_button(name, name, label, false, 34.)
                    } else {
                        control(name, label, false, 34.)
                            .w(px(52.))
                            .text_size(px(9.))
                            .child(format!("{:.0}%", active.viewport.zoom * 100.))
                    };
                    b.border_r_1().border_color(rgb(LINE)).on_click(cx.listener(
                        move |this, _, _, cx| {
                            if let Some(active) = &mut this.canvas.active
                                && active.zoom_canvas(
                                    None,
                                    factor.map_or(1., |f| active.viewport.zoom * f),
                                )
                            {
                                cx.notify();
                            }
                        },
                    ))
                }),
            )
            .child(
                icon_button("canvas-fit", "zoom-to-fit", "Zoom to fit", false, 34.)
                    .on_click(cx.listener(|this, _, _, cx| this.fit_canvas(false, cx))),
            )
    }
}

struct CanvasTooltip(&'static str);
impl gpui::Render for CanvasTooltip {
    fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .bg(rgb(NAV))
            .border_1()
            .border_color(rgb(LINE))
            .text_color(rgb(TEXT))
            .text_size(px(11.))
            .child(self.0)
    }
}

pub(super) fn control(
    id: &'static str,
    label: &'static str,
    selected: bool,
    size: f32,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .tab_index(0)
        .cursor_pointer()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .when(selected, |b| {
            b.bg(rgb(0x18232f)).border_t_2().border_color(rgb(ACCENT))
        })
        .hover(|b| b.bg(rgb(ACTIVE)))
        .focus(|b| b.bg(rgb(ACTIVE)))
        .tooltip(move |_, cx| cx.new(|_| CanvasTooltip(label)).into())
}

pub(super) fn icon_button(
    id: &'static str,
    name: &str,
    label: &'static str,
    selected: bool,
    size: f32,
) -> gpui::Stateful<Div> {
    control(id, label, selected, size).child(icon(
        name,
        16,
        if selected { ACCENT_HOVER } else { MUTED },
    ))
}

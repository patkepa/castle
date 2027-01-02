use super::{CastleApp, OpenCanvas, canvas_button, rename::TitleEditor};
use super::{drawing::Tool, elements::tools};
use crate::{
    theme::*,
    ui::{
        actions::*,
        brick::{CORNER, GAP},
        controls::{TINT, button, form_input, primary_action},
        icons::icon,
        panel::{afloat, edge},
        text_input::{Paste, Redo, SelectAll, Undo},
    },
};
use castle_runtime::AppSnapshot;
use gpui::{Context, Div, FontWeight, div, prelude::*, px, rgb};

/// The details of a card or line, over the board.
pub(super) const INSPECTOR_WIDTH: f32 = 320.;

/// Older boards used lowercase slugs. Keep those readable alongside typed titles.
pub(in crate::ui) fn board_title(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    let stem = match name.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("canvas") => stem,
        _ => name,
    };
    let written = |ch: char| ch.is_whitespace() || ch.is_uppercase();
    if stem.contains(['_', '-']) && !stem.contains(written) {
        crate::ui::library::title_case(stem)
    } else {
        stem.to_owned()
    }
}

impl CastleApp {
    pub(in crate::ui) fn render_canvas(
        &self,
        library: &AppSnapshot,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .relative()
            .key_context(
                if self
                    .canvas
                    .active
                    .as_ref()
                    .is_some_and(|a| a.live.is_some() || a.picker.is_some())
                {
                    "CastleCanvas CastleWidget"
                } else if self.canvas.creating.is_none()
                    && self.canvas.active.as_ref().is_some_and(|a| {
                        a.live.is_none()
                            && !a.selected.is_empty()
                            && a.card_dialog.is_none()
                            && a.tool.is_none()
                            && a.drag.is_none()
                            && !a.menu_open()
                    })
                {
                    "CastleCanvas CastleCanvasSelection"
                } else {
                    "CastleCanvas"
                },
            )
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let Some(active) = &this.canvas.active else {
                    return;
                };
                if this.canvas.creating.is_some()
                    || active.card_dialog.is_some()
                    || active.menu_open()
                    || (active.live.is_some() && event.keystroke.key != "space")
                    || active
                        .find
                        .as_ref()
                        .is_some_and(|find| find.focused(window, cx))
                    || active
                        .value
                        .as_ref()
                        .is_some_and(|input| input.contains_focus(window, cx))
                    || event.keystroke.modifiers.modified()
                {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "v" => this.choose_canvas_tool(None, cx),
                    "a" if active.drawing.tool.is_none() => {
                        this.open_element_picker(None, window, cx)
                    }
                    key @ ("home" | "end" | "pageup" | "pagedown") if active.pdf_key(key) => {
                        cx.notify()
                    }
                    "space" => {
                        if let Some(active) = &mut this.canvas.active {
                            active.space_pan = true;
                        }
                        cx.notify();
                    }
                    key => {
                        if let Some(tool) = Tool::shortcut(key) {
                            if active.drawing.tool != Some(tool) {
                                this.choose_drawing_tool(tool, window, cx);
                            }
                        } else if let Some(spec) =
                            tools().find(|s| s.shortcut.is_some_and(|(k, _)| k == key))
                        {
                            this.select_element_tool(spec.tool, cx);
                        } else {
                            return;
                        }
                    }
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
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all_canvas_nodes(cx)))
            .on_action(cx.listener(|this, _: &Paste, window, cx| {
                if let Some(active) = &this.canvas.active
                    && active.focus.is_focused(window)
                {
                    this.paste_canvas_image(None, window, cx);
                }
            }))
            .on_action(cx.listener(|this, nudge: &CanvasNudge, _, cx| {
                this.nudge_canvas_selection(nudge.0, nudge.1, cx)
            }))
            .on_action(
                cx.listener(|this, _: &CanvasDuplicate, _, cx| this.duplicate_canvas_selection(cx)),
            )
            .on_action(
                cx.listener(|this, _: &CanvasDelete, _, cx| this.delete_canvas_selection(cx)),
            )
            .on_action(cx.listener(|this, _: &CanvasFitAll, _, cx| this.focus_canvas(false, cx)))
            .on_action(
                cx.listener(|this, _: &CanvasFitSelection, _, cx| this.focus_canvas(true, cx)),
            )
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.canvas_history_step(false, cx)))
            .on_action(cx.listener(|this, _: &Redo, _, cx| this.canvas_history_step(true, cx)))
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .gap(px(GAP))
                    .children(
                        self.canvas
                            .error
                            .clone()
                            .map(|error| self.canvas_message(error).text_color(rgb(DANGER))),
                    )
                    .when_some(self.canvas.task_error.clone(), |canvas, error| {
                        canvas.child(
                            self.canvas_message(error)
                                .debug_selector(|| "canvas-task-error".into())
                                .text_color(rgb(DANGER))
                                .child(
                                    canvas_button("dismiss-canvas-task-error", "Dismiss", false)
                                        .debug_selector(|| "dismiss-canvas-task-error".into())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.canvas.task_error = None;
                                            cx.notify();
                                        })),
                                ),
                        )
                    })
                    .when(self.canvas.opening, |canvas| {
                        canvas.child(
                            self.canvas_message("Opening canvas…")
                                .text_color(rgb(QUIET)),
                        )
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
                            && self.canvas.creating.is_none(),
                        |canvas| canvas.child(self.canvas_welcome(cx)),
                    ),
            )
            .when_some(self.canvas.creating.as_ref(), |page, editor| {
                page.child(self.canvas_dialog(self.render_create_canvas(editor, cx), cx))
            })
            .when_some(
                self.canvas
                    .active
                    .as_ref()
                    .and_then(|a| a.card_dialog.as_ref()),
                |page, dialog| {
                    page.child(
                        self.canvas_dialog(
                            self.render_card_dialog(dialog, library, window, cx),
                            cx,
                        ),
                    )
                },
            )
            .when_some(
                self.canvas.active.as_ref().and_then(|a| a.picker.as_ref()),
                |page, picker| {
                    page.child(self.canvas_dialog(self.render_element_picker(picker, cx), cx))
                },
            )
            .when_some(
                self.canvas.active.as_ref().and_then(|a| a.form.as_ref()),
                |page, form| page.child(self.canvas_dialog(self.render_widget_form(form, cx), cx)),
            )
    }

    fn canvas_welcome(&self, cx: &mut Context<Self>) -> Div {
        let loading = self.canvas.loading;
        let heading = if loading {
            "Reading your canvases…"
        } else {
            "Map ideas in open space"
        };
        div()
            .relative()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .child(super::surface::canvas_grid(24., 0., 0., false))
            .child(
                empty_board(
                    heading,
                    "Put notes, tasks, pictures and links on a board and draw lines between \
                     them. A canvas is an open .canvas file, which Obsidian can open too.",
                )
                .when(!loading, |welcome| {
                    welcome.child(
                        div()
                            .mt(px(12.))
                            .flex()
                            .gap(px(6.))
                            .when(self.on_phone() && !self.canvas.files.is_empty(), |row| {
                                row.gap(px(GAP))
                                    .child(self.on_stone(self.phone_board_picker(cx)))
                            })
                            .child(
                                primary_action("welcome-create", "New canvas", cx)
                                    .h(self.metrics().canvas_action)
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.begin_new_canvas(w, cx)),
                                    ),
                            ),
                    )
                }),
            )
    }

    /// A stone below the tools that says what went wrong or asks something.
    fn canvas_message(&self, text: impl Into<gpui::SharedString>) -> Div {
        self.brick
            .slab_of(self.brick.stone(None).base(6.).share(0.4))
            .flex_none()
            .min_h(self.metrics().course)
            .pl(px(15.))
            .pr(px(7.))
            .py(px(6.))
            .flex()
            .items_center()
            .gap(px(12.))
            .text_size(px(UI_SIZE))
            .line_height(px(UI_LINE))
            .child(div().flex_1().min_w_0().child(text.into()))
    }

    fn canvas_dialog(&self, form: Div, cx: &mut Context<Self>) -> Div {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .bg(gpui::rgba(DIMMED_PAGE))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, w, cx| {
                    cx.stop_propagation();
                    this.cancel_canvas_action(w, cx);
                }),
            )
            .child(
                afloat(div())
                    .w(px(440.))
                    .max_w_full()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(form),
            )
    }

    fn render_create_canvas(&self, editor: &TitleEditor, cx: &mut Context<Self>) -> Div {
        dialog_body("New canvas")
            .child(form_input(
                &editor.input,
                "create-canvas-title",
                "Canvas title",
                SaveNote,
            ))
            .when_some(editor.error.clone(), |field, error| {
                field.child(
                    dialog_note(error)
                        .debug_selector(|| "create-canvas-error".into())
                        .text_color(rgb(DANGER)),
                )
            })
            .child(
                dialog_buttons()
                    .child(
                        button("cancel-create-canvas", "Cancel")
                            .h(self.metrics().canvas_action)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.cancel_canvas_action(window, cx);
                            })),
                    )
                    .child(
                        primary_action("confirm-create-canvas", "Create canvas", cx)
                            .h(self.metrics().canvas_action)
                            .on_click(cx.listener(|this, _, _, cx| this.save_canvas_action(cx))),
                    ),
            )
    }

    fn render_open_canvas(
        &self,
        library: &AppSnapshot,
        active: &OpenCanvas,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (layout, toolbars) = self.canvas_toolbars(active, window, cx);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .gap(px(GAP))
            .child(self.board_course(active, cx))
            .when(self.canvas.confirm_reload, |canvas| {
                canvas.child(
                    self.canvas_message("Discard your unsaved changes and open the saved canvas?")
                        .child(
                            canvas_button("canvas-confirm-reload", "Discard changes", true)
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
                    .child(self.brick.selection_fallback())
                    .child(self.render_canvas_surface(library, active, &layout.insets, window, cx))
                    .when_some(layout.zoom_bottom, |stage, bottom| {
                        stage.child(
                            self.zoom_stones(active, cx)
                                .absolute()
                                .right(px(14.))
                                .bottom(bottom)
                                .occlude(),
                        )
                    })
                    .child(toolbars)
                    .when(
                        !active.inline_text
                            && !active.menu_open()
                            && (!active.selected.is_empty() || active.selected_edge.is_some()),
                        |stage| {
                            stage.child(self.render_selection_controls(active, &layout.insets, cx))
                        },
                    )
                    .when(active.details_open, |stage| {
                        let pane = active
                            .selected_node()
                            .map(|node| self.render_canvas_inspector(library, active, node, cx))
                            .or_else(|| {
                                let edge = active.selected_edge()?;
                                Some(self.render_edge_inspector(active, edge, cx))
                            });
                        stage.children(pane.map(|pane| {
                            crate::ui::motion::floating_panel(
                                "canvas-inspector-in",
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom(layout.insets.bottom)
                                    .w(px(INSPECTOR_WIDTH))
                                    .max_w(gpui::relative(0.9))
                                    .shadow(vec![edge()])
                                    .rounded(CORNER)
                                    .occlude()
                                    .child(self.side_panel().child(pane.flex_1().min_h_0())),
                                px(0.),
                            )
                        }))
                    })
                    .when_some(active.find.as_ref(), |stage, find| {
                        stage.child(self.render_canvas_find(find, cx))
                    }),
            )
    }
}

/// The heading and the sentence on a board with nothing on it.
pub(super) fn empty_board(heading: &'static str, text: &'static str) -> Div {
    div()
        .w(px(400.))
        .max_w_full()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .font_family(HEAD_FONT)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(20.))
                .line_height(px(30.))
                .text_color(rgb(TEXT))
                .child(heading),
        )
        .child(
            div()
                .text_size(px(14.))
                .line_height(px(23.))
                .text_color(rgb(QUIET))
                .child(text),
        )
}

/// What a dialog over the board holds, below its title.
pub(super) fn dialog_body(title: impl Into<gpui::SharedString>) -> Div {
    div()
        .p(px(20.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .text_size(px(UI_SIZE))
        .line_height(px(UI_LINE))
        .child(
            div()
                .font_family(HEAD_FONT)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(16.))
                .line_height(px(22.))
                .text_color(rgb(TEXT))
                .child(title.into()),
        )
}

pub(super) fn dialog_note(text: impl Into<gpui::SharedString>) -> Div {
    div().text_color(rgb(MUTED)).child(text.into())
}

/// Something to choose in a dialog, with a quiet word about it at its end.
pub(super) fn choice_row(
    id: impl Into<gpui::ElementId>,
    title: impl Into<gpui::SharedString>,
    about: impl Into<gpui::SharedString>,
    chosen: bool,
) -> gpui::Stateful<Div> {
    canvas_button(
        id,
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(div().flex_1().min_w_0().truncate().child(title.into()))
            .child(
                div()
                    .flex_none()
                    .max_w(gpui::relative(0.5))
                    .truncate()
                    .text_color(rgb(MUTED))
                    .child(about.into()),
            ),
        chosen,
    )
    .w_full()
    .min_h(px(34.))
}

/// The list of those rows, as wide as the dialog allows.
pub(super) fn choice_list(id: &'static str) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .mx(px(-10.))
        .max_h(px(272.))
        .overflow_y_scroll()
        .flex()
        .flex_col()
}

pub(super) fn dialog_buttons() -> Div {
    div().mt(px(6.)).flex().justify_end().gap(px(6.))
}

pub(super) struct CanvasTooltip(pub(super) gpui::SharedString);
impl gpui::Render for CanvasTooltip {
    fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
        afloat(div())
            .px(px(9.))
            .py(px(4.))
            .text_color(rgb(TEXT))
            .text_size(px(12.5))
            .line_height(px(18.))
            .child(self.0.clone())
    }
}

/// A small button in something that floats over the board.
pub(super) fn control(
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    selected: bool,
    size: f32,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .tab_index(0)
        .cursor_pointer()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .map(|button| match selected {
            true => button.bg(rgb(BUTTON)),
            false => button.hover(|button| button.bg(gpui::rgba(TINT))),
        })
        .focus_visible(|button| button.bg(rgb(BUTTON_HOVER)))
        .tooltip(move |_, cx| cx.new(|_| CanvasTooltip(label.into())).into())
}

pub(super) fn icon_button(
    id: &'static str,
    name: &str,
    label: &'static str,
    selected: bool,
    size: f32,
) -> gpui::Stateful<Div> {
    let color = if selected { TEXT } else { QUIET };
    control(id, label, selected, size).child(icon(name, 16, color))
}

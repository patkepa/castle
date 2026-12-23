use super::{CastleApp, TextInput, TextInputKind, task_cards::task_for_node};
use crate::{
    theme::*,
    ui::{actions::*, icons::icon},
};
use castle_runtime::{AppSnapshot, CanvasNode};
use gpui::{App, Context, Div, Entity, Focusable, Window, div, prelude::*, px, rgb};
use gpui_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
};

pub(super) struct CanvasFind {
    input: Entity<TextInput>,
    query: String,
    matches: Vec<String>,
    index: usize,
}

impl CanvasFind {
    pub(super) fn focused(&self, window: &Window, cx: &App) -> bool {
        self.input.focus_handle(cx).is_focused(window)
    }
}

fn matches_card(node: &CanvasNode, query: &str, library: Option<&AppSnapshot>) -> bool {
    let matches = |s: &str| s.to_lowercase().contains(query);
    ["text", "label", "url", "file"]
        .iter()
        .filter_map(|field| node.text(field))
        .any(matches)
        || library.is_some_and(|library| {
            node.text("file")
                .and_then(|path| library.note_by_source(path.trim_start_matches('/')))
                .is_some_and(|note| matches(&note.title))
                || task_for_node(library, node).is_some_and(|task| matches(&task.title))
        })
}

impl CastleApp {
    pub(in crate::ui) fn open_canvas_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.canvas.creating
            || self.canvas.opening
            || self
                .canvas
                .active
                .as_ref()
                .is_none_or(|a| a.card_dialog.is_some())
            || !self.apply_canvas_value(cx)
        {
            return;
        }
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if let Some(find) = &active.find {
            find.input.focus_handle(cx).focus(window, cx);
            window.dispatch_action(Box::new(crate::ui::text_input::SelectAll), cx);
            return;
        }
        active.cancel_gesture();
        let input =
            cx.new(|cx| TextInput::new(cx, TextInputKind::Palette, "Find on canvas").fill_width());
        cx.observe(&input, |this, input, cx| {
            let Some(active) = &mut this.canvas.active else {
                return;
            };
            let Some(find) = active.find.as_mut().filter(|f| f.input == input) else {
                return;
            };
            let query = input.read(cx).text().trim().to_lowercase();
            if query == find.query {
                return;
            }
            find.query = query;
            find.matches.clear();
            find.index = 0;
            if !find.query.is_empty() {
                let library = this.library_state.snapshot().map(AsRef::as_ref);
                find.matches.extend(
                    active
                        .document
                        .data
                        .nodes
                        .iter()
                        .filter(|node| matches_card(node, &find.query, library))
                        .map(|node| node.id.clone()),
                );
            }
            this.step_canvas_find(0, cx);
            cx.notify();
        })
        .detach();
        input.focus_handle(cx).focus(window, cx);
        active.find = Some(CanvasFind {
            input,
            query: String::new(),
            matches: Vec::new(),
            index: 0,
        });
        cx.notify();
    }

    fn step_canvas_find(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(find) = self.canvas.active.as_mut().and_then(|a| a.find.as_mut()) else {
            return;
        };
        if find.matches.is_empty() {
            return;
        }
        find.index = (find.index as isize + step).rem_euclid(find.matches.len() as isize) as usize;
        let id = find.matches[find.index].clone();
        self.select_canvas_node(&id, cx);
        self.focus_canvas(true, cx);
    }

    pub(super) fn render_canvas_find(&self, find: &CanvasFind, cx: &mut Context<Self>) -> Div {
        let summary = if find.query.is_empty() {
            String::new()
        } else if find.matches.is_empty() {
            "No matches".to_owned()
        } else {
            format!("{} of {}", find.index + 1, find.matches.len())
        };
        div()
            .absolute()
            .top_2()
            .right_2()
            .w(px(350.))
            .max_w(gpui::relative(0.95))
            .flex()
            .items_center()
            .gap_1()
            .px_1()
            .occlude()
            .bg(rgb(NAV))
            .border_1()
            .border_color(rgb(LINE))
            .on_action(cx.listener(|this, _: &SearchPrevious, _, cx| this.step_canvas_find(-1, cx)))
            .on_action(cx.listener(|this, _: &SearchNext, _, cx| this.step_canvas_find(1, cx)))
            .on_action(cx.listener(|this, _: &FindPrevious, _, cx| this.step_canvas_find(-1, cx)))
            .on_action(cx.listener(|this, _: &FindNext, _, cx| this.step_canvas_find(1, cx)))
            .on_action(
                cx.listener(|this, _: &OpenSearchResult, _, cx| this.step_canvas_find(1, cx)),
            )
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if let Some(active) = &mut this.canvas.active {
                    active.find = None;
                    cx.notify();
                }
            }))
            .child(div().min_w_0().flex_1().child(find.input.clone()))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .child(summary),
            )
            .children(
                [
                    ("canvas-find-previous", "chevron-left", "Previous match", -1),
                    ("canvas-find-next", "chevron-right", "Next match", 1),
                    ("canvas-find-close", "cross", "Close find", 0),
                ]
                .map(|(id, name, label, step)| {
                    Button::new(id)
                        .ghost()
                        .small()
                        .accessibility_label(label)
                        .tooltip(label)
                        .child(icon(name, 14, MUTED))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if step == 0 {
                                this.cancel_canvas_action(window, cx);
                            } else {
                                this.step_canvas_find(step, cx);
                                if let Some(find) =
                                    this.canvas.active.as_ref().and_then(|a| a.find.as_ref())
                                {
                                    find.input.focus_handle(cx).focus(window, cx);
                                }
                            }
                        }))
                }),
            )
    }
}

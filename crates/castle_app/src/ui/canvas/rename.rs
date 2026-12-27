//! A board is titled by its file, so editing the title renames the file.

use castle_runtime::{
    CanvasDocument, UpdateViewPreference, canvas_title_file_name, locale_compare,
};
use gpui::{
    Context, Div, Entity, Focusable, FontWeight, MouseButton, Subscription, Window, div,
    prelude::*, px, rgb,
};
use gpui_kit::component::input::{InputEvent, InputState};

use super::{CastleApp, OpenCanvas, board_title, view::CanvasTooltip, viewport::Board};
use crate::{
    theme::*,
    ui::{actions::SaveNote, controls::form_input, document_tabs::Document},
};

pub(super) enum Rename {
    Editing {
        input: Entity<InputState>,
        error: Option<String>,
        _changes: Subscription,
    },
    /// The title chosen for the board, until its file has the new name.
    Saving(String),
}

impl OpenCanvas {
    pub(super) fn editing_title(&self) -> bool {
        matches!(self.rename, Some(Rename::Editing { .. }))
    }

    pub(super) fn saving_title(&self) -> bool {
        matches!(self.rename, Some(Rename::Saving(_)))
    }
}

impl CastleApp {
    fn begin_canvas_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.canvas.opening || self.canvas.confirm_reload {
            return;
        }
        let Some(active) = self
            .canvas
            .active
            .as_mut()
            .filter(|active| active.local_path.is_none() && active.rename.is_none())
        else {
            return;
        };
        let title = board_title(&active.document.file.name);
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Canvas name")
                .default_value(title)
        });
        input.update(cx, |input, cx| input.select_all(window, cx));
        input.focus_handle(cx).focus(window, cx);
        let changes = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(active) = &mut this.canvas.active
                && let Some(Rename::Editing { error, .. }) = &mut active.rename
                && error.take().is_some()
            {
                cx.notify();
            }
        });
        active.rename = Some(Rename::Editing {
            input,
            error: None,
            _changes: changes,
        });
        cx.notify();
    }

    /// Takes the typed title. One that can't be used stays open for a change.
    fn submit_canvas_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(Rename::Editing { input, error, .. }) = &mut active.rename else {
            return;
        };
        let title = input.read(cx).value().trim().to_owned();
        let file = &active.document.file;
        if title.is_empty() || title == board_title(&file.name) {
            active.rename = None;
            active.focus.focus(window, cx);
            cx.notify();
            return;
        }
        let folder = file.relative_path.strip_suffix(&file.name).unwrap_or("");
        let problem = match canvas_title_file_name(&title) {
            Err(problem) => Some(problem.to_string()),
            Ok(name) => {
                let path = format!("{folder}{name}").to_lowercase();
                self.canvas
                    .files
                    .iter()
                    .any(|other| {
                        other.relative_path != file.relative_path
                            && other.relative_path.to_lowercase() == path
                    })
                    .then(|| "Another canvas has this name.".to_owned())
            }
        };
        if problem.is_some() {
            *error = problem;
            cx.notify();
            return;
        }
        active.rename = Some(Rename::Saving(title));
        active.focus.focus(window, cx);
        if !active.saving {
            self.continue_after_canvas_save(cx);
        }
        cx.notify();
    }

    /// A press elsewhere keeps the typed title. There is no field left to
    /// correct it in, so the board says why one can't be used.
    pub(super) fn leave_canvas_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.submit_canvas_rename(window, cx);
        if let Some(active) = &mut self.canvas.active
            && let Some(Rename::Editing { error, .. }) = &mut active.rename
        {
            self.canvas.error = error.take();
            active.rename = None;
            cx.notify();
        }
    }

    /// Renames the file of a saved board, if it was given a new title. Saves
    /// wait meanwhile, because they need to know the file's name.
    pub(super) fn start_canvas_rename(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(client) = self.client.clone() else {
            return false;
        };
        let Some(active) = &mut self.canvas.active else {
            return false;
        };
        let Some(Rename::Saving(title)) = &active.rename else {
            return false;
        };
        let title = title.clone();
        let old = active.document.file.relative_path.clone();
        active.saving = true;
        self.canvas.error = None;
        let epoch = client.epoch();
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = background
                .spawn({
                    let old = old.clone();
                    async move { client.rename_canvas(old, title) }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                if let Some(active) = &mut this.canvas.active {
                    active.saving = false;
                    active.rename = None;
                }
                match result {
                    Ok(document) => this.adopt_renamed_canvas(&old, document, cx),
                    Err(error) => {
                        if let Some(active) = &mut this.canvas.active {
                            active.after_save = None;
                        }
                        this.canvas.error = Some(format!("{error:#}"));
                    }
                }
                this.continue_after_canvas_save(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        true
    }

    /// Follows the canvas that was at `old` to its new path.
    fn adopt_renamed_canvas(
        &mut self,
        old: &str,
        document: CanvasDocument,
        cx: &mut Context<Self>,
    ) {
        let new = document.file.relative_path.clone();
        self.document_tabs.replace(
            &Document::Canvas(Board::Managed(old.to_owned())),
            &Document::Canvas(Board::Managed(new.clone())),
        );
        if self.library_state.preferences().last_opened_canvas == old {
            self.update_preference(UpdateViewPreference::LastOpenedCanvas(new), cx);
        }
        let files = &mut self.canvas.files;
        files.retain(|file| file.relative_path != old);
        files.push(document.file.clone());
        files.sort_by(|left, right| locale_compare(&left.relative_path, &right.relative_path));
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        active.synced.base = Some(document.data.clone());
        if active.change == active.saved {
            // A board may link to itself.
            active.document = document;
        } else {
            active.document.file = document.file;
            active.document.revision = document.revision;
        }
    }

    pub(super) fn render_board_title(&self, active: &OpenCanvas, cx: &mut Context<Self>) -> Div {
        let row = div()
            .ml_2()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap_2();
        let title = match &active.rename {
            Some(Rename::Editing { input, error, .. }) => {
                return row.child(
                    div()
                        .debug_selector(|| "canvas-title-editor".into())
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        // Selecting text must not drag the toolbar to the tabs.
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down_out(
                            cx.listener(|this, _, window, cx| this.leave_canvas_rename(window, cx)),
                        )
                        .on_action(cx.listener(|this, _: &SaveNote, window, cx| {
                            this.submit_canvas_rename(window, cx)
                        }))
                        .child(
                            form_input(input, "canvas-title-input", "Canvas name", SaveNote)
                                .w(px(280.)),
                        )
                        .children(error.clone().map(|error| {
                            div()
                                .debug_selector(|| "canvas-title-error".into())
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(rgb(DANGER))
                                .child(error)
                        })),
                );
            }
            Some(Rename::Saving(title)) => title.clone(),
            None => board_title(&active.document.file.name),
        };
        let editable = active.local_path.is_none();
        let filename = active.document.file.name.clone();
        let hint = if editable {
            format!("{filename} · Double-click to rename")
        } else {
            filename
        };
        row.child(
            div()
                .id("canvas-board-title")
                .debug_selector(|| "canvas-board-title".into())
                .min_w_0()
                .truncate()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .tooltip(move |_, cx| cx.new(|_| CanvasTooltip(hint.clone().into())).into())
                .when(editable, |title| {
                    title.on_click(cx.listener(|this, event: &gpui::ClickEvent, window, cx| {
                        if event.click_count() == 2 {
                            this.begin_canvas_rename(window, cx);
                        }
                    }))
                })
                .child(title),
        )
    }
}

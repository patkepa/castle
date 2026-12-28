//! The title field shared by new canvases and toolbar renames.

use castle_runtime::{
    CanvasDocument, ManagedCanvas, UpdateViewPreference, canvas_title_file_name, locale_compare,
};
use gpui::{
    Context, Div, Entity, Focusable, FontWeight, MouseButton, Subscription, Window, div,
    prelude::*, px, rgb,
};
use gpui_kit::component::input::{InputEvent, InputState};

use super::{CastleApp, OpenCanvas, board_title, view::CanvasTooltip};
use crate::{
    theme::*,
    ui::{actions::SaveNote, controls::form_input, document_tabs::Document},
};

pub(super) struct TitleEditor {
    pub input: Entity<InputState>,
    pub error: Option<String>,
    _changes: Subscription,
}

impl TitleEditor {
    pub fn new(title: String, window: &mut Window, cx: &mut Context<CastleApp>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Canvas title")
                .default_value(title)
        });
        input.update(cx, |input, cx| input.select_all(window, cx));
        input.focus_handle(cx).focus(window, cx);
        let changes = cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let editor = this.canvas.creating.as_mut().or_else(|| {
                match this.canvas.active.as_mut()?.rename.as_mut()? {
                    Rename::Editing(editor) => Some(editor),
                    Rename::Saving(_) => None,
                }
            });
            if let Some(editor) = editor
                && editor.input == input
                && editor.error.take().is_some()
            {
                cx.notify();
            }
        });
        Self {
            input,
            error: None,
            _changes: changes,
        }
    }

    pub fn submit(
        &mut self,
        files: &[ManagedCanvas],
        current: Option<&ManagedCanvas>,
        cx: &mut Context<CastleApp>,
    ) -> Option<String> {
        let title = self.input.read(cx).value().trim().to_owned();
        if let Some(file) = current
            && (title.is_empty() || title == board_title(&file.name))
        {
            return Some(title);
        }
        let problem = match canvas_title_file_name(&title) {
            Err(problem) => Some(problem.to_string()),
            Ok(name) => {
                let folder = current
                    .and_then(|file| file.relative_path.strip_suffix(&file.name))
                    .unwrap_or("");
                let path = format!("{folder}{name}").to_lowercase();
                let display = board_title(&name).to_lowercase();
                files
                    .iter()
                    .any(|other| {
                        current.is_none_or(|file| other.relative_path != file.relative_path)
                            && (other.relative_path.to_lowercase() == path
                                || board_title(&other.name).to_lowercase() == display)
                    })
                    .then(|| "Another canvas has this title.".to_owned())
            }
        };
        if let Some(problem) = problem {
            self.error = Some(problem);
            cx.notify();
            return None;
        }
        Some(title)
    }
}

pub(super) enum Rename {
    Editing(TitleEditor),
    Saving(String),
}

impl OpenCanvas {
    pub(super) fn editing_title(&self) -> bool {
        matches!(self.rename, Some(Rename::Editing(_)))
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
            .filter(|active| active.rename.is_none())
        else {
            return;
        };
        let title = board_title(&active.document.file.name);
        active.rename = Some(Rename::Editing(TitleEditor::new(title, window, cx)));
        cx.notify();
    }

    fn submit_canvas_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(Rename::Editing(editor)) = &mut active.rename else {
            return;
        };
        let file = &active.document.file;
        let Some(title) = editor.submit(&self.canvas.files, Some(file), cx) else {
            return;
        };
        if title.is_empty() || title == board_title(&file.name) {
            active.rename = None;
            active.focus.focus(window, cx);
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
            && let Some(Rename::Editing(editor)) = &mut active.rename
        {
            self.canvas.error = editor.error.take();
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
            &Document::Canvas(old.to_owned()),
            &Document::Canvas(new.clone()),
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
        active.synced.base = document.data.clone();
        if active.change == active.saved {
            // A board may link to itself.
            active.document = document;
        } else {
            active.document.file = document.file;
            active.document.revision = document.revision;
        }
    }

    pub(super) fn render_board_title(&self, active: &OpenCanvas, cx: &mut Context<Self>) -> Div {
        let row = div().flex_1().min_w_0().flex().items_center();
        let title = match &active.rename {
            Some(Rename::Editing(editor)) => {
                return row.child(
                    div()
                        .debug_selector(|| "canvas-title-editor".into())
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        // Lines the typed words up with the title.
                        .ml(px(-9.))
                        // Selecting text must not drag the toolbar to the tabs.
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down_out(
                            cx.listener(|this, _, window, cx| this.leave_canvas_rename(window, cx)),
                        )
                        .on_action(cx.listener(|this, _: &SaveNote, window, cx| {
                            this.submit_canvas_rename(window, cx)
                        }))
                        .child(
                            form_input(
                                &editor.input,
                                "canvas-title-input",
                                "Canvas title",
                                SaveNote,
                            )
                            .w(px(280.)),
                        )
                        .children(editor.error.clone().map(|error| {
                            div()
                                .debug_selector(|| "canvas-title-error".into())
                                .min_w_0()
                                .truncate()
                                .text_size(px(UI_SIZE))
                                .text_color(rgb(DANGER))
                                .child(error)
                        })),
                );
            }
            Some(Rename::Saving(title)) => title.clone(),
            None => board_title(&active.document.file.name),
        };
        let hint = format!("{title} · Double-click to rename");
        row.child(
            div()
                .id("canvas-board-title")
                .debug_selector(|| "canvas-board-title".into())
                .min_w_0()
                .truncate()
                .text_size(px(UI_SIZE))
                .line_height(px(UI_LINE))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(TEXT))
                .tooltip(move |_, cx| cx.new(|_| CanvasTooltip(hint.clone().into())).into())
                .on_click(cx.listener(|this, event: &gpui::ClickEvent, window, cx| {
                    if event.click_count() == 2 {
                        this.begin_canvas_rename(window, cx);
                    }
                }))
                .child(title),
        )
    }
}

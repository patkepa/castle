use castle_runtime::{SaveSourceInput, SourceConflict, SourceDocument};
use gpui::{AnyElement, Context, Entity, Focusable, FontWeight, Window, div, prelude::*, px, rgb};

use super::{
    CastleApp, Navigation,
    actions::{Cancel, FindNext, FindPrevious, SaveNote, ToggleEdit},
    brick, markdown_help,
    note_editor::session::{Leave, OpenNote, editable_in_place},
    text_input::{TextInput, TextInputKind},
};
use crate::{route::Route, theme::*};
use gpui_kit::component::Disableable;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditorPhase {
    Loading,
    Ready,
    Saving,
    Conflict,
    Failed,
}

pub(super) struct NoteEditor {
    note_id: String,
    source_file: String,
    revision: String,
    saved_markdown: String,
    buffer: Option<Entity<TextInput>>,
    pub(super) find_input: Option<Entity<TextInput>>,
    phase: EditorPhase,
    message: Option<String>,
    confirm_discard: bool,
    pending_navigation: Option<Navigation>,
}

impl NoteEditor {
    fn loading(note_id: String) -> Self {
        Self {
            note_id,
            source_file: String::new(),
            revision: String::new(),
            saved_markdown: String::new(),
            buffer: None,
            find_input: None,
            phase: EditorPhase::Loading,
            message: None,
            confirm_discard: false,
            pending_navigation: None,
        }
    }

    fn dirty(&self, cx: &gpui::App) -> bool {
        self.buffer
            .as_ref()
            .is_some_and(|buffer| buffer.read(cx).text() != self.saved_markdown)
    }

    fn save_failed(&mut self, reason: anyhow::Error) {
        if reason.is::<SourceConflict>() {
            self.phase = EditorPhase::Conflict;
            self.message = Some(
                "This note changed on disk. Copy your edits before discarding the draft and reopening the source.".into(),
            );
        } else {
            self.phase = EditorPhase::Failed;
            self.message = Some(format!("Save failed: {reason:#}"));
        }
    }

    pub(super) fn can_save(&self) -> bool {
        matches!(self.phase, EditorPhase::Ready | EditorPhase::Failed)
    }
}

impl CastleApp {
    pub(super) fn has_dirty_editor(&self, cx: &gpui::App) -> bool {
        self.editor.as_ref().is_some_and(|editor| editor.dirty(cx))
    }

    pub(crate) fn may_close(&self, cx: &gpui::App) -> bool {
        self.allow_close
            || (!self.has_dirty_editor(cx)
                && !self.open_note.as_ref().is_some_and(OpenNote::is_unsaved)
                && !self.has_dirty_person_editor(cx)
                && !self.canvas_has_unsaved(cx)
                && !self.sheet_has_unsaved(cx)
                && !self.calendar_has_unsaved(cx)
                && !self.task_has_unsaved(cx))
    }

    pub(crate) fn allow_close(&mut self) {
        self.allow_close = true;
    }

    pub(super) fn start_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.note_placement.is_some()
            || self.removal_pending
            || self.library_chooser_visible
            || self.switching_library
        {
            return;
        }
        let Route::Note(note_id) = &self.route else {
            return;
        };
        if self
            .editor
            .as_ref()
            .is_some_and(|editor| editor.note_id == *note_id)
        {
            if let Some(buffer) = self
                .editor
                .as_ref()
                .and_then(|editor| editor.buffer.as_ref())
            {
                window.focus(&buffer.focus_handle(cx), cx);
            }
            return;
        }
        let Some(client) = self.client.clone() else {
            self.library_notice = Some("The active library session is unavailable.".into());
            cx.notify();
            return;
        };

        let bundled_help = self.showing_bundled_help();
        if !bundled_help
            && !self
                .library_state
                .snapshot()
                .and_then(|library| library.note_by_id(note_id))
                .is_some_and(editable_in_place)
        {
            return;
        }
        let note_id = note_id.clone();
        if self.open_note.is_some() && !self.save_then(Leave::EditSource(note_id.clone()), cx) {
            return;
        }
        self.open_note = None;
        let expected_epoch = client.epoch();
        self.editor = Some(NoteEditor::loading(note_id.clone()));
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let requested_note_id = note_id.clone();
            let result = background
                .spawn(async move {
                    if bundled_help {
                        markdown_help::editable_source(&client)
                    } else {
                        client.read_source(requested_note_id)
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.library_state.active_epoch() != Some(expected_epoch)
                    || this
                        .editor
                        .as_ref()
                        .is_none_or(|editor| editor.note_id != note_id)
                {
                    return;
                }
                match result {
                    Ok(document) if bundled_help => {
                        this.editor = None;
                        this.open_created_note(document.note_id, cx);
                    }
                    Ok(document) => this.finish_loading_editor(document, window, cx),
                    Err(reason) => {
                        if let Some(editor) = this.editor.as_mut() {
                            editor.phase = EditorPhase::Failed;
                            editor.message = Some(format!("Could not load source: {reason:#}"));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn finish_loading_editor(
        &mut self,
        document: SourceDocument,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cursor = (!self.on_phone()).then(|| self.brick.clone());
        let buffer = cx.new(|cx| {
            TextInput::new(cx, TextInputKind::Editor, "Markdown source").with_cursor(cursor.clone())
        });
        let find_input = cx.new(|cx| {
            let mut field = TextInput::new(cx, TextInputKind::Find, "Find in source…")
                .with_cursor(cursor)
                .fill_width();
            field.set_plain(true);
            field
        });
        buffer.update(cx, |buffer, cx| {
            buffer.set_text(document.markdown.clone(), cx)
        });
        cx.observe(&buffer, |_, _, cx| cx.notify()).detach();
        let searchable_buffer = buffer.clone();
        cx.observe(&find_input, move |_, find_input, cx| {
            let query = find_input.read(cx).text().to_owned();
            searchable_buffer.update(cx, |buffer, cx| buffer.set_find_query(query, cx));
            cx.notify();
        })
        .detach();
        if self.search_palette.is_none() && !self.view_settings.open {
            window.focus(&buffer.focus_handle(cx), cx);
        }
        self.editor = Some(NoteEditor {
            note_id: document.note_id,
            source_file: document.source_file,
            revision: document.revision,
            saved_markdown: document.markdown,
            buffer: Some(buffer),
            find_input: Some(find_input),
            phase: EditorPhase::Ready,
            message: None,
            confirm_discard: false,
            pending_navigation: None,
        });
    }

    pub(super) fn save_editor(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        if !editor.can_save() {
            return;
        }
        let Some(buffer) = editor.buffer.as_ref() else {
            return;
        };
        let markdown = buffer.read(cx).text().to_owned();
        if let Err(reason) = validate_source(&editor.note_id, &editor.source_file, &markdown) {
            editor.phase = EditorPhase::Failed;
            editor.message = Some(reason);
            cx.notify();
            return;
        }
        let input = SaveSourceInput {
            note_id: editor.note_id.clone(),
            source_file: editor.source_file.clone(),
            markdown: markdown.clone(),
            expected_revision: editor.revision.clone(),
        };
        let note_id = editor.note_id.clone();
        let expected_epoch = client.epoch();
        editor.phase = EditorPhase::Saving;
        editor.message = Some("Saving…".into());
        editor.confirm_discard = false;
        editor.pending_navigation = None;
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move { client.save_source(input) })
                .await;
            let _ = this.update(&mut *cx, |this, cx| {
                if this.library_state.active_epoch() != Some(expected_epoch) {
                    return;
                }
                let Some(editor) = this
                    .editor
                    .as_mut()
                    .filter(|editor| editor.note_id == note_id)
                else {
                    return;
                };
                match result {
                    Ok(saved) => {
                        editor.revision = saved.revision;
                        editor.saved_markdown = markdown;
                        editor.phase = EditorPhase::Ready;
                        editor.message =
                            Some("Saved. The library view will refresh automatically.".into());
                    }
                    Err(reason) => editor.save_failed(reason),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Closing the source, navigating and switching projects use the same
    /// guard. Only an in-project destination can resume after discarding.
    pub(super) fn can_leave_source_editor(
        &mut self,
        navigation: Option<&Navigation>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editor) = self.editor.as_mut() else {
            return true;
        };
        if editor.phase == EditorPhase::Saving {
            editor.message = Some("Wait for the note save to finish.".into());
        } else if editor.dirty(cx) {
            editor.confirm_discard = true;
            editor.pending_navigation = navigation.cloned();
            if editor.phase != EditorPhase::Conflict {
                editor.message = Some("Save or discard this draft before leaving the note.".into());
            }
        } else {
            return true;
        }
        cx.notify();
        false
    }

    pub(super) fn request_close_editor(&mut self, cx: &mut Context<Self>) {
        if self.can_leave_source_editor(None, cx) {
            self.editor = None;
            cx.notify();
        }
    }

    pub(super) fn discard_editor(&mut self, cx: &mut Context<Self>) {
        if let Some(navigation) = self
            .editor
            .take()
            .and_then(|editor| editor.pending_navigation)
        {
            self.navigate_with_history(navigation, cx);
        }
        cx.notify();
    }

    pub(super) fn render_editor(
        &self,
        note_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let editor = self
            .editor
            .as_ref()
            .filter(|editor| editor.note_id == note_id)?;
        let dirty = editor.dirty(cx);
        let phase_label = match editor.phase {
            EditorPhase::Loading => "Loading source…",
            EditorPhase::Ready if dirty => "Unsaved changes",
            EditorPhase::Ready => "Source saved",
            EditorPhase::Saving => "Saving…",
            EditorPhase::Conflict => "Save conflict",
            EditorPhase::Failed => "Editor error",
        };
        let mut page = div()
            .id("source-editor")
            .debug_selector(|| "source-editor".into())
            .min_h_0()
            .flex_1()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(rgb(CANVAS))
            .child(
                div()
                    .max_w(px(960.0))
                    .mx_auto()
                    .w_full()
                    .px(self.metrics().editor_bar_inset_x)
                    .pt(self.metrics().editor_bar_top)
                    .pb(px(brick::GAP))
                    .child(
                        self.course()
                            .items_center()
                            .child(
                                self.on_stone(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(UI_SIZE))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(
                                            if matches!(
                                                editor.phase,
                                                EditorPhase::Failed | EditorPhase::Conflict
                                            ) {
                                                DANGER
                                            } else {
                                                QUIET
                                            },
                                        ))
                                        .child(phase_label),
                                )
                                .px(px(14.))
                                .flex_1()
                                .min_w(px(95.)),
                            )
                            .child(self.editor_button(
                                "editor-save",
                                "Save",
                                dirty && editor.can_save(),
                                |this, cx| this.save_editor(cx),
                                cx,
                            ))
                            .child(self.editor_button(
                                "editor-close",
                                "Read",
                                true,
                                |this, cx| this.request_close_editor(cx),
                                cx,
                            )),
                    )
                    .when_some(editor.message.clone(), |page, message| {
                        page.child(
                            self.brick
                                .slab()
                                .mt(px(brick::GAP))
                                .p(px(14.))
                                .text_size(px(UI_SIZE))
                                .line_height(px(UI_LINE))
                                .text_color(rgb(TEXT))
                                .child(message),
                        )
                    })
                    .when(editor.confirm_discard, |page| {
                        page.child(
                            self.course()
                                .mt(px(brick::GAP))
                                .child(self.editor_button(
                                    "discard-draft",
                                    "Discard draft",
                                    true,
                                    |this, cx| this.discard_editor(cx),
                                    cx,
                                ))
                                .child(self.editor_button(
                                    "keep-draft",
                                    "Keep editing",
                                    true,
                                    |this, cx| {
                                        if let Some(editor) = this.editor.as_mut() {
                                            editor.confirm_discard = false;
                                            editor.pending_navigation = None;
                                            if editor.phase != EditorPhase::Conflict {
                                                editor.message = None;
                                            }
                                        }
                                        cx.notify();
                                    },
                                    cx,
                                )),
                        )
                    }),
            );
        if let Some(buffer) = &editor.buffer {
            let find_summary = buffer.read(cx).find_summary();
            page = page.child(
                div()
                    .max_w(px(960.0))
                    .mx_auto()
                    .px(self.metrics().editor_inset_x)
                    .pb(self.metrics().editor_bottom)
                    .w_full()
                    .min_h_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .when_some(editor.find_input.clone(), |editor, find_input| {
                        editor.child(
                            self.course()
                                .items_center()
                                .pb(px(brick::GAP))
                                .child(
                                    self.on_stone(find_input)
                                        .px(px(12.))
                                        .flex_1()
                                        .min_w(px(108.)),
                                )
                                .child(self.on_stone(brick::aside(find_summary)).px(px(10.)))
                                .child(self.editor_button(
                                    "find-previous",
                                    "Previous",
                                    true,
                                    |this, cx| this.find_editor_match(true, cx),
                                    cx,
                                ))
                                .child(self.editor_button(
                                    "find-next",
                                    "Next",
                                    true,
                                    |this, cx| this.find_editor_match(false, cx),
                                    cx,
                                )),
                        )
                    })
                    .child(div().min_h_0().flex_1().child(buffer.clone())),
            );
        }
        Some(page.into_any_element())
    }

    fn editor_button(
        &self,
        id: &'static str,
        label: &'static str,
        enabled: bool,
        handler: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.page_button(id, label, enabled && id == "editor-save", cx)
            .disabled(!enabled)
            .when(!enabled, |button| button.opacity(0.55))
            .on_click(cx.listener(move |this, _, _, cx| handler(this, cx)))
    }

    pub(super) fn toggle_edit(
        &mut self,
        _: &ToggleEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.search_palette.is_some() {
            return;
        }
        if self.editor.is_some() {
            self.request_close_editor(cx);
        } else {
            self.start_editing(window, cx);
        }
    }

    pub(super) fn save_note(&mut self, _: &SaveNote, window: &mut Window, cx: &mut Context<Self>) {
        if self.search_palette.is_some() {
            return;
        }
        if matches!(self.route, Route::Calendar { .. }) {
            self.save_calendar_form(window, cx);
        } else if self.route == Route::RelationshipGraph {
            self.save_person_editor(window, cx);
        } else if self.route == Route::Canvas {
            self.save_canvas_action(cx);
        } else if self.is_sheet_route() {
            self.save_sheet_action(cx);
        } else if self.route.is_tasks() {
            self.submit_task_form(window, cx);
        } else if self.open_note.is_some() {
            self.save_open_note(cx);
        } else {
            self.save_editor(cx);
        }
    }

    fn find_editor_match(&mut self, backwards: bool, cx: &mut Context<Self>) {
        if let Some(buffer) = self
            .editor
            .as_ref()
            .and_then(|editor| editor.buffer.as_ref())
        {
            buffer.update(cx, |buffer, cx| buffer.find_next(backwards, cx));
        }
    }

    pub(super) fn find_next_action(
        &mut self,
        _: &FindNext,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.find_editor_match(false, cx);
    }

    pub(super) fn find_previous_action(
        &mut self,
        _: &FindPrevious,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.find_editor_match(true, cx);
    }

    pub(super) fn cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        if self.trash.is_some() {
            self.hide_library_chooser(cx);
            self.focus_shell(window, cx);
        } else if self.library_context.is_some() {
            self.close_library_context(window, cx);
        } else if self.search_palette.is_some() {
            if !self.leave_project_step(window, cx) {
                self.close_search_palette(window, cx);
            }
        } else if self.view_settings.open {
            self.close_view_settings(window, cx);
        } else if self.close_sidebar_overlay(cx) {
            self.focus_shell(window, cx);
        } else if self.editor.is_some() {
            self.request_close_editor(cx);
        } else if self.note_placement.is_some() {
            self.close_note_placement(window, cx);
        } else if self.library_creation.is_some() {
            self.cancel_library_creation(window, cx);
        } else if self.note_history_open {
            self.note_history_open = false;
            self.focus_shell(window, cx);
            cx.notify();
        } else if self.route.is_tasks() {
            self.close_task_overlays(cx);
            self.task_search_input
                .update(cx, |input, cx| input.clear(cx));
            self.focus_shell(window, cx);
        } else if !self.close_playlist_fullscreen(window, cx)
            && !self.close_playlist_note_panel(window, cx)
            && !self.revert_sheet_field(cx)
            && !self.escape_canvas(window, cx)
            && !self.escape_code(window, cx)
            && !self.escape_people(cx)
            && !self.escape_calendar_ink(window, cx)
            && !self.escape_note_ink(window, cx)
            && !self.cancel_calendar_confirmation(cx)
            && !self.close_calendar_details(window, cx)
        {
            self.search_input.update(cx, |input, cx| input.clear(cx));
            self.focus_shell(window, cx);
        }
    }
}

fn validate_source(note_id: &str, source_file: &str, markdown: &str) -> Result<(), String> {
    if note_id.trim().is_empty() {
        return Err("Cannot save a source without a note id.".into());
    }
    if !source_file.ends_with(".md") {
        return Err("Castle only edits Markdown source files.".into());
    }
    if markdown.contains('\0') {
        return Err("The draft contains a NUL character and cannot be saved safely.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn window_close_menu_preserves_a_dirty_editor_until_discard_is_confirmed(
        cx: &mut gpui::TestAppContext,
    ) {
        use castle_app::SessionLauncher;
        use gpui::VisualContext;
        use gpui_kit::{base::Root, test::TestWindowExt};

        let temp = tempfile::tempdir().unwrap();
        cx.update(crate::theme::init_kit);
        cx.update(crate::ui::bind_keys);
        cx.update(crate::ui::app_menu::install);
        let (_, window_cx) = cx.add_window_view(|window, cx| {
            let app = cx.new(|cx| {
                let mut app = CastleApp::new(
                    SessionLauncher::new(temp.path(), temp.path().join("cache")),
                    Ok(vec![]),
                    Ok(None),
                    cx,
                );
                let mut editor = NoteEditor::loading("draft".into());
                editor.buffer = Some(cx.new(|cx| {
                    let mut input = TextInput::new(cx, TextInputKind::Editor, "");
                    input.set_text("Unsaved work".to_owned(), cx);
                    input
                }));
                app.editor = Some(editor);
                app.focus_shell(window, cx);
                app
            });
            Root::new(app, window, cx)
        });
        window_cx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
        });
        let handle = window_cx.window_handle();

        window_cx.simulate_keystrokes("cmd-w");
        assert!(window_cx.has_pending_prompt());
        window_cx.simulate_prompt_answer("Cancel");
        window_cx.run_until_parked();
        assert!(window_cx.cx.update(|cx| cx.windows().contains(&handle)));

        window_cx.simulate_keystrokes("cmd-w");
        window_cx.simulate_prompt_answer("Discard Changes");
        window_cx.run_until_parked();
        assert!(!window_cx.cx.update(|cx| cx.windows().contains(&handle)));
    }

    #[test]
    fn validates_safe_markdown_sources() {
        assert!(validate_source("note", "library/note.md", "# Fine").is_ok());
        assert!(validate_source("note", "library/note.txt", "# No").is_err());
        assert!(validate_source("note", "library/note.md", "bad\0value").is_err());
    }

    #[test]
    fn only_a_stale_revision_blocks_retrying_a_source_save() {
        let mut editor = NoteEditor::loading("draft".into());
        editor.save_failed(anyhow::Error::new(SourceConflict).context("Saving note"));
        assert_eq!(editor.phase, EditorPhase::Conflict);
        assert!(!editor.can_save());

        editor.save_failed(anyhow::anyhow!(
            "Could not read the revision from conflict.md"
        ));
        assert_eq!(editor.phase, EditorPhase::Failed);
        assert!(editor.can_save());
    }
}

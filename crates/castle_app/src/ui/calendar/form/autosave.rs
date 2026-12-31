//! An existing event stays editable while the library writes it. Only the
//! acknowledged revision can be used to write the next change or trash it.
use std::{path::PathBuf, time::Duration};

use castle_runtime::SaveSourceResult;
use gpui::{AnyWindowHandle, EntityId, Subscription, Task};
use gpui_kit::component::input::InputEvent;

use super::*;
use crate::ui::{Navigation, app_menu, note_editor::NoteEvent};

pub(in crate::ui) enum AfterEdit {
    Stay,
    Close,
    Delete,
    Restore,
    Open(String, NaiveDate),
    New(Selection),
    Draw,
    Navigate(Navigation),
    Library(PathBuf),
    CloseWindow { quit: bool },
}

pub(super) struct Editing {
    pub(super) note_id: String,
    pub(super) source_file: String,
    pub(super) revision: String,
    window: AnyWindowHandle,
    timer: Option<Task<()>>,
    /// What to do once this write and any newer changes have finished.
    writing: Option<AfterEdit>,
    _subscriptions: Vec<Subscription>,
}

impl Editing {
    pub(super) fn new(
        source: SourceDocument,
        title: &Entity<InputState>,
        description: &FieldInput,
        window: &Window,
        cx: &mut Context<CastleApp>,
    ) -> Self {
        let mut subscriptions = vec![cx.subscribe(title, |app, input, event, cx| {
            if matches!(event, InputEvent::Change) && !input.read(cx).is_composing() {
                app.calendar_text_changed(cx);
            }
        })];
        if let FieldInput::Markdown(editor) = description {
            subscriptions.push(cx.subscribe(editor, |app, _, event, cx| {
                if matches!(event, NoteEvent::Edited | NoteEvent::Undo | NoteEvent::Redo) {
                    app.calendar_text_changed(cx);
                }
            }));
        }
        Self {
            note_id: source.note_id,
            source_file: source.source_file,
            revision: source.revision,
            window: window.window_handle(),
            timer: None,
            writing: None,
            _subscriptions: subscriptions,
        }
    }
}

impl EventForm {
    pub(super) fn writing(&self) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|edit| edit.writing.is_some())
    }
}

impl CastleApp {
    fn calendar_text_changed(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.calendar.form else {
            return;
        };
        let Some(edit) = &mut form.editing else {
            return;
        };
        form.confirm_discard = false;
        self.calendar.error = None;
        let timer = cx.background_executor().timer(Duration::from_millis(350));
        edit.timer = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |app, cx| app.flush_calendar_edits(AfterEdit::Stay, cx));
        }));
        cx.notify();
    }

    /// A completed choice (including a time or person) saves immediately.
    pub(in crate::ui::calendar) fn change_event_fields(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut CalendarEventFields),
    ) {
        if self.calendar.busy() {
            return;
        }
        let Some(form) = &mut self.calendar.form else {
            return;
        };
        change(&mut form.fields);
        form.confirm_discard = false;
        self.calendar.error = None;
        self.flush_calendar_edits(AfterEdit::Stay, cx);
        cx.notify();
    }

    /// Returns true if the caller must wait. A new event has its own
    /// explicit Create and Discard actions.
    pub(in crate::ui) fn flush_calendar_edits(
        &mut self,
        then: AfterEdit,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(form) = &mut self.calendar.form else {
            return false;
        };
        let values = form.values(cx);
        let Some(edit) = &mut form.editing else {
            return false;
        };
        edit.timer = None;
        if let Some(waiting) = &mut edit.writing {
            if !matches!(then, AfterEdit::Stay) && !matches!(waiting, AfterEdit::Delete) {
                *waiting = then;
            }
            return true;
        }
        if values == form.initial {
            return false;
        }
        if let Err(error) = values.validate() {
            // Trash the last valid version. When quitting, let the window's
            // usual unsaved-changes prompt handle an incomplete edit.
            if matches!(then, AfterEdit::Delete | AfterEdit::CloseWindow { .. }) {
                return false;
            }
            self.calendar_save_failed(then, error.to_string(), cx);
            return true;
        }
        let Some(client) = self.client.clone() else {
            self.calendar_save_failed(
                then,
                "The active library session is unavailable.".into(),
                cx,
            );
            return true;
        };
        form.confirm_discard = false;
        edit.writing = Some(then);
        let input = CalendarEventEdit {
            note_id: edit.note_id.clone(),
            expected_revision: edit.revision.clone(),
        };
        let epoch = client.epoch();
        let window = edit.window;
        let id = form.title.entity_id();
        let submitted = values.clone();
        let write =
            cx.background_spawn(async move { client.save_calendar_event(submitted, Some(input)) });
        cx.spawn(async move |this, cx| {
            let result = write.await;
            let _ = window.update(cx, |_, window, cx| {
                let _ = this.update(cx, |app, cx| {
                    if app.library_state.active_epoch() == Some(epoch) {
                        app.calendar_edit_finished(id, values, result, window, cx);
                    }
                });
            });
        })
        .detach();
        true
    }

    fn calendar_save_failed(&mut self, then: AfterEdit, error: String, cx: &mut Context<Self>) {
        if let Some(form) = &mut self.calendar.form {
            form.confirm_discard = matches!(then, AfterEdit::Close);
        }
        self.calendar.error = Some(error);
        cx.notify();
    }

    fn calendar_edit_finished(
        &mut self,
        id: EntityId,
        values: CalendarEventFields,
        result: anyhow::Result<SaveSourceResult>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self
            .calendar
            .form
            .as_mut()
            .filter(|form| form.title.entity_id() == id)
        else {
            return;
        };
        let Some(edit) = &mut form.editing else {
            return;
        };
        let Some(then) = edit.writing.take() else {
            return;
        };
        let saved = match result {
            Ok(saved) => saved,
            Err(error) => {
                if let AfterEdit::CloseWindow { quit } = then {
                    self.ask_to_discard(quit, window, cx);
                }
                return self.calendar_save_failed(then, format!("{error:#}"), cx);
            }
        };
        edit.source_file = saved.source_file;
        edit.revision = saved.revision;
        let moved = values.date != form.initial.date && values.date == form.fields.date;
        form.initial = values;
        self.calendar.error = None;
        cx.notify();

        let typing = edit.timer.is_some();
        if moved && let Ok(day) = form.initial.date.parse() {
            self.calendar.popover.day = day;
            self.calendar.browse(day, self.calendar.view);
        }
        // Each action checks for newer edits before it can replace the form.
        match then {
            AfterEdit::Stay => {
                if !typing {
                    self.flush_calendar_edits(AfterEdit::Stay, cx);
                }
            }
            AfterEdit::Close => {
                if self.returning_to_results() {
                    self.phone_back(window, cx);
                } else {
                    self.close_calendar_details(window, cx);
                }
            }
            AfterEdit::Delete => self.delete_calendar_event(window, cx),
            AfterEdit::Restore => self.undo_calendar_trash(window, cx),
            AfterEdit::Open(id, day) => self.edit_calendar_event(id, day, window, cx),
            AfterEdit::New(selection) => self.new_calendar_event(selection, window, cx),
            AfterEdit::Draw => self.toggle_calendar_drawing(window, cx),
            AfterEdit::Navigate(navigation) => {
                if self.navigate_with_history(navigation, cx) {
                    self.focus_shell(window, cx);
                }
            }
            AfterEdit::Library(path) => self.begin_library_switch(path, cx),
            AfterEdit::CloseWindow { quit } => {
                if self.prepare_window_close(quit, window, cx) {
                    app_menu::close_window(window, cx, quit);
                }
            }
        }
    }
}

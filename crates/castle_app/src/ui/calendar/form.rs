mod autosave;
pub(in crate::ui) use autosave::AfterEdit;
use autosave::Editing;

use castle_runtime::{
    AppSnapshot, CalendarEvent, CalendarEventEdit, CalendarEventFields, CalendarEventKind,
    CalendarEventRecurrence, DeleteSourceInput, DeleteSourceResult, RestoreSourceInput,
    SourceDocument,
};
use chrono::{Datelike, NaiveDate};
use gpui::{Context, Div, Entity, Focusable, Stateful, Window, div, prelude::*, px, rgb};

use gpui_kit::component::input::{Enter, Input, InputState};

use super::{CastleApp, GAP, View, external, popover::EventAnchor, selection::Selection};
use crate::{
    theme::*,
    ui::{
        actions::SaveNote,
        controls::{PeopleInput, Picker, panel_button},
        elastic::ElasticScrollExt,
        note_editor::FieldInput,
    },
};

/// The room the form takes beside the page. Over it, it is as wide.
pub(super) const FORM_WIDTH: f32 = 372.;
const FORM_INSET: f32 = 16.;
/// The words in front of the fields, and a field for a time.
const LABEL: f32 = 56.;
const TIME: f32 = 88.;

pub(super) struct EventForm {
    initial: CalendarEventFields,
    fields: CalendarEventFields,
    title: Entity<InputState>,
    description: FieldInput,
    editing: Option<Editing>,
    confirm_discard: bool,
    people_input: PeopleInput,
}

pub(super) struct TrashedEvent {
    title: String,
    source: DeleteSourceResult,
}

/// A line of the form, with its name in front.
fn line(label: &'static str) -> Div {
    div().flex().items_center().gap(px(8.)).child(
        div()
            .flex_none()
            .w(px(LABEL))
            .text_color(rgb(MUTED))
            .child(label),
    )
}

enum Mutation {
    Reschedule(Box<CalendarEvent>, CalendarEventFields),
    Create(CalendarEventFields),
    Delete(DeleteSourceInput, String),
    Restore(RestoreSourceInput),
}

enum MutationResult {
    Rescheduled,
    Created(NaiveDate),
    Deleted(TrashedEvent),
    Restored,
}

impl EventForm {
    fn new(
        fields: CalendarEventFields,
        source: Option<SourceDocument>,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) -> Self {
        let title = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Event title")
                .default_value(fields.title.clone())
        });
        let note_id = source.as_ref().map_or("", |source| source.note_id.as_str());
        let description = FieldInput::markdown(&fields.description, "Description", note_id, cx);
        let editing = source.map(|source| Editing::new(source, &title, &description, window, cx));
        Self {
            initial: fields.clone(),
            fields,
            title,
            description,
            editing,
            confirm_discard: false,
            people_input: PeopleInput::new(window, cx),
        }
    }

    fn values(&self, cx: &gpui::App) -> CalendarEventFields {
        CalendarEventFields {
            title: self.title.read(cx).value().to_string(),
            description: self.description.text(cx).to_owned(),
            ..self.fields.clone()
        }
    }

    /// The event as filled in so far, unless it edits a saved one.
    pub(super) fn new_event_values(&self, cx: &gpui::App) -> Option<CalendarEventFields> {
        self.editing.is_none().then(|| self.values(cx))
    }

    /// Keep the grid in step with the editor while typing or waiting for the
    /// library snapshot. An incomplete schedule leaves the saved entry in place.
    pub(super) fn preview(&self, cx: &gpui::App) -> Option<CalendarEvent> {
        let edit = self.editing.as_ref()?;
        let values = self.values(cx);
        values.validate().ok()?;
        let mut event = super::selection::draft_event(values);
        event.note_id.clone_from(&edit.note_id);
        Some(event)
    }

    /// The title is the heading of its own form.
    fn title(&self) -> Div {
        div()
            .debug_selector(|| "calendar-title".into())
            .key_context("CastleTextInput")
            .min_w_0()
            .flex_1()
            .on_action(|_: &Enter, window, cx| window.dispatch_action(Box::new(SaveNote), cx))
            .child(
                Input::new(&self.title)
                    .id("calendar-title")
                    .aria_label("Title")
                    .appearance(false)
                    .h(px(28.))
                    .p_0()
                    .font_family(HEAD_FONT)
                    .text_size(px(18.))
                    .line_height(px(24.)),
            )
    }
}

impl CastleApp {
    pub(in crate::ui) fn calendar_has_unsaved(&self, cx: &gpui::App) -> bool {
        self.calendar.saving
            || self
                .calendar
                .form
                .as_ref()
                .is_some_and(|form| form.writing() || form.values(cx) != form.initial)
    }

    pub(in crate::ui) fn can_leave_calendar_form(
        &mut self,
        then: AfterEdit,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.calendar.saving {
            self.calendar.error = Some("Wait for the calendar save to finish.".into());
        } else if self.flush_calendar_edits(then, cx) {
            return false;
        } else if self.calendar_has_unsaved(cx) {
            self.calendar.error = Some("Create or close the event draft before leaving.".into());
        } else {
            return true;
        }
        cx.notify();
        false
    }

    pub(super) fn finish_calendar_form(&mut self, cx: &mut Context<Self>) -> bool {
        if self.flush_calendar_edits(AfterEdit::Close, cx) {
            return true;
        }
        if let Some(form) = &mut self.calendar.form
            && form.values(cx) != form.initial
        {
            form.confirm_discard = true;
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn new_calendar_event(
        &mut self,
        selection: Selection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.calendar.busy() || !self.can_leave_calendar_form(AfterEdit::New(selection), cx) {
            return;
        }
        self.calendar_ink.stop();
        self.calendar.clear_selection();
        self.calendar.selected_event = None;
        self.calendar.popover = EventAnchor::new(selection.pointer_day());
        // A trailing or leading day belongs to the grid already on screen.
        let date = selection.first_day();
        if self.calendar.view != View::Month || date.month() == self.calendar.anchor.month() {
            self.calendar.browse(date, self.calendar.view);
        }
        self.show_event_form(selection.fields(), None, window, cx);
    }

    pub(super) fn edit_calendar_event(
        &mut self,
        note_id: String,
        day: NaiveDate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.calendar.busy()
            || !self.can_leave_calendar_form(AfterEdit::Open(note_id.clone(), day), cx)
        {
            return;
        }
        self.calendar_ink.stop();
        self.calendar.clear_selection();
        if external::is_external(&note_id) {
            if self.connections.event(&note_id).is_some() {
                self.calendar.selected_event = Some(note_id);
                self.calendar.popover = EventAnchor::new(day);
                self.calendar.form = None;
                self.calendar.error = None;
                self.focus_shell(window, cx);
                cx.notify();
            }
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        self.calendar.selected_event = Some(note_id.clone());
        self.calendar.popover = EventAnchor::new(day);
        self.calendar.form = None;
        self.calendar.loading = true;
        self.calendar.error = None;
        let epoch = client.epoch();
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = background
                .spawn(async move { client.read_calendar_event(note_id) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                this.calendar.loading = false;
                match result {
                    Ok((event, source))
                        if matches!(this.route, crate::route::Route::Calendar { .. }) =>
                    {
                        this.show_event_form(
                            CalendarEventFields::from(&event),
                            Some(source),
                            window,
                            cx,
                        );
                    }
                    Ok(_) => {}
                    Err(error) => this.calendar.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn show_event_form(
        &mut self,
        fields: CalendarEventFields,
        source: Option<SourceDocument>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = EventForm::new(fields, source, window, cx);
        form.title.focus_handle(cx).focus(window, cx);
        self.calendar.form = Some(form);
        self.calendar.error = None;
        cx.notify();
    }

    pub(in crate::ui) fn cancel_calendar_confirmation(&mut self, cx: &mut Context<Self>) -> bool {
        if self.calendar.busy() {
            return false;
        }
        let Some(form) = &mut self.calendar.form else {
            return false;
        };
        if !form.confirm_discard {
            return false;
        }
        form.confirm_discard = false;
        cx.notify();
        true
    }

    pub(in crate::ui) fn save_calendar_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = &self.calendar.form else {
            return;
        };
        if form.confirm_discard || self.calendar.busy() {
            return;
        }
        if form.editing.is_some() {
            self.close_calendar_details(window, cx);
            return;
        }
        let values = form.values(cx);
        if let Err(error) = values.validate() {
            self.calendar.error = Some(error.to_string());
            cx.notify();
            return;
        }
        self.mutate_calendar(Mutation::Create(values), window, cx);
    }

    fn delete_calendar_event(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.calendar.busy() || self.flush_calendar_edits(AfterEdit::Delete, cx) {
            return;
        }
        let Some(form) = &self.calendar.form else {
            return;
        };
        let Some(source) = &form.editing else { return };
        self.mutate_calendar(
            Mutation::Delete(
                DeleteSourceInput {
                    note_id: source.note_id.clone(),
                    source_file: source.source_file.clone(),
                    expected_revision: source.revision.clone(),
                },
                form.initial.title.trim().to_owned(),
            ),
            window,
            cx,
        );
    }

    fn undo_calendar_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.calendar.busy() || self.flush_calendar_edits(AfterEdit::Restore, cx) {
            return;
        }
        let Some(event) = &self.calendar.trashed else {
            return;
        };
        self.mutate_calendar(
            Mutation::Restore(RestoreSourceInput {
                note_id: event.source.note_id.clone(),
                source_file: event.source.source_file.clone(),
                trash_id: event.source.trash_id.clone(),
            }),
            window,
            cx,
        );
    }

    pub(super) fn save_calendar_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = &self.calendar.event_drag else {
            return;
        };
        // Keep showing the preview while the library writes the change.
        let mutation = Mutation::Reschedule(
            Box::new(drag.original.clone()),
            CalendarEventFields::from(&drag.preview),
        );
        self.mutate_calendar(mutation, window, cx);
    }

    fn mutate_calendar(&mut self, mutation: Mutation, window: &mut Window, cx: &mut Context<Self>) {
        if self.calendar.busy() {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        self.calendar.saving = true;
        self.focus_shell(window, cx);
        self.calendar.error = None;
        let epoch = client.epoch();
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result: anyhow::Result<MutationResult> = background
                .spawn(async move {
                    match mutation {
                        Mutation::Reschedule(original, fields) => {
                            let (current, source) =
                                client.read_calendar_event(original.note_id.clone())?;
                            anyhow::ensure!(
                                current == *original,
                                "This event changed. Try dragging it again."
                            );
                            let edit = CalendarEventEdit {
                                note_id: source.note_id,
                                expected_revision: source.revision,
                            };
                            client.save_calendar_event(fields, Some(edit))?;
                            Ok(MutationResult::Rescheduled)
                        }
                        Mutation::Create(values) => {
                            let date = NaiveDate::parse_from_str(&values.date, "%Y-%m-%d")?;
                            client.save_calendar_event(values, None)?;
                            Ok(MutationResult::Created(date))
                        }
                        Mutation::Delete(input, title) => {
                            let source = client.delete_source(input)?;
                            Ok(MutationResult::Deleted(TrashedEvent { title, source }))
                        }
                        Mutation::Restore(input) => {
                            client.restore_source(input)?;
                            Ok(MutationResult::Restored)
                        }
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                this.calendar.saving = false;
                this.calendar.event_drag = None;
                match result {
                    Ok(MutationResult::Rescheduled) => {
                        this.dismiss_calendar_details(window, cx);
                    }
                    Ok(MutationResult::Created(date)) => {
                        this.calendar.browse(date, this.calendar.view);
                        this.dismiss_calendar_details(window, cx);
                    }
                    Ok(MutationResult::Deleted(event)) => {
                        this.calendar.trashed = Some(event);
                        this.dismiss_calendar_details(window, cx);
                    }
                    Ok(MutationResult::Restored) => {
                        this.calendar.trashed = None;
                    }
                    Err(error) => this.calendar.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn render_calendar_form(
        &self,
        library: &AppSnapshot,
        form: &EventForm,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let weekly = form.fields.recurrence.is_some();
        let busy = self.calendar.busy();
        let floating = self.calendar.uses_popover();
        let repeats = [
            (false, "Does not repeat", "Never"),
            (true, "Every week", "Weekly"),
        ]
        .map(|(repeat, id, label)| {
            self.calendar_button(id, label, weekly == repeat)
                .toggled(weekly == repeat)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_event_fields(cx, |fields| {
                        fields.recurrence = repeat.then_some(CalendarEventRecurrence::Weekly);
                        if !repeat {
                            fields.repeat_until.clear();
                        }
                    });
                }))
        });
        let kinds = [
            (CalendarEventKind::Work, "Work"),
            (CalendarEventKind::Social, "Social"),
        ]
        .map(|(kind, text)| {
            self.calendar_button(text, text, form.fields.kind == kind)
                .toggled(form.fields.kind == kind)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_event_fields(cx, |fields| fields.kind = kind);
                }))
        });
        let field = |picker: Picker, set: fn(&mut CalendarEventFields, &str)| {
            div().min_w_0().flex_1().child(picker.on_pick(
                self.metrics(),
                cx.listener(move |app, choice: &str, _, cx| {
                    app.change_event_fields(cx, |fields| set(fields, choice));
                }),
            ))
        };
        let values = &form.fields;
        let fields = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                line("From")
                    .child(field(
                        Picker::date("calendar-date", "Date", &values.date).required(),
                        |fields, date| fields.date = date.into(),
                    ))
                    .child(
                        field(
                            Picker::time("calendar-start", "Start time", &values.start_time)
                                .required(),
                            |fields, time| fields.start_time = time.into(),
                        )
                        .max_w(px(TIME)),
                    ),
            )
            .child(
                line("To")
                    .child(field(
                        Picker::date("calendar-end-date", "End date", &values.end_date)
                            .starting_at(&values.date)
                            .placeholder("Same day"),
                        |fields, date| fields.end_date = date.into(),
                    ))
                    .child(
                        field(
                            Picker::time("calendar-end", "End time", &values.end_time)
                                .starting_at(&values.start_time),
                            |fields, time| {
                                fields.end_time = time.into();
                                if time.is_empty() {
                                    fields.end_date.clear();
                                }
                            },
                        )
                        .max_w(px(TIME)),
                    ),
            )
            .child(line("Repeat").children(repeats))
            .when(weekly, |fields| {
                fields.child(
                    line("Until").child(field(
                        Picker::date(
                            "calendar-repeat-until",
                            "Repeat until",
                            &values.repeat_until,
                        )
                        .starting_at(&values.date)
                        .placeholder("No end date"),
                        |fields, date| fields.repeat_until = date.into(),
                    )),
                )
            })
            .child(line("Kind").children(kinds))
            .child(line("Color").child(self.event_color_picker(values.color, cx)))
            .child(
                line("People")
                    .items_start()
                    .child(div().min_w_0().flex_1().child(form.people_input.render(
                        "calendar-people",
                        library,
                        &values.people_ids,
                        self.metrics(),
                        cx,
                        |app, choice, cx| {
                            app.change_event_fields(cx, |fields| {
                                choice.apply(&mut fields.people_ids)
                            });
                        },
                    ))),
            )
            .child(
                div()
                    .h(px(if floating { 96. } else { 140. }))
                    .child(form.description.clone()),
            );
        let panel = if floating {
            div().relative().flex().flex_col()
        } else {
            self.side_panel().w(px(FORM_WIDTH - GAP))
        };
        panel
            .id("calendar-event-form")
            .min_h_0()
            .text_size(px(UI_SIZE))
            .line_height(px(UI_LINE))
            .child(self.event_form_header(form, busy, cx))
            .child(
                div()
                    .id("calendar-event-form-scroll")
                    .min_h_0()
                    .flex_1()
                    .px(px(FORM_INSET))
                    .pb(px(FORM_INSET))
                    .when_some(self.calendar.error.as_ref(), |body, error| {
                        body.child(
                            div()
                                .id("calendar-form-error")
                                .debug_selector(|| "calendar-form-error".into())
                                .role(gpui::Role::Alert)
                                .aria_label(error.clone())
                                .mb(px(8.))
                                .text_color(rgb(DANGER))
                                .child(error.clone()),
                        )
                    })
                    // Creation and trash operations lock the form. Autosaving
                    // keeps the inputs mounted and preserves keyboard focus.
                    .when(!busy, |body| body.child(fields))
                    .when(busy, |body| {
                        body.child(form.title.read(cx).value().to_string())
                    })
                    .elastic_scroll(),
            )
            .when(
                !busy && (form.editing.is_none() || form.confirm_discard),
                |panel| panel.child(self.event_form_footer(form, cx)),
            )
    }

    fn event_form_header(&self, form: &EventForm, busy: bool, cx: &mut Context<Self>) -> Div {
        let size = self.metrics().task_relation_row;
        let delete = (form.editing.is_some() && !busy && !form.confirm_discard).then(|| {
            panel_button("calendar-trash-event", "trash", "Delete event", cx)
                .size(size)
                .on_click(cx.listener(|this, _, window, cx| this.delete_calendar_event(window, cx)))
        });
        let close = panel_button("calendar-close-form", "cross", "Close", cx)
            .size(size)
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_calendar_details(window, cx);
            }));
        div()
            .flex_none()
            .pl(px(FORM_INSET))
            .pr(px(8.))
            .pt(px(12.))
            .pb(px(12.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(if busy {
                div()
                    .flex_1()
                    .text_color(rgb(MUTED))
                    .child("Updating event…")
            } else {
                form.title()
            })
            .child(
                div()
                    .flex_none()
                    .flex()
                    .gap(px(GAP))
                    .children(delete)
                    .child(close),
            )
    }

    fn event_form_footer(&self, form: &EventForm, cx: &mut Context<Self>) -> Div {
        let footer = div()
            .flex_none()
            .px(px(FORM_INSET))
            .pb(px(FORM_INSET))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(8.));
        if form.confirm_discard {
            footer
                .child(
                    div()
                        .flex_1()
                        .text_color(rgb(QUIET))
                        .child("Discard your changes?"),
                )
                .child(
                    self.calendar_button("calendar-keep-editing", "Keep editing", false)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_calendar_confirmation(cx);
                        })),
                )
                .child(
                    self.calendar_button("calendar-discard", "Discard", true)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.dismiss_calendar_details(window, cx);
                        })),
                )
        } else {
            footer.child(
                self.calendar_button("calendar-save-event", "Create event", true)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.save_calendar_form(window, cx)),
                    ),
            )
        }
    }

    /// What went wrong, and what can be undone.
    pub(super) fn render_calendar_feedback(&self, cx: &mut Context<Self>) -> Option<Div> {
        let error = self.calendar.error.as_ref();
        let error = error.filter(|_| self.calendar.form.is_none()).map(|error| {
            div()
                .id("calendar-error")
                .debug_selector(|| "calendar-error".into())
                .role(gpui::Role::Alert)
                .aria_label(error.clone())
                .px(px(15.))
                .py(px(10.))
                .text_color(rgb(DANGER))
                .child(error.clone())
        });
        let trashed = self.calendar.trashed.as_ref().map(|event| {
            div()
                .relative()
                .h(self.metrics().course)
                .px(px(15.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(self.brick.stone(None))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(QUIET))
                        .child(format!("“{}” is in the trash.", event.title)),
                )
                .when(!self.calendar.busy(), |toast| {
                    toast
                        .child(
                            self.calendar_button("calendar-dismiss-trash", "Dismiss", false)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.calendar.trashed = None;
                                    this.calendar.error = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            self.calendar_button("calendar-undo-trash", "Undo", true)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.undo_calendar_trash(window, cx)
                                })),
                        )
                })
        });
        if error.is_none() && trashed.is_none() {
            return None;
        }
        Some(div().flex_none().children(error).children(trashed))
    }
}

impl CastleApp {
    pub(in crate::ui) fn clear_restored_event(&mut self, id: &str) {
        if self
            .calendar
            .trashed
            .as_ref()
            .is_some_and(|item| item.source.trash_id == id)
        {
            self.calendar.trashed = None;
        }
    }
}

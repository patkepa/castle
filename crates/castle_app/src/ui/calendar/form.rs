use castle_runtime::{
    AppSnapshot, CalendarEvent, CalendarEventEdit, CalendarEventFields, CalendarEventKind,
    CalendarEventRecurrence, DeleteSourceInput, DeleteSourceResult, RestoreSourceInput,
    SourceDocument,
};
use chrono::{Datelike, NaiveDate};
use gpui::{
    Context, Div, Entity, Focusable, SharedString, Stateful, Window, div, prelude::*, px, rgb,
};

use gpui_kit::component::input::{Enter, Input, InputState};

use super::{CastleApp, GAP, View, calendar_button, popover::EventAnchor, selection::Selection};
use crate::{
    theme::*,
    ui::{
        actions::SaveNote,
        controls::{form_input, panel_button},
        note_editor::FieldInput,
    },
};

/// The room the form takes beside the page. Over it, it is as wide.
pub(super) const FORM_WIDTH: f32 = 372.;
const FORM_INSET: f32 = 16.;
/// The words in front of the fields, and a field for a time.
const LABEL: f32 = 56.;
const TIME: f32 = 88.;

const FIELDS: [(&str, &str, &str); 6] = [
    ("calendar-title", "Title", "Event title"),
    ("calendar-date", "Date", "YYYY-MM-DD"),
    ("calendar-end-date", "End date", "Same day"),
    ("calendar-start", "Start", "HH:MM"),
    ("calendar-end", "End", "HH:MM"),
    ("calendar-repeat-until", "Repeat until", "YYYY-MM-DD"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Confirmation {
    Delete,
    Discard,
}

pub(super) struct EventForm {
    initial: CalendarEventFields,
    fields: CalendarEventFields,
    inputs: [Entity<InputState>; FIELDS.len()],
    description: FieldInput,
    source: Option<SourceDocument>,
    confirmation: Option<Confirmation>,
    people_open: bool,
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
    Save(CalendarEventFields, Option<CalendarEventEdit>),
    Delete(DeleteSourceInput, String),
    Restore(RestoreSourceInput),
}

enum MutationResult {
    Rescheduled,
    Saved(NaiveDate),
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
        let values = [
            &fields.title,
            &fields.date,
            &fields.end_date,
            &fields.start_time,
            &fields.end_time,
            &fields.repeat_until,
        ];
        let inputs = std::array::from_fn(|index| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(FIELDS[index].2)
                    .default_value(values[index].clone())
            })
        });
        let note_id = source.as_ref().map_or("", |source| source.note_id.as_str());
        let description = FieldInput::markdown(&fields.description, "Description", note_id, cx);
        Self {
            initial: fields.clone(),
            fields,
            inputs,
            description,
            source,
            confirmation: None,
            people_open: false,
        }
    }

    fn values(&self, cx: &gpui::App) -> CalendarEventFields {
        let [title, date, end_date, start_time, end_time, repeat_until] = self
            .inputs
            .each_ref()
            .map(|input| input.read(cx).value().to_string());
        CalendarEventFields {
            title,
            date,
            end_date,
            start_time,
            end_time,
            repeat_until,
            description: self.description.text(cx).to_owned(),
            ..self.fields.clone()
        }
    }

    /// The event as filled in so far, unless it edits a saved one.
    pub(super) fn new_event_values(&self, cx: &gpui::App) -> Option<CalendarEventFields> {
        self.source.is_none().then(|| self.values(cx))
    }

    fn field(&self, index: usize) -> Div {
        let (id, label, _) = FIELDS[index];
        div()
            .debug_selector(|| FIELDS[index].0.into())
            .min_w_0()
            .flex_1()
            .child(form_input(&self.inputs[index], id, label, SaveNote))
    }

    /// The title is the heading of its own form.
    fn title(&self) -> Div {
        let (id, label, _) = FIELDS[0];
        div()
            .debug_selector(|| FIELDS[0].0.into())
            .key_context("CastleTextInput")
            .min_w_0()
            .flex_1()
            .on_action(|_: &Enter, window, cx| window.dispatch_action(Box::new(SaveNote), cx))
            .child(
                Input::new(&self.inputs[0])
                    .id(id)
                    .aria_label(label)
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
                .is_some_and(|form| form.values(cx) != form.initial)
    }

    pub(in crate::ui) fn can_leave_calendar_form(&mut self, cx: &mut Context<Self>) -> bool {
        if self.calendar.saving {
            self.calendar.error = Some("Wait for the calendar save to finish.".into());
        } else if self.calendar_has_unsaved(cx) {
            self.calendar.error = Some("Save or close the event draft before leaving.".into());
        } else {
            return true;
        }
        cx.notify();
        false
    }

    pub(super) fn confirm_calendar_discard(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(form) = &mut self.calendar.form
            && form.values(cx) != form.initial
        {
            form.confirmation = Some(Confirmation::Discard);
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
        if self.calendar.busy() || !self.can_leave_calendar_form(cx) {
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
        if self.calendar.busy() || !self.can_leave_calendar_form(cx) {
            return;
        }
        self.calendar_ink.stop();
        self.calendar.clear_selection();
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
        form.inputs[0].focus_handle(cx).focus(window, cx);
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
        if form.confirmation.is_none() {
            return false;
        }
        form.confirmation = None;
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
        if form.confirmation.is_some() || self.calendar.busy() {
            return;
        }
        let values = form.values(cx);
        if let Err(error) = values.validate() {
            self.calendar.error = Some(error.to_string());
            cx.notify();
            return;
        }
        let edit = form.source.as_ref().map(|source| CalendarEventEdit {
            note_id: source.note_id.clone(),
            expected_revision: source.revision.clone(),
        });
        self.mutate_calendar(Mutation::Save(values, edit), window, cx);
    }

    fn delete_calendar_event(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.calendar.form else {
            return;
        };
        let Some(source) = &form.source else { return };
        self.mutate_calendar(
            Mutation::Delete(
                DeleteSourceInput {
                    note_id: source.note_id.clone(),
                    source_file: source.source_file.clone(),
                    expected_revision: source.revision.clone(),
                },
                form.fields.title.clone(),
            ),
            window,
            cx,
        );
    }

    fn undo_calendar_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                        Mutation::Save(values, edit) => {
                            let date = NaiveDate::parse_from_str(&values.date, "%Y-%m-%d")?;
                            client.save_calendar_event(values, edit)?;
                            Ok(MutationResult::Saved(date))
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
                    Ok(MutationResult::Saved(date)) => {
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
            calendar_button(id, label, weekly == repeat)
                .toggled(weekly == repeat)
                .on_click(cx.listener(move |this, _, window, cx| {
                    let Some(form) = &mut this.calendar.form else {
                        return;
                    };
                    form.fields.recurrence = repeat.then_some(CalendarEventRecurrence::Weekly);
                    if !repeat {
                        form.inputs[5].update(cx, |input, cx| input.set_value("", window, cx));
                    }
                    cx.notify();
                }))
        });
        let kinds = [
            (CalendarEventKind::Work, "Work"),
            (CalendarEventKind::Social, "Social"),
        ]
        .map(|(kind, text)| {
            calendar_button(text, text, form.fields.kind == kind)
                .toggled(form.fields.kind == kind)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(form) = &mut this.calendar.form {
                        form.fields.kind = kind;
                        cx.notify();
                    }
                }))
        });
        let fields = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                line("From")
                    .child(form.field(1))
                    .child(form.field(3).max_w(px(TIME))),
            )
            .child(
                line("To")
                    .child(form.field(2))
                    .child(form.field(4).max_w(px(TIME))),
            )
            .child(line("Repeat").children(repeats))
            .when(weekly, |fields| {
                fields.child(line("Until").child(form.field(5)))
            })
            .child(line("Kind").children(kinds))
            .child(self.render_event_people(library, form, cx))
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
                    .overflow_y_scroll()
                    .px(px(FORM_INSET))
                    .pb(px(FORM_INSET))
                    .when_some(self.calendar.error.as_ref(), |body, error| {
                        body.child(
                            div()
                                .mb(px(8.))
                                .text_color(rgb(DANGER))
                                .child(error.clone()),
                        )
                    })
                    // Remove every interactive field while the submitted values
                    // are in flight. The entities retain their text on failure.
                    .when(!busy, |body| body.child(fields))
                    .when(busy, |body| {
                        body.child(form.inputs[0].read(cx).value().to_string())
                    }),
            )
            .child(self.event_form_footer(form, busy, cx))
    }

    fn event_form_header(&self, form: &EventForm, busy: bool, cx: &mut Context<Self>) -> Div {
        let source = form.source.as_ref().filter(|_| !busy);
        let open = source.map(|source| {
            let note_id = source.note_id.clone();
            panel_button("calendar-form-open-note", "document", "Open note", cx).on_click(
                cx.listener(move |this, _, window, cx| {
                    this.navigate(crate::route::Route::Note(note_id.clone()), cx);
                    this.focus_shell(window, cx);
                }),
            )
        });
        let delete = source.filter(|_| form.confirmation.is_none()).map(|_| {
            panel_button("calendar-trash-event", "trash", "Delete event", cx).on_click(cx.listener(
                |this, _, _, cx| {
                    if let Some(form) = &mut this.calendar.form {
                        form.confirmation = Some(Confirmation::Delete);
                        cx.notify();
                    }
                },
            ))
        });
        let close = panel_button("calendar-close-form", "cross", "Close", cx).on_click(
            cx.listener(|this, _, window, cx| {
                this.close_calendar_details(window, cx);
            }),
        );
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
                    .children(open)
                    .children(delete)
                    .child(close),
            )
    }

    /// The buttons that end editing, or ask whether to.
    fn event_form_footer(&self, form: &EventForm, busy: bool, cx: &mut Context<Self>) -> Div {
        let footer = div()
            .flex_none()
            .px(px(FORM_INSET))
            .pb(px(FORM_INSET))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(8.));
        let question = |words| div().flex_1().text_color(rgb(QUIET)).child(words);
        let keep = |id, label, cx: &mut Context<Self>| {
            calendar_button(id, label, false).on_click(cx.listener(|this, _, _, cx| {
                this.cancel_calendar_confirmation(cx);
            }))
        };
        match form.confirmation {
            _ if busy => footer,
            Some(Confirmation::Discard) => footer
                .child(question("Discard your changes?"))
                .child(keep("calendar-keep-editing", "Keep editing", cx))
                .child(
                    calendar_button("calendar-discard", "Discard", true).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.dismiss_calendar_details(window, cx);
                        },
                    )),
                ),
            Some(Confirmation::Delete) => footer
                .child(question("Move it to the trash?"))
                .child(keep("calendar-cancel-trash", "Cancel", cx))
                .child(
                    calendar_button("calendar-confirm-trash", "Move to Trash", true).on_click(
                        cx.listener(|this, _, window, cx| this.delete_calendar_event(window, cx)),
                    ),
                ),
            None => footer.child(
                calendar_button(
                    "calendar-save-event",
                    if form.source.is_some() {
                        "Save event"
                    } else {
                        "Create event"
                    },
                    true,
                )
                .on_click(cx.listener(|this, _, window, cx| this.save_calendar_form(window, cx))),
            ),
        }
    }

    fn render_event_people(
        &self,
        library: &AppSnapshot,
        form: &EventForm,
        cx: &mut Context<Self>,
    ) -> Div {
        let label = "People";
        let options: Vec<_> = library
            .notes_in_section(Some("people"))
            .into_iter()
            .map(|index| {
                let note = &library.notes[index];
                (note.id.clone(), note.title.clone())
            })
            .collect();
        let selected = &form.fields.people_ids;
        let names = options
            .iter()
            .filter(|(id, _)| selected.contains(id))
            .map(|(_, title)| title.as_str())
            .collect::<Vec<_>>();
        let summary = match names.as_slice() {
            [] => "Select people".to_owned(),
            [name] => (*name).to_owned(),
            [first, second] => format!("{first} and {second}"),
            [first, rest @ ..] => format!("{first} and {} others", rest.len()),
        };
        let open = form.people_open;
        let button = calendar_button(label, summary, open)
            .min_w_0()
            .aria_expanded(open)
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(form) = &mut this.calendar.form {
                    form.people_open = !form.people_open;
                    cx.notify();
                }
            }));
        div().child(line(label).child(button)).when(open, |row| {
            row.child(
                div()
                    .id(SharedString::from(format!("calendar-options-{label}")))
                    .pl(px(LABEL + 8.))
                    .pt(px(8.))
                    .max_h(px(152.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_wrap()
                    .gap(px(4.))
                    .when(options.is_empty(), |list| {
                        list.child(div().text_color(rgb(MUTED)).child("No people available"))
                    })
                    .children(options.into_iter().map(|(id, title)| {
                        calendar_button(
                            SharedString::from(format!("calendar-option-{label}-{id}")),
                            title,
                            selected.contains(&id),
                        )
                        .toggled(selected.contains(&id))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let Some(form) = &mut this.calendar.form else {
                                return;
                            };

                            if form.fields.people_ids.contains(&id) {
                                form.fields.people_ids.retain(|person| person != &id);
                            } else {
                                form.fields.people_ids.push(id.clone());
                            }
                            cx.notify();
                        }))
                    })),
            )
        })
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
                            calendar_button("calendar-dismiss-trash", "Dismiss", false).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.calendar.trashed = None;
                                    this.calendar.error = None;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            calendar_button("calendar-undo-trash", "Undo", true).on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.undo_calendar_trash(window, cx)
                                }),
                            ),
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

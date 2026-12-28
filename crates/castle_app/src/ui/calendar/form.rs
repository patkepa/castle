use castle_runtime::{
    AppSnapshot, CalendarEvent, CalendarEventEdit, CalendarEventFields, CalendarEventKind,
    CalendarEventRecurrence, DeleteSourceInput, DeleteSourceResult, RestoreSourceInput,
    SourceDocument,
};
use chrono::{Datelike, NaiveDate};
use gpui::{
    Context, Div, Entity, Focusable, SharedString, Stateful, Window, div, prelude::*, px, rgb,
};

use gpui_kit::component::input::InputState;

use super::{CastleApp, View, calendar_button, popover::EventAnchor, selection::Selection};
use crate::{
    theme::*,
    ui::{actions::SaveNote, controls::form_input, note_editor::FieldInput},
};

const FIELDS: [(&str, &str, &str); 6] = [
    ("calendar-title", "Title", "Event title"),
    ("calendar-date", "Date", "YYYY-MM-DD"),
    ("calendar-end-date", "End date", "YYYY-MM-DD"),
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
            .flex()
            .flex_col()
            .gap_1()
            .min_w_0()
            .flex_1()
            .child(div().text_xs().text_color(rgb(TEXT_SECONDARY)).child(label))
            .child(form_input(&self.inputs[index], id, label, SaveNote))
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
        let editing = form.source.is_some();
        let weekly = form.fields.recurrence.is_some();
        let busy = self.calendar.busy();
        let floating = self.calendar.uses_popover();
        let row = || div().flex().gap_2();
        let label = |text| div().text_xs().text_color(rgb(TEXT_SECONDARY)).child(text);
        let choices = |name| {
            row()
                .when(floating, |row| row.items_center())
                .when(!floating, |row| row.flex_col())
                .child(label(name).when(floating, |label| label.w(px(56.))))
        };
        let attrs = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(form.field(0))
            .child(row().child(form.field(1)).child(form.field(2)))
            .child(row().child(form.field(3)).child(form.field(4)))
            .child(
                choices("Repeat").child(
                    row().children(
                        [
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
                                    form.fields.recurrence =
                                        repeat.then_some(CalendarEventRecurrence::Weekly);
                                    if !repeat {
                                        form.inputs[5].update(cx, |input, cx| {
                                            input.set_value("", window, cx)
                                        });
                                    }
                                    cx.notify();
                                }))
                        }),
                    ),
                ),
            )
            .when(weekly, |attrs| attrs.child(form.field(5)))
            .child(
                choices("Kind").child(
                    row().children(
                        [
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
                        }),
                    ),
                ),
            )
            .child(self.render_event_people(library, form, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(label("Description"))
                    .child(
                        div()
                            .h(px(if floating { 84. } else { 132. }))
                            .child(form.description.clone()),
                    ),
            )
            .when_some(form.source.as_ref().filter(|_| !busy), |attrs, source| {
                let note_id = source.note_id.clone();
                attrs.child(
                    calendar_button("calendar-form-open-note", "Open note", false).on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.navigate(crate::route::Route::Note(note_id.clone()), cx);
                            this.focus_shell(window, cx);
                        }),
                    ),
                )
            });

        div()
            .id("calendar-event-form")
            .w(px(332.))
            .flex_none()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(rgb(NAV))
            .border_l_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .p_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .when(floating, |header| {
                        header.text_sm().font_weight(gpui::FontWeight::SEMIBOLD)
                    })
                    .child(if editing { "Edit event" } else { "New event" })
                    .child(
                        calendar_button("calendar-close-form", "Close", false).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.close_calendar_details(window, cx);
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .id("calendar-event-form-scroll")
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .px_3()
                    .pb_3()
                    .when_some(self.calendar.error.as_ref(), |body, error| {
                        body.child(
                            div()
                                .mb_2()
                                .text_xs()
                                .text_color(rgb(ACCENT_HOVER))
                                .child(error.clone()),
                        )
                    })
                    // Remove every interactive field while the submitted values
                    // are in flight. The entities retain their text on failure.
                    .when(!busy, |body| body.child(attrs))
                    .when(busy, |body| {
                        body.child(form.inputs[0].read(cx).value().to_string())
                    }),
            )
            .child(
                div()
                    .p_3()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .when(busy, |footer| footer.child(label("Updating event…")))
                    .when(
                        !busy && form.confirmation == Some(Confirmation::Discard),
                        |footer| {
                            footer.child(label("Discard unsaved event changes?")).child(
                                row()
                                    .child(
                                        calendar_button("calendar-discard", "Discard", true)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.dismiss_calendar_details(window, cx);
                                            })),
                                    )
                                    .child(
                                        calendar_button(
                                            "calendar-keep-editing",
                                            "Keep editing",
                                            false,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.cancel_calendar_confirmation(cx);
                                            }),
                                        ),
                                    ),
                            )
                        },
                    )
                    .when(
                        !busy && form.confirmation == Some(Confirmation::Delete),
                        |footer| {
                            footer.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(label("Move this event to Castle Trash?"))
                                    .child(
                                        row()
                                            .child(
                                                calendar_button(
                                                    "calendar-confirm-trash",
                                                    "Move to Trash",
                                                    true,
                                                )
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.delete_calendar_event(window, cx)
                                                })),
                                            )
                                            .child(
                                                calendar_button(
                                                    "calendar-cancel-trash",
                                                    "Cancel",
                                                    false,
                                                )
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if let Some(form) = &mut this.calendar.form {
                                                        form.confirmation = None;
                                                        cx.notify();
                                                    }
                                                })),
                                            ),
                                    ),
                            )
                        },
                    )
                    .when(!busy && form.confirmation.is_none(), |footer| {
                        footer.child(
                            row()
                                .when(floating && !editing, |row| row.justify_end())
                                .when(!floating || editing, |row| row.justify_between())
                                .when(editing, |row| {
                                    row.child(
                                        calendar_button(
                                            "calendar-trash-event",
                                            "Delete event",
                                            false,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                if let Some(form) = &mut this.calendar.form {
                                                    form.confirmation = Some(Confirmation::Delete);
                                                    cx.notify();
                                                }
                                            }),
                                        ),
                                    )
                                })
                                .child(
                                    calendar_button(
                                        "calendar-save-event",
                                        if editing {
                                            "Save event"
                                        } else {
                                            "Create event"
                                        },
                                        true,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, window, cx| this.save_calendar_form(window, cx),
                                    )),
                                ),
                        )
                    }),
            )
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
        let summary = options
            .iter()
            .filter(|(id, _)| selected.contains(id))
            .map(|(_, title)| title.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let open = form.people_open;
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_xs().text_color(rgb(TEXT_SECONDARY)).child(label))
            .child(
                calendar_button(
                    label,
                    if summary.is_empty() {
                        "Select people".to_owned()
                    } else {
                        summary
                    },
                    open,
                )
                .aria_expanded(open)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(form) = &mut this.calendar.form {
                        form.people_open = !form.people_open;
                        cx.notify();
                    }
                })),
            )
            .when(open, |row| {
                row.child(
                    div()
                        .id(SharedString::from(format!("calendar-options-{label}")))
                        .max_h(px(144.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .when(options.is_empty(), |list| {
                            list.child(div().text_xs().child("No people available"))
                        })
                        .children(options.into_iter().map(|(id, title)| {
                            calendar_button(
                                SharedString::from(format!("calendar-option-{label}-{id}")),
                                title,
                                selected.contains(&id),
                            )
                            .toggled(selected.contains(&id))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let Some(form) = &mut this.calendar.form else {
                                        return;
                                    };

                                    if form.fields.people_ids.contains(&id) {
                                        form.fields.people_ids.retain(|person| person != &id);
                                    } else {
                                        form.fields.people_ids.push(id.clone());
                                    }
                                    cx.notify();
                                },
                            ))
                        })),
                )
            })
    }

    pub(super) fn render_calendar_feedback(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .when(self.calendar.form.is_none(), |feedback| {
                feedback.when_some(self.calendar.error.as_ref(), |feedback, error| {
                    feedback.child(
                        div()
                            .id("calendar-error")
                            .debug_selector(|| "calendar-error".into())
                            .role(gpui::Role::Alert)
                            .aria_label(error.clone())
                            .px_4()
                            .py_2()
                            .text_xs()
                            .text_color(rgb(ACCENT_HOVER))
                            .child(error.clone()),
                    )
                })
            })
            .when_some(self.calendar.trashed.as_ref(), |feedback, event| {
                feedback.child(
                    div()
                        .px_4()
                        .py_2()
                        .flex()
                        .items_center()
                        .gap_2()
                        .bg(rgb(NAV))
                        .border_t_1()
                        .border_color(rgb(LINE))
                        .child(
                            div()
                                .text_xs()
                                .child(format!("“{}” moved to Castle Trash.", event.title)),
                        )
                        .when(!self.calendar.busy(), |toast| {
                            toast
                                .child(
                                    calendar_button("calendar-undo-trash", "Undo", false).on_click(
                                        cx.listener(|this, _, window, cx| {
                                            this.undo_calendar_trash(window, cx)
                                        }),
                                    ),
                                )
                                .child(
                                    calendar_button("calendar-dismiss-trash", "Dismiss", false)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.calendar.trashed = None;
                                            this.calendar.error = None;
                                            cx.notify();
                                        })),
                                )
                        }),
                )
            })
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

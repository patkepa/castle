use castle_runtime::{
    AppSnapshot, CalendarEventEdit, CalendarEventFields, CalendarEventKind,
    CalendarEventRecurrence, DeleteSourceInput, DeleteSourceResult, RestoreSourceInput,
    SourceDocument,
};
use chrono::NaiveDate;
use gpui::{
    Context, Div, Entity, Focusable, SharedString, Stateful, Window, div, prelude::*, px, rgb,
};

use super::{CastleApp, calendar_button};
use crate::{
    theme::*,
    ui::text_input::{TextInput, TextInputKind},
};

const FIELDS: [(&str, &str, &str); 7] = [
    ("calendar-title", "Title", "Event title"),
    ("calendar-date", "Date", "YYYY-MM-DD"),
    ("calendar-end-date", "End date", "YYYY-MM-DD"),
    ("calendar-start", "Start", "HH:MM"),
    ("calendar-end", "End", "HH:MM"),
    ("calendar-repeat-until", "Repeat until", "YYYY-MM-DD"),
    ("calendar-description", "Description", ""),
];

pub(super) struct EventForm {
    fields: CalendarEventFields,
    inputs: [Entity<TextInput>; FIELDS.len()],
    source: Option<SourceDocument>,
    confirm_delete: bool,
    picker: Option<Picker>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Picker {
    Project,
    People,
}

pub(super) struct TrashedEvent {
    title: String,
    source: DeleteSourceResult,
}

enum Mutation {
    Save(CalendarEventFields, Option<CalendarEventEdit>),
    Delete(DeleteSourceInput, String),
    Restore(RestoreSourceInput),
}

enum MutationResult {
    Saved(NaiveDate),
    Deleted(TrashedEvent),
    Restored,
}

impl EventForm {
    fn new(
        fields: CalendarEventFields,
        source: Option<SourceDocument>,
        cx: &mut Context<CastleApp>,
    ) -> Self {
        let values = [
            &fields.title,
            &fields.date,
            &fields.end_date,
            &fields.start_time,
            &fields.end_time,
            &fields.repeat_until,
            &fields.description,
        ];
        let inputs = std::array::from_fn(|index| {
            let (id, _, placeholder) = FIELDS[index];
            cx.new(|cx| {
                let kind = if id == "calendar-description" {
                    TextInputKind::Editor
                } else {
                    TextInputKind::FormField(id)
                };
                let mut input = TextInput::new(cx, kind, placeholder);
                input.set_text(values[index].clone(), cx);
                input
            })
        });
        Self {
            fields,
            inputs,
            source,
            confirm_delete: false,
            picker: None,
        }
    }

    fn values(&self, cx: &Context<CastleApp>) -> CalendarEventFields {
        let [
            title,
            date,
            end_date,
            start_time,
            end_time,
            repeat_until,
            description,
        ] = self
            .inputs
            .each_ref()
            .map(|input| input.read(cx).text().to_owned());
        CalendarEventFields {
            title,
            date,
            end_date,
            start_time,
            end_time,
            repeat_until,
            description,
            ..self.fields.clone()
        }
    }

    fn field(&self, index: usize) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .min_w_0()
            .flex_1()
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(FIELDS[index].1),
            )
            .child(
                div()
                    .h(px(if index == 6 { 132. } else { 28. }))
                    .child(self.inputs[index].clone()),
            )
    }
}

impl CastleApp {
    pub(super) fn new_calendar_event(
        &mut self,
        date: NaiveDate,
        minute: u32,
        end_minute: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.calendar.busy {
            return;
        }
        let end = end_minute.unwrap_or(minute + 60);
        let end_date = if end >= 24 * 60 {
            date.succ_opt()
                .map(|date| date.to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let clock = |minute| format!("{:02}:{:02}", minute / 60 % 24, minute % 60);
        let fields = CalendarEventFields {
            title: String::new(),
            description: String::new(),
            date: date.to_string(),
            start_time: clock(minute),
            end_time: clock(end),
            end_date,
            recurrence: None,
            repeat_until: String::new(),
            kind: CalendarEventKind::Work,
            project_id: String::new(),
            people_ids: Vec::new(),
        };
        self.calendar.selected_event = None;
        self.calendar.anchor = date;
        self.show_event_form(fields, None, window, cx);
    }

    pub(super) fn edit_calendar_event(
        &mut self,
        note_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.calendar.busy {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        self.calendar.selected_event = Some(note_id.clone());
        self.calendar.form = None;
        self.calendar.busy = true;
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
                this.calendar.busy = false;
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
        let form = EventForm::new(fields, source, cx);
        form.inputs[0].focus_handle(cx).focus(window, cx);
        self.calendar.form = Some(form);
        self.calendar.error = None;
        cx.notify();
    }

    pub(in crate::ui) fn cancel_calendar_confirmation(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(form) = &mut self.calendar.form else {
            return false;
        };
        if self.calendar.busy || !form.confirm_delete {
            return false;
        }
        form.confirm_delete = false;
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
        if form.confirm_delete || self.calendar.busy {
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

    fn mutate_calendar(&mut self, mutation: Mutation, window: &mut Window, cx: &mut Context<Self>) {
        if self.calendar.busy {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        self.calendar.busy = true;
        self.calendar.error = None;
        let epoch = client.epoch();
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result: anyhow::Result<MutationResult> = background
                .spawn(async move {
                    match mutation {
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
                this.calendar.busy = false;
                match result {
                    Ok(MutationResult::Saved(date)) => {
                        this.calendar.anchor = date;
                        this.close_calendar_details(window, cx);
                    }
                    Ok(MutationResult::Deleted(event)) => {
                        this.calendar.trashed = Some(event);
                        this.close_calendar_details(window, cx);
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
        let busy = self.calendar.busy;
        let row = || div().flex().gap_2();
        let label = |text| div().text_xs().text_color(rgb(TEXT_SECONDARY)).child(text);
        let attrs = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(form.field(0))
            .child(row().child(form.field(1)).child(form.field(2)))
            .child(row().child(form.field(3)).child(form.field(4)))
            .child(label("Repeat"))
            .child(
                row().children([(false, "Does not repeat"), (true, "Every week")].map(
                    |(repeat, text)| {
                        calendar_button(text, text, weekly == repeat).on_click(cx.listener(
                            move |this, _, _, cx| {
                                let Some(form) = &mut this.calendar.form else {
                                    return;
                                };
                                form.fields.recurrence =
                                    repeat.then_some(CalendarEventRecurrence::Weekly);
                                if !repeat {
                                    form.inputs[5].update(cx, |input, cx| input.clear(cx));
                                }
                                cx.notify();
                            },
                        ))
                    },
                )),
            )
            .when(weekly, |attrs| attrs.child(form.field(5)))
            .child(label("Kind"))
            .child(
                row().children(
                    [
                        (CalendarEventKind::Work, "Work"),
                        (CalendarEventKind::Social, "Social"),
                    ]
                    .map(|(kind, text)| {
                        calendar_button(text, text, form.fields.kind == kind).on_click(cx.listener(
                            move |this, _, _, cx| {
                                if let Some(form) = &mut this.calendar.form {
                                    form.fields.kind = kind;
                                    cx.notify();
                                }
                            },
                        ))
                    }),
                ),
            )
            .child(self.render_event_picker(library, form, Picker::Project, cx))
            .child(self.render_event_picker(library, form, Picker::People, cx))
            .child(form.field(6))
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
                    .child(attrs),
            )
            .child(
                div()
                    .p_3()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .when(busy, |footer| footer.child(label("Updating event…")))
                    .when(!busy && form.confirm_delete, |footer| {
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
                                            .on_click(
                                                cx.listener(|this, _, window, cx| {
                                                    this.delete_calendar_event(window, cx)
                                                }),
                                            ),
                                        )
                                        .child(
                                            calendar_button(
                                                "calendar-cancel-trash",
                                                "Cancel",
                                                false,
                                            )
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    if let Some(form) = &mut this.calendar.form {
                                                        form.confirm_delete = false;
                                                        cx.notify();
                                                    }
                                                }),
                                            ),
                                        ),
                                ),
                        )
                    })
                    .when(!busy && !form.confirm_delete, |footer| {
                        footer.child(
                            row()
                                .justify_between()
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
                                                    form.confirm_delete = true;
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

    fn render_event_picker(
        &self,
        library: &AppSnapshot,
        form: &EventForm,
        picker: Picker,
        cx: &mut Context<Self>,
    ) -> Div {
        let (label, options, selected) = match picker {
            Picker::Project => (
                "Project",
                std::iter::once((String::new(), "No project".to_owned()))
                    .chain(
                        library
                            .projects
                            .iter()
                            .map(|project| (project.id.clone(), project.title.clone())),
                    )
                    .collect::<Vec<_>>(),
                vec![form.fields.project_id.clone()],
            ),
            Picker::People => (
                "People",
                library
                    .notes_in_section(Some("people"))
                    .into_iter()
                    .map(|index| {
                        let note = &library.notes[index];
                        (note.id.clone(), note.title.clone())
                    })
                    .collect(),
                form.fields.people_ids.clone(),
            ),
        };
        let summary = options
            .iter()
            .filter(|(id, _)| selected.contains(id))
            .map(|(_, title)| title.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let open = form.picker == Some(picker);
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
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(form) = &mut this.calendar.form {
                        form.picker = (form.picker != Some(picker)).then_some(picker);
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
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let Some(form) = &mut this.calendar.form else {
                                        return;
                                    };
                                    match picker {
                                        Picker::Project => {
                                            form.fields.project_id.clone_from(&id);
                                            form.picker = None;
                                        }
                                        Picker::People => {
                                            if form.fields.people_ids.contains(&id) {
                                                form.fields
                                                    .people_ids
                                                    .retain(|person| person != &id);
                                            } else {
                                                form.fields.people_ids.push(id.clone());
                                            }
                                        }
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
                        .when(!self.calendar.busy, |toast| {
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

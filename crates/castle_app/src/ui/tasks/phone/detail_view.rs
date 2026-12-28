//! The iPhone task screen: the title and notes edited in place, status
//! buttons, a card of rows that each open an editor beneath them,
//! the checklist, and the note and delete actions at the end.

use castle_runtime::{AppSnapshot, Task, TaskCommand, TaskFields, TaskStatus};
use chrono::Local;
use gpui::{
    Context, Div, FontWeight, Hsla, SharedString, Stateful, Window, div, prelude::*, px, rgb, rgba,
};
use gpui_kit::component::{
    Disableable, Selectable, Sizable,
    button::{Button, ButtonCustomVariant, ButtonVariants},
    input::Textarea,
};

use super::{
    super::{
        TASK_STATUSES,
        fields::estimate_label,
        form::{SelectedTask, is_reserved, quick::date_label},
        presentation::{DateGroup, due_label},
        readable_status,
    },
    detail::{DetailRow, TaskDetail, deadline, group},
    row::status_mark,
};
use crate::{
    route::Route,
    theme::*,
    ui::{
        CastleApp,
        brick::{self, Place},
        haptics::{self, Impact},
        icons::{icon, motion},
        phone::text_action,
    },
};

const CARD: u32 = PANEL;
const SEGMENT: u32 = BUTTON_HOVER;
const ROW: f32 = 48.;

fn card() -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .rounded(brick::CORNER)
        .bg(rgb(CARD))
        .overflow_hidden()
}

/// Leave the ground visible between rows.
fn divider() -> Div {
    div().h(px(brick::GAP)).bg(rgb(CANVAS))
}

impl CastleApp {
    pub(super) fn render_phone_task_detail(
        &self,
        task: &Task,
        detail: &TaskDetail,
        selection: &SelectedTask,
        library: &AppSnapshot,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let fields = self.phone_task_fields(task);
        div()
            .id("phone-task-detail")
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(brick::GAP))
            .pb_10()
            .when(self.project_cloud.task_has_conflict(&task.id), |page| {
                page.child(self.cloud_review_rows(Some(&task.id), cx))
            })
            .child(
                self.brick
                    .slab()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .p_3()
                    .gap_3()
                    .child(self.phone_status_choice(detail, fields.status, cx))
                    .when(detail.status_open, |page| {
                        page.child(self.phone_detail_status(fields.status, cx))
                    })
                    .child(self.phone_detail_heading(task, detail, &fields, window, cx)),
            )
            .child(self.phone_detail_fields(detail, &fields, library, cx))
            .child(self.phone_detail_checklist(task, selection, cx))
            .child(
                card()
                    .px_4()
                    .py_3()
                    .child(self.render_task_relations_section(task, &library.tasks, cx)),
            )
            .child(self.phone_detail_actions(task, cx))
    }

    fn phone_detail_heading(
        &self,
        task: &Task,
        detail: &TaskDetail,
        fields: &TaskFields,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let done = fields.status == TaskStatus::Done;
        let check = Button::new("phone-detail-check")
            .ghost()
            .rounded(brick::CORNER)
            .w(px(44.))
            .h(px(44.))
            .flex_none()
            .disabled(self.client.is_none())
            .accessibility_label(if done {
                format!("Mark {} as not done", task.title)
            } else {
                format!("Complete {}", task.title)
            })
            .child(status_mark(fields.status, None, 28.))
            .on_click(cx.listener(move |this, _, _, cx| {
                haptics::impact(if done { Impact::Light } else { Impact::Medium }, 0.8);
                this.edit_phone_detail(cx, |fields| {
                    fields.status = if done {
                        TaskStatus::Todo
                    } else {
                        TaskStatus::Done
                    };
                });
            }));
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .child(
                div().flex().items_start().gap_1().child(check).child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .pt(px(4.))
                        .text_size(px(22.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(
                            Textarea::new(&detail.title)
                                .appearance(false)
                                .large()
                                .text_size(px(22.))
                                .disabled(self.client.is_none()),
                        )
                        .children(self.brick.cursor(&detail.title, 24., window, cx)),
                ),
            )
            .child(div().pl(px(37.)).text_color(rgb(TEXT_SECONDARY)).child(
                if self.client.is_some() {
                    detail.notes.clone().into_any_element()
                } else {
                    self.render_description(&fields.description, &task.note_id, cx)
                        .pl(px(8.))
                        .into_any_element()
                },
            ))
    }

    fn phone_status_choice(
        &self,
        detail: &TaskDetail,
        status: TaskStatus,
        cx: &mut Context<Self>,
    ) -> Div {
        let place = Place::Task(detail.id.clone().into());
        let inks = self.brick.inks(&place);
        let label = readable_status(status);
        let status_button = Button::new("phone-status-choice")
            .custom(ButtonCustomVariant::new(cx))
            .accessibility_label(format!("Status, {label}"))
            .aria_expanded(detail.status_open)
            .disabled(self.client.is_none())
            .h(px(44.))
            .rounded(brick::CORNER)
            .child(div().text_color(rgb(inks.title)).child(label))
            .child(icon("chevron-down", 14, inks.body))
            .on_click(cx.listener(|this, _, window, cx| {
                this.focus_shell(window, cx);
                if let Some(detail) = &mut this.tasks.detail {
                    detail.status_open = !detail.status_open;
                    detail.open = None;
                }
                cx.notify();
            }));
        div()
            .flex()
            .flex_wrap()
            .justify_between()
            .gap(px(brick::GAP))
            .child(
                self.brick
                    .slab_of(self.brick.stone(Some(place)).base(brick::SELECTED))
                    .child(status_button),
            )
            .child(
                text_action(
                    "phone-all-fields",
                    if detail.expanded {
                        "Fewer fields"
                    } else {
                        "Edit all fields"
                    },
                )
                .aria_expanded(detail.expanded)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.focus_shell(window, cx);
                    if let Some(detail) = &mut this.tasks.detail {
                        detail.expanded = !detail.expanded;
                        detail.open = None;
                        detail.status_open = false;
                    }
                    cx.notify();
                })),
            )
    }

    /// Keep each status one tap away, wrapping whole buttons on narrow screens.
    fn phone_detail_status(&self, status: TaskStatus, cx: &mut Context<Self>) -> Div {
        let clear: Hsla = rgba(0x00000000).into();
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .p(px(3.))
            .gap(px(3.))
            .rounded(brick::CORNER)
            .bg(rgb(CARD))
            .children(TASK_STATUSES.map(|next| {
                let selected = next == status;
                Button::new(SharedString::from(format!(
                    "phone-detail-status-{}",
                    next.as_str()
                )))
                .custom(
                    ButtonCustomVariant::new(cx)
                        .color(clear)
                        .foreground(rgb(if selected { TEXT } else { MUTED }).into())
                        .hover(clear)
                        .active(rgb(SEGMENT).into()),
                )
                .selected(selected)
                .disabled(self.client.is_none())
                .flex_auto()
                .px_2()
                .h(px(44.))
                .rounded(brick::CORNER)
                .label(readable_status(next))
                .on_click(cx.listener(move |this, _, _, cx| {
                    haptics::impact(Impact::Light, 0.5);
                    if let Some(detail) = &mut this.tasks.detail {
                        detail.status_open = false;
                    }
                    this.edit_phone_detail(cx, |fields| fields.status = next);
                }))
            }))
    }

    fn phone_detail_fields(
        &self,
        detail: &TaskDetail,
        fields: &TaskFields,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        let today = Local::now().date_naive();
        let none = || ("None".to_owned(), MUTED);
        let due = if fields.target_date.is_empty() {
            none()
        } else {
            let late = !fields.status.is_closed()
                && chrono::NaiveDate::parse_from_str(&fields.target_date, "%Y-%m-%d")
                    .is_ok_and(|date| date < today);
            (
                date_label(&fields.target_date, today),
                if late { DANGER } else { ACCENT_HOVER },
            )
        };
        let time = if fields.target_time.is_empty() {
            none()
        } else {
            (fields.target_time.clone(), ACCENT_HOVER)
        };
        let deadline = match deadline(fields) {
            "" => none(),
            date => {
                let late = !fields.status.is_closed()
                    && date.parse::<chrono::NaiveDate>().is_ok_and(|d| d < today);
                (
                    date_label(date, today),
                    if late { DANGER } else { ACCENT_HOVER },
                )
            }
        };
        let group = match group(fields) {
            "" => ("Inbox".to_owned(), MUTED),
            name => (name.to_owned(), TEXT_SECONDARY),
        };
        let tags = fields
            .tags
            .iter()
            .filter(|tag| !is_reserved(tag))
            .map(|tag| format!("#{tag}"))
            .collect::<Vec<_>>();
        let tags = if tags.is_empty() {
            none()
        } else {
            (tags.join(" "), TEXT_SECONDARY)
        };
        let people = fields
            .people_ids
            .iter()
            .filter_map(|id| library.note_by_id(id).map(|note| note.title.clone()))
            .collect::<Vec<_>>();
        let people = if people.is_empty() {
            none()
        } else {
            (people.join(", "), TEXT_SECONDARY)
        };
        let estimate = match fields.estimate_minutes {
            0 => none(),
            minutes => (estimate_label(minutes), TEXT_SECONDARY),
        };
        if !detail.expanded {
            let links = [
                (DetailRow::Due, "Due", due),
                (DetailRow::Time, "at", time),
                (DetailRow::Estimate, "Allow", estimate),
                (DetailRow::People, "With", people),
            ];
            let mut fields_card = self
                .brick
                .slab()
                .flex()
                .flex_col()
                .flex_none()
                .px_3()
                .py_2();
            let mut sentence = div().flex().flex_wrap().items_center().gap_x_2();
            for (row, lead, (word, color)) in links {
                let value = match (row, word.as_str()) {
                    (DetailRow::Due, "None") => "Set date".into(),
                    (DetailRow::Time, "None") => "Set time".into(),
                    (DetailRow::Estimate, "None") => "Set duration".into(),
                    (DetailRow::People, "None") => "Add people".into(),
                    _ => word,
                };
                let unset = color == MUTED;
                let label = if unset {
                    value.clone()
                } else {
                    format!("{lead} {value}")
                };
                sentence = sentence.child(
                    div()
                        .id(SharedString::from(format!("phone-phrase-{row:?}")))
                        .debug_selector(move || format!("phone-detail-row-{row:?}"))
                        .role(gpui::Role::Button)
                        .aria_label(label.clone())
                        .min_h(px(44.))
                        .min_w(px(44.))
                        .max_w_full()
                        .flex()
                        .items_center()
                        .rounded(brick::CORNER)
                        .when(detail.open == Some(row), |link| link.bg(rgb(ACTIVE)))
                        .when(!unset, |link| {
                            link.child(div().text_color(rgb(QUIET)).child(format!("{lead} ")))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(if color == DANGER { DANGER } else { TEXT }))
                                .child(value),
                        )
                        .when(self.client.is_some(), |link| {
                            link.cursor_pointer()
                                .active(|link| link.bg(rgb(ACTIVE)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.focus_shell(window, cx);
                                    if let Some(detail) = &mut this.tasks.detail {
                                        detail.open = (detail.open != Some(row)).then_some(row);
                                        detail.status_open = false;
                                    }
                                    cx.notify();
                                }))
                        }),
                );
            }
            fields_card = fields_card.child(sentence);
            if let Some(row) = detail.open {
                fields_card =
                    fields_card.child(self.phone_detail_editor(row, detail, fields, library, cx));
            }
            return fields_card;
        }
        let rows = [
            (DetailRow::Due, "calendar", "Due", due),
            (DetailRow::Time, "time", "Time", time),
            (
                DetailRow::Deadline,
                "warning-sign",
                "Final deadline",
                deadline,
            ),
            (
                DetailRow::Repeat,
                "repeat",
                "Repeat",
                (
                    super::super::form::repeat_label(fields.recurrence).into(),
                    if fields.recurrence.is_some() {
                        ACCENT_HOVER
                    } else {
                        MUTED
                    },
                ),
            ),
            (
                DetailRow::Reminder,
                "stopwatch",
                "Reminder",
                (
                    super::super::form::reminder_label(fields.reminder_minutes),
                    if fields.reminder_minutes.is_some() {
                        ACCENT_HOVER
                    } else {
                        MUTED
                    },
                ),
            ),
            (DetailRow::Group, "folder-close", "Group", group),
            (DetailRow::Tags, "tag", "Tags", tags),
            (DetailRow::People, "people", "People", people),
            (DetailRow::Estimate, "stopwatch", "Estimate", estimate),
        ];
        let mut card = card();
        for (index, (row, icon_name, label, (value, color))) in rows.into_iter().enumerate() {
            if index > 0 {
                card = card.child(divider());
            }
            let open = detail.open == Some(row);
            card = card.child(self.phone_detail_row(row, icon_name, label, value, color, open, cx));
            if open {
                card = card.child(self.phone_detail_editor(row, detail, fields, library, cx));
            }
        }
        card
    }

    #[allow(clippy::too_many_arguments)]
    fn phone_detail_row(
        &self,
        row: DetailRow,
        icon_name: &'static str,
        label: &'static str,
        value: String,
        color: u32,
        open: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let editable = self.client.is_some();
        div()
            .id(SharedString::from(format!("phone-detail-row-{row:?}")))
            .debug_selector(move || format!("phone-detail-row-{row:?}"))
            .h(px(ROW))
            .px_4()
            .flex()
            .items_center()
            .gap_3()
            .when(editable, |row| {
                row.cursor_pointer().active(|row| row.bg(rgb(HOVER)))
            })
            .when(editable, |this| {
                this.on_click(cx.listener(move |this, _, window, cx| {
                    this.focus_shell(window, cx);
                    if let Some(detail) = this.tasks.detail.as_mut() {
                        detail.open = (detail.open != Some(row)).then_some(row);
                    }
                    cx.notify();
                }))
            })
            .child(icon(icon_name, 18, MUTED))
            .child(div().flex_1().text_color(rgb(TEXT)).child(label))
            .child(
                div()
                    .max_w(px(190.))
                    .truncate()
                    .text_sm()
                    .text_color(rgb(color))
                    .child(value),
            )
            .child(motion::disclosure(open, 16, MUTED))
    }

    fn phone_detail_checklist(
        &self,
        task: &Task,
        selection: &SelectedTask,
        cx: &mut Context<Self>,
    ) -> Div {
        let busy = self.tasks.busy.contains(&task.id) || self.client.is_none();
        let complete = task.subtasks.iter().filter(|item| item.completed).count();
        let mut card = card();
        for (index, item) in task.subtasks.iter().enumerate() {
            if index > 0 {
                card = card.child(divider());
            }
            let (toggle, remove) = (
                (task.id.clone(), item.id.clone()),
                (task.id.clone(), item.id.clone()),
            );
            card = card.child(
                div()
                    .min_h(px(ROW))
                    .pl_1()
                    .pr_1()
                    .flex()
                    .items_center()
                    .child(
                        Button::new(SharedString::from(format!("phone-checklist-{}", item.id)))
                            .ghost()
                            .rounded(brick::CORNER)
                            .w(px(44.))
                            .h(px(44.))
                            .flex_none()
                            .disabled(busy)
                            .accessibility_label(if item.completed {
                                format!("Mark {} as not done", item.title)
                            } else {
                                format!("Complete {}", item.title)
                            })
                            .child(status_mark(
                                if item.completed {
                                    TaskStatus::Done
                                } else {
                                    TaskStatus::Todo
                                },
                                None,
                                22.,
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                haptics::impact(Impact::Light, 0.6);
                                this.toggle_subtask(toggle.0.clone(), toggle.1.clone(), cx);
                            })),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .py_2()
                            .text_color(rgb(if item.completed { MUTED } else { TEXT }))
                            .when(item.completed, |title| title.line_through())
                            .child(item.title.clone()),
                    )
                    .child(
                        Button::new(SharedString::from(format!(
                            "phone-checklist-remove-{}",
                            item.id
                        )))
                        .ghost()
                        .rounded(brick::CORNER)
                        .w(px(40.))
                        .h(px(40.))
                        .flex_none()
                        .disabled(busy)
                        .accessibility_label(format!("Remove {}", item.title))
                        .child(icon("small-cross", 16, MUTED))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.mutate_task(
                                remove.0.clone(),
                                TaskCommand::RemoveSubtask {
                                    subtask_id: remove.1.clone(),
                                },
                                cx,
                            );
                        })),
                    ),
            );
        }
        if !task.subtasks.is_empty() {
            card = card.child(divider());
        }
        // Return adds the item and leaves the field ready for the next.
        card = card.child(
            div()
                .h(px(ROW))
                .px_4()
                .flex()
                .items_center()
                .gap_3()
                .child(icon("plus", 18, ACCENT_HOVER))
                .child(div().flex_1().min_w_0().child(selection.checklist.clone())),
        );
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .px_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(div().text_color(rgb(MUTED)).child("Checklist"))
                    .when(!task.subtasks.is_empty(), |heading| {
                        heading.child(
                            div()
                                .text_color(rgb(MUTED))
                                .child(format!("{complete} of {}", task.subtasks.len())),
                        )
                    }),
            )
            .child(card)
    }

    fn phone_detail_actions(&self, task: &Task, cx: &mut Context<Self>) -> Div {
        let note = Route::Note(task.note_id.clone());
        let id = task.id.clone();
        let today = Local::now().date_naive();
        let footnote = match DateGroup::for_task(task, today) {
            DateGroup::Completed if !task.completed_at.is_empty() => {
                format!("Completed {}", short_date(&task.completed_at))
            }
            _ if !task.created_at.is_empty() => {
                format!("Created {}", short_date(&task.created_at))
            }
            _ => due_label(task, today),
        };
        let action = |id: &'static str, name: &'static str, label: &'static str, color: u32| {
            div()
                .id(id)
                .h(px(ROW))
                .px_4()
                .flex()
                .items_center()
                .gap_3()
                .cursor_pointer()
                .active(|row| row.bg(rgb(HOVER)))
                .child(icon(name, 18, color))
                .child(div().text_color(rgb(color)).child(label))
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                card()
                    .child(
                        action(
                            "phone-detail-open-note",
                            "document",
                            "Open note",
                            ACCENT_HOVER,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.follow_reader_route(note.clone(), None, window, cx);
                            },
                        )),
                    )
                    .when(self.client.is_some(), |card| {
                        card.child(divider()).child(
                            action("phone-detail-delete", "trash", "Delete task", DANGER).on_click(
                                cx.listener(move |this, _, window: &mut Window, cx| {
                                    this.delete_from_phone_detail(id.clone(), window, cx);
                                }),
                            ),
                        )
                    }),
            )
            .child(
                div()
                    .px_1()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(footnote),
            )
    }

    /// Leaves the screen and deletes the task, which a toast can restore.
    fn delete_from_phone_detail(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_phone_detail_text(cx);
        if self.tasks.busy.contains(&id) || self.tasks.drafts.contains_key(&id) {
            self.tasks.notice = Some("Finish saving this task before deleting it.".into());
            return;
        }
        self.tasks.detail = None;
        self.phone_pop(window, cx);
        self.request_delete_task(id, cx);
    }
}

/// The day part of a stored timestamp, as a short date.
fn short_date(stamp: &str) -> String {
    let day = stamp.get(..10).unwrap_or(stamp);
    date_label(day, Local::now().date_naive())
}

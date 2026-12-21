//! Task details and focused edits use the same revision-checked draft as the full form.
use gpui::{AnyElement, Role};
use gpui_kit::component::checkbox::Checkbox;

use super::*;
use crate::ui::tasks::{
    PanelLayout,
    browser::{due_color, progress},
    presentation::due_label,
    relations::waiting_label,
    status_color,
};

impl CastleApp {
    pub(in crate::ui::tasks) fn render_task_panel(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let selection = self.tasks.selected.as_ref();
        let task =
            selection.and_then(|selected| library.tasks.iter().find(|task| task.id == selected.id));
        if let Some(form) = self.tasks.form.as_ref()
            && (!matches!(form.mode, FormMode::Inline(_)) || task.is_none())
        {
            return Some(self.render_task_form(form, library, PanelLayout::Sidebar, cx));
        }
        Some(self.render_task_inspector(task?, selection?, PanelLayout::Sidebar, cx))
    }

    pub(in crate::ui::tasks) fn render_task_inspector(
        &self,
        task: &Task,
        selection: &SelectedTask,
        layout: PanelLayout,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let title = task.title.clone();
        let editable =
            self.client.is_some() && !self.tasks_busy(&task.id) && !self.task_form_edits(&task.id);
        let today = Local::now().date_naive();
        let estimate = if task.estimate_minutes == 0 {
            "Set estimate".to_owned()
        } else {
            format!("{} min", task.estimate_minutes)
        };
        let date = if task.target_date.is_empty() {
            "Set due date".to_owned()
        } else {
            due_label(task, today)
        };
        let open = Route::Note(task.note_id.clone());
        let tasks = self
            .library_state
            .snapshot()
            .map_or(&[][..], |library| library.tasks.as_slice());
        let details = div()
            .id(SharedString::from(format!("task-detail-{}", task.id)))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        self.inspect_field(
                            task,
                            InspectorField::Title,
                            editable,
                            div()
                                .flex()
                                .items_start()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_xl()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(title),
                                )
                                .when(editable, |row| row.child(icon("edit", 14, MUTED))),
                            cx,
                        ),
                    )
                    .when_some(waiting_label(tasks, task), |content, label| {
                        content.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_sm()
                                .text_color(rgb(WAITING))
                                .child(icon("time", 14, WAITING))
                                .child(div().min_w_0().flex_1().child(label)),
                        )
                    })
                    .when(!task.description.is_empty(), |content| {
                        content.child(
                            div()
                                .text_sm()
                                .line_height(px(20.))
                                .text_color(rgb(TEXT_SECONDARY))
                                .child(task.description.clone()),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(property_label("Status"))
                                    .child(self.inspector_status(task, editable, cx)),
                            )
                            .child(self.inspect_field(
                                task,
                                InspectorField::Schedule,
                                editable,
                                property_row("Due", date, due_color(task, today)),
                                cx,
                            ))
                            .child(self.inspect_field(
                                task,
                                InspectorField::Estimate,
                                editable,
                                property_row(
                                    "Estimate",
                                    estimate,
                                    if task.estimate_minutes == 0 {
                                        MUTED
                                    } else {
                                        TEXT_SECONDARY
                                    },
                                ),
                                cx,
                            )),
                    )
                    .child(self.inspector_checklist(task, selection, editable, cx))
                    .child(self.render_inspector_relations(task, tasks, cx))
                    .children(
                        inspector_metadata(task)
                            .into_iter()
                            .filter(|(_, value)| !value.is_empty())
                            .map(|(label, value)| property_row(label, value, TEXT_SECONDARY)),
                    ),
            );
        task_panel("task-inspector", layout)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("open-task-note")
                            .small()
                            .ghost()
                            .label("Open note")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.follow_reader_route(open.clone(), None, window, cx)
                            })),
                    )
                    .child(div().flex_1())
                    .child(self.inspector_actions(task, editable, cx))
                    .when(layout == PanelLayout::Sidebar, |row| {
                        row.child(
                            Button::new("close-task-inspector")
                                .small()
                                .ghost()
                                .child(icon("cross", 14, MUTED))
                                .accessibility_label("Close task details")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if this.can_leave_task_form(cx) {
                                        this.tasks.form = None;
                                        this.tasks.relation_picker = None;
                                        this.tasks.selected = None;
                                        this.task_list_focus.focus(window, cx);
                                        cx.notify();
                                    }
                                })),
                        )
                    }),
            )
            .child(details)
    }

    fn inspect_field(
        &self,
        task: &Task,
        field: InspectorField,
        editable: bool,
        content: Div,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (id, label, index) = match field {
            InspectorField::Title => ("task-edit-title", "Edit title", 0),
            InspectorField::Schedule => ("task-edit-due", "Edit due date and time", 2),
            InspectorField::Estimate => ("task-edit-estimate", "Edit estimate in minutes", 5),
        };
        if let Some(form) = self
            .tasks
            .form
            .as_ref()
            .filter(|form| form.mode == FormMode::Inline(field))
        {
            return div()
                .flex()
                .flex_col()
                .gap_2()
                .child(property_label(FIELDS[index].1))
                .child(form.input(index, cx))
                .when(field == InspectorField::Schedule, |row| {
                    row.child(self.task_date_choices(cx))
                        .child(property_label("Due time"))
                        .child(form.input(3, cx))
                })
                .when_some(form.error.as_ref(), |row, error| {
                    row.child(form_error(error))
                })
                .child(self.task_form_actions(form, cx))
                .into_any_element();
        }
        if !editable {
            return content.into_any_element();
        }
        let task_id = task.id.clone();
        content
            .id(id)
            .debug_selector(move || id.to_owned())
            .role(Role::Button)
            .aria_label(label)
            .tab_index(0)
            .cursor_pointer()
            .rounded_sm()
            .hover(|s| s.bg(rgb(HOVER)))
            .focus(|s| s.bg(rgb(ACTIVE)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.start_task_form(Some(&task_id), FormMode::Inline(field), window, cx);
            }))
            .into_any_element()
    }

    fn inspector_status(
        &self,
        task: &Task,
        editable: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let status = task.status;
        let id = task.id.clone();
        let app = cx.weak_entity();
        Button::new("inspector-status")
            .ghost()
            .small()
            .child(icon("circle", 11, status_color(status)))
            .label(readable_status(status))
            .dropdown_caret(true)
            .accessibility_label(format!("Status, {}", readable_status(status)))
            .disabled(!editable)
            .dropdown_menu(move |menu, _, _| {
                TASK_STATUSES.into_iter().fold(menu, |menu, next| {
                    let app = app.clone();
                    let id = id.clone();
                    menu.item(
                        PopupMenuItem::new(readable_status(next))
                            .checked(status == next)
                            .on_click(move |_, _, cx| {
                                if next != status {
                                    let _ = app.update(cx, |view, cx| {
                                        view.change_task_status(id.clone(), next, cx)
                                    });
                                }
                            }),
                    )
                })
            })
    }

    fn inspector_actions(
        &self,
        task: &Task,
        editable: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let app = cx.weak_entity();
        let id = task.id.clone();
        let confirm = self.tasks.pending_delete.as_deref() == Some(id.as_str());
        Button::new("task-actions")
            .ghost()
            .small()
            .disabled(!editable)
            .child(icon("more", 16, TEXT_SECONDARY))
            .accessibility_label("Task actions")
            .dropdown_menu(move |menu, _, _| {
                let (edit, delete) = (app.clone(), app.clone());
                let (edit_id, delete_id) = (id.clone(), id.clone());
                menu.item(
                    PopupMenuItem::new("Edit task…").on_click(move |_, window, cx| {
                        let _ = edit.update(cx, |view, cx| {
                            view.open_task_form(Some(&edit_id), window, cx)
                        });
                    }),
                )
                .separator()
                .item(
                    PopupMenuItem::new(if confirm {
                        "Confirm move to Trash"
                    } else {
                        "Move to Trash…"
                    })
                    .danger()
                    .on_click(move |_, _, cx| {
                        let _ = delete.update(cx, |view, cx| {
                            view.request_delete_task(delete_id.clone(), cx)
                        });
                    }),
                )
            })
    }

    fn inspector_checklist(
        &self,
        task: &Task,
        selection: &SelectedTask,
        editable: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .pt_3()
            .border_t_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .mb_1()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Checklist"),
                    )
                    .when_some(progress(task), |row, count| {
                        row.child(div().text_xs().text_color(rgb(MUTED)).child(count))
                    }),
            )
            .children(task.subtasks.iter().map(|item| {
                let task_id = task.id.clone();
                let item_id = item.id.clone();
                let app = cx.weak_entity();
                let remove_task = task_id.clone();
                let remove_item = item_id.clone();
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .min_h(self.metrics().task_relation_row)
                    .child(
                        Checkbox::new(SharedString::from(format!("inspector-toggle-{item_id}")))
                            .checked(item.completed)
                            .disabled(!editable)
                            .accessibility_label(item.title.clone())
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .text_sm()
                                    .line_height(px(19.))
                                    .when(item.completed, |title| {
                                        title.line_through().text_color(rgb(MUTED))
                                    })
                                    .child(item.title.clone()),
                            )
                            .on_change(cx.listener(move |this, _, _, cx| {
                                this.toggle_subtask(task_id.clone(), item_id.clone(), cx)
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("checklist-options-{}", item.id)))
                            .ghost()
                            .small()
                            .disabled(!editable)
                            .child(icon("more", 14, MUTED))
                            .accessibility_label(format!("Actions for {}", item.title))
                            .dropdown_menu(move |menu, _, _| {
                                let app = app.clone();
                                let task_id = remove_task.clone();
                                let subtask_id = remove_item.clone();
                                menu.item(
                                    PopupMenuItem::new("Remove checklist item")
                                        .danger()
                                        .on_click(move |_, _, cx| {
                                            let _ = app.update(cx, |view, cx| {
                                                view.mutate_task(
                                                    task_id.clone(),
                                                    TaskCommand::RemoveSubtask {
                                                        subtask_id: subtask_id.clone(),
                                                    },
                                                    cx,
                                                )
                                            });
                                        }),
                                )
                            }),
                    )
            }))
            .when(editable, |section| {
                section.child(
                    div()
                        .flex()
                        .items_center()
                        .mt_1()
                        .gap_2()
                        .child(div().min_w_0().flex_1().child(selection.checklist.clone()))
                        .child(
                            Button::new("submit-task-checklist")
                                .small()
                                .ghost()
                                .label("Add")
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.add_task_checklist_item(cx)),
                                ),
                        ),
                )
            })
    }
}

fn property_label(text: &'static str) -> Div {
    div()
        .flex_none()
        .text_xs()
        .text_color(rgb(MUTED))
        .child(text)
}

fn property_row(label: &'static str, value: String, color: u32) -> Div {
    div()
        .min_h(px(28.))
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(property_label(label))
        .child(
            div()
                .min_w_0()
                .text_right()
                .text_size(px(13.))
                .text_color(rgb(color))
                .child(value),
        )
}

use anyhow::{Context as _, Result, ensure};
use castle_runtime::{
    AppSnapshot, CreateTaskInput, MutateTaskInput, Task, TaskCommand, TaskFields, TaskStatus,
};
use chrono::{Local, NaiveDate, NaiveTime};
use gpui::{
    App, Context, Div, Entity, Focusable, FontWeight, SharedString, Stateful, Window, div,
    prelude::*, px, rgb,
};

use super::{
    CastleApp, TASK_STATUSES,
    presentation::{
        DEADLINE_TAG as DEADLINE, GROUP_TAG as GROUP, PERSONAL, TaskGroup, tag_value, workspace_id,
    },
};
use crate::{
    route::Route,
    theme::*,
    ui::{
        library_creation::button,
        text_input::{TextInput, TextInputKind},
    },
};

const FIELDS: [(&str, &str, &str); 8] = [
    ("task-title", "Title", "Task title"),
    ("task-description", "Description", ""),
    ("task-date", "Due date", "YYYY-MM-DD"),
    ("task-time", "Due time", "HH:MM"),
    ("task-deadline", "Final deadline", "YYYY-MM-DD"),
    ("task-estimate", "Estimate (minutes)", "0"),
    ("task-tags", "Tags", "important, errands"),
    ("task-group", "Group", "Inbox"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Picker {
    Projects,
    People,
}

pub(super) struct TaskForm {
    original: [String; FIELDS.len()],
    inputs: [Entity<TextInput>; FIELDS.len()],
    original_choices: (TaskStatus, String, Vec<String>),
    status: TaskStatus,
    project: String,
    people: Vec<String>,
    editing: Option<(String, String)>,
    picker: Option<Picker>,
    pub(super) busy: bool,
    error: Option<String>,
}

impl TaskForm {
    fn new(
        fields: TaskFields,
        editing: Option<(String, String)>,
        cx: &mut Context<CastleApp>,
    ) -> Self {
        let original = [
            fields.title,
            fields.description,
            fields.target_date,
            fields.target_time,
            reserved_value(&fields.tags, DEADLINE),
            if fields.estimate_minutes == 0 {
                String::new()
            } else {
                fields.estimate_minutes.to_string()
            },
            fields
                .tags
                .iter()
                .filter(|tag| !is_reserved(tag))
                .cloned()
                .collect::<Vec<_>>()
                .join(", "),
            reserved_value(&fields.tags, GROUP),
        ];
        let inputs = std::array::from_fn(|index| {
            let (id, _, placeholder) = FIELDS[index];
            let input = cx.new(|cx| {
                let kind = if id == "task-description" {
                    TextInputKind::Editor
                } else {
                    TextInputKind::FormField(id)
                };
                let mut input = TextInput::new(cx, kind, placeholder);
                input.set_text(&original[index], cx);
                input
            });
            cx.observe(&input, |_, _, cx| cx.notify()).detach();
            input
        });
        Self {
            original,
            inputs,
            original_choices: (
                fields.status,
                fields.project_id.clone(),
                fields.people_ids.clone(),
            ),
            status: fields.status,
            project: fields.project_id,
            people: fields.people_ids,
            editing,
            picker: None,
            busy: false,
            error: None,
        }
    }

    fn dirty(&self, cx: &App) -> bool {
        let (status, project, people) = &self.original_choices;
        self.status != *status
            || self.project != *project
            || self.people != *people
            || self
                .inputs
                .iter()
                .zip(&self.original)
                .any(|(input, original)| input.read(cx).text() != original)
    }

    fn fields(&self, cx: &App) -> Result<TaskFields> {
        parse_fields(
            self.inputs
                .each_ref()
                .map(|input| input.read(cx).text().trim()),
            self.status,
            self.project.clone(),
            self.people.clone(),
        )
    }
}

pub(super) struct SelectedTask {
    pub(super) id: String,
    checklist: Entity<TextInput>,
}

impl SelectedTask {
    pub(super) fn new(id: String, cx: &mut Context<CastleApp>) -> Self {
        Self {
            id,
            checklist: cx.new(|cx| {
                TextInput::new(
                    cx,
                    TextInputKind::FormField("task-new-checklist"),
                    "Add checklist item",
                )
            }),
        }
    }

    pub(super) fn clear_checklist_title(&self, title: &str, cx: &mut Context<CastleApp>) {
        if self.checklist.read(cx).text().trim() == title {
            self.checklist.update(cx, |input, cx| input.clear(cx));
        }
    }
}

impl CastleApp {
    pub(super) fn task_form_edits(&self, id: &str) -> bool {
        self.tasks
            .form
            .as_ref()
            .and_then(|form| form.editing.as_ref())
            .is_some_and(|(task_id, _)| task_id == id)
    }

    pub(in crate::ui) fn task_has_unsaved(&self, cx: &App) -> bool {
        self.tasks
            .form
            .as_ref()
            .is_some_and(|form| form.busy || form.dirty(cx))
    }

    pub(in crate::ui) fn can_leave_task_form(&mut self, cx: &mut Context<Self>) -> bool {
        if self.task_has_unsaved(cx) {
            if let Some(form) = self.tasks.form.as_mut() {
                form.error = Some(
                    if form.busy {
                        "Wait for the task save to finish."
                    } else {
                        "Save or cancel task edits before leaving."
                    }
                    .into(),
                );
            }
            cx.notify();
            return false;
        }
        true
    }

    pub(super) fn select_task(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.can_leave_task_form(cx) {
            return false;
        }
        self.tasks.form = None;
        if self
            .tasks
            .selected
            .as_ref()
            .is_none_or(|selected| selected.id != id)
        {
            self.tasks.selected = Some(SelectedTask::new(id.to_owned(), cx));
        }
        self.focus_shell(window, cx);
        cx.notify();
        true
    }

    pub(super) fn open_task_form(
        &mut self,
        task_id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_leave_task_form(cx) || self.client.is_none() {
            return;
        }
        let (fields, editing) = if let Some(id) = task_id {
            let Some(library) = self.library_state.snapshot() else {
                return;
            };
            let Some(task) = library.tasks.iter().find(|task| task.id == id) else {
                return;
            };
            let Some(revision) = library.task_source_revision(&task.note_id) else {
                return;
            };
            if self.tasks.busy.contains(id) {
                return;
            }
            (
                fields_from_task(task),
                Some((task.id.clone(), revision.to_owned())),
            )
        } else {
            let workspace = self
                .library_state
                .snapshot()
                .map_or(PERSONAL, |library| self.task_workspace(library));
            let project_id = if workspace == PERSONAL {
                String::new()
            } else {
                workspace.to_owned()
            };
            let status = if self.tasks.group == TaskGroup::Completed {
                TaskStatus::Done
            } else {
                TaskStatus::Todo
            };
            let target_date = if self.tasks.group == TaskGroup::Today {
                Local::now().date_naive().to_string()
            } else {
                String::new()
            };
            let tags = match &self.tasks.group {
                TaskGroup::Custom(name) => vec![format!("{GROUP}{name}")],
                _ => Vec::new(),
            };
            (
                TaskFields {
                    title: String::new(),
                    description: String::new(),
                    target_date,
                    target_time: String::new(),
                    estimate_minutes: 0,
                    project_id,
                    people_ids: Vec::new(),
                    tags,
                    status,
                },
                None,
            )
        };
        let form = TaskForm::new(fields, editing, cx);
        window.focus(&form.inputs[0].focus_handle(cx), cx);
        self.tasks.form = Some(form);
        cx.notify();
    }

    pub(in crate::ui) fn submit_task_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submit_project_tab_if_focused(window, cx) {
            return;
        }
        if self
            .tasks
            .group_draft
            .as_ref()
            .is_some_and(|input| input.focus_handle(cx).is_focused(window))
        {
            self.submit_task_group(cx);
            return;
        }
        let Some(form) = self.tasks.form.as_mut() else {
            self.add_task_checklist_item(cx);
            return;
        };
        if form.busy {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let fields = match form.fields(cx) {
            Ok(fields) => fields,
            Err(error) => {
                form.error = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        let editing = form.editing.clone();
        if let Some((id, _)) = &editing
            && !self.tasks.busy.insert(id.clone())
        {
            return;
        }
        form.busy = true;
        form.error = None;
        let epoch = client.epoch();
        let task = cx.background_executor().spawn(async move {
            match editing {
                Some((task_id, revision)) => client.mutate_task_at_revision(
                    MutateTaskInput {
                        task_id,
                        command: TaskCommand::Update { fields },
                    },
                    Some(revision),
                ),
                None => client.create_task(CreateTaskInput { fields }),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                let Some(form) = this.tasks.form.as_mut() else {
                    return;
                };
                if let Some((id, _)) = &form.editing {
                    this.tasks.busy.remove(id);
                }
                match result {
                    Ok(saved) => {
                        this.tasks.form = None;
                        let workspace = workspace_id(&saved.task);
                        let workspace = (workspace != PERSONAL).then(|| workspace.to_owned());
                        if this.tasks.workspace != workspace
                            || !this
                                .tasks
                                .group
                                .matches(&saved.task, Local::now().date_naive())
                        {
                            this.tasks.group = TaskGroup::All;
                        }
                        this.tasks.workspace = workspace;
                        this.tasks.filter = None;
                        this.task_search_input
                            .update(cx, |input, cx| input.clear(cx));
                        this.tasks.selected = Some(SelectedTask::new(saved.task.id, cx));
                        this.focus_shell(window, cx);
                    }
                    Err(error) => {
                        form.busy = false;
                        form.error = Some(format!("{error:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn render_task_form(
        &self,
        form: &TaskForm,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let metrics = form.inputs.iter().enumerate().map(|(index, input)| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(TEXT_SECONDARY))
                        .child(FIELDS[index].1),
                )
                .child(if form.busy {
                    div()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .child(input.read(cx).text().to_owned())
                } else {
                    div()
                        .h(px(if index == 1 { 95. } else { 28. }))
                        .child(input.clone())
                })
        });
        task_panel("task-form-panel")
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(
                if form.editing.is_some() {
                    "Edit task"
                } else {
                    "Create task"
                },
            ))
            .when_some(form.error.as_ref(), |panel, error| {
                panel.child(div().text_sm().text_color(rgb(DANGER)).child(error.clone()))
            })
            .children(metrics)
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(TEXT_SECONDARY))
                    .child("Status"),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .children(TASK_STATUSES.map(|status| {
                        button(status.as_str(), readable_status(status))
                            .when(form.status == status, |button| button.bg(rgb(ACTIVE)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(form) = this.editable_task_form() {
                                    form.status = status;
                                    cx.notify();
                                }
                            }))
                    })),
            )
            .child(self.render_task_relations(form, library, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        button(
                            "submit-task-form",
                            if form.busy { "Saving…" } else { "Save task" },
                        )
                        .on_click(
                            cx.listener(|this, _, window, cx| this.submit_task_form(window, cx)),
                        ),
                    )
                    .when(!form.busy, |row| {
                        row.child(button("cancel-task-form", "Cancel").on_click(cx.listener(
                            |this, _, window, cx| {
                                this.close_task_overlays(cx);
                                this.focus_shell(window, cx);
                            },
                        )))
                    }),
            )
    }

    fn editable_task_form(&mut self) -> Option<&mut TaskForm> {
        self.tasks.form.as_mut().filter(|form| !form.busy)
    }

    fn render_task_relations(
        &self,
        form: &TaskForm,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        let project_label = library
            .projects
            .iter()
            .find(|project| project.id == form.project)
            .map_or("Personal task", |project| project.title.as_str());
        let people_label = form
            .people
            .iter()
            .filter_map(|id| library.note_by_id(id).map(|note| note.title.as_str()))
            .collect::<Vec<_>>()
            .join(", ");
        let mut section = div().flex().flex_col().gap_2();
        for (picker, id, label, value) in [
            (Picker::Projects, "task-project", "Project", project_label),
            (
                Picker::People,
                "task-people",
                "People",
                if people_label.is_empty() {
                    "No people"
                } else {
                    &people_label
                },
            ),
        ] {
            section = section.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        button(id, label).on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(form) = this.editable_task_form() {
                                form.picker = (form.picker != Some(picker)).then_some(picker);
                                cx.notify();
                            }
                        })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(TEXT_SECONDARY))
                            .child(value.to_owned()),
                    ),
            );
            if form.picker == Some(picker) {
                let choices: Vec<_> = match picker {
                    Picker::Projects => std::iter::once(("", "Personal task"))
                        .chain(
                            library
                                .projects
                                .iter()
                                .map(|project| (project.id.as_str(), project.title.as_str())),
                        )
                        .collect(),
                    Picker::People => library
                        .notes
                        .iter()
                        .filter(|note| note.section == "people")
                        .map(|note| (note.id.as_str(), note.title.as_str()))
                        .collect(),
                };
                section = section.child(
                    div()
                        .id("task-relation-options")
                        .max_h(px(185.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(choices.into_iter().map(|(value, title)| {
                            let selected = match picker {
                                Picker::Projects => form.project == value,
                                Picker::People => form.people.iter().any(|id| id == value),
                            };
                            let value = value.to_owned();
                            div()
                                .id(SharedString::from(format!("task-choice-{value}")))
                                .tab_index(0)
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .text_sm()
                                .when(selected, |row| row.bg(rgb(ACTIVE)))
                                .hover(|row| row.bg(rgb(HOVER)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(form) = this.editable_task_form() {
                                        match picker {
                                            Picker::Projects => {
                                                form.project.clone_from(&value);
                                                form.picker = None;
                                            }
                                            Picker::People => {
                                                if let Some(index) =
                                                    form.people.iter().position(|id| id == &value)
                                                {
                                                    form.people.remove(index);
                                                } else {
                                                    form.people.push(value.clone());
                                                }
                                            }
                                        }
                                        cx.notify();
                                    }
                                }))
                                .child(title.to_owned())
                        })),
                );
            }
        }
        section
    }

    pub(super) fn render_task_inspector(
        &self,
        task: &Task,
        selection: &SelectedTask,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let open = Route::Note(task.note_id.clone());
        let edit = task.id.clone();
        let busy = self.tasks.busy.contains(&task.id);
        task_panel("task-inspector")
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(task.title.clone()),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button("edit-task-inspector", "Edit task").on_click(cx.listener(
                            move |this, _, window, cx| this.open_task_form(Some(&edit), window, cx),
                        )),
                    )
                    .child(button("open-task-note", "Open note").on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.follow_reader_route(open.clone(), None, window, cx)
                        },
                    )))
                    .child(
                        button("close-task-inspector", "Close").on_click(cx.listener(
                            |this, _, window, cx| {
                                this.close_task_overlays(cx);
                                this.focus_shell(window, cx);
                            },
                        )),
                    )
                    .child(self.task_delete_button(&task.id, busy, cx)),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(readable_status(task.status)),
            )
            .when(!task.target_date.is_empty(), |panel| {
                panel.child(
                    div().text_sm().child(
                        format!("Due {} {}", task.target_date, task.target_time)
                            .trim_end()
                            .to_owned(),
                    ),
                )
            })
            .children(
                inspector_metadata(task)
                    .into_iter()
                    .filter_map(|(label, value)| {
                        (!value.is_empty()).then(|| {
                            div()
                                .flex()
                                .justify_between()
                                .gap_3()
                                .text_xs()
                                .child(div().text_color(rgb(MUTED)).child(label))
                                .child(div().text_right().child(value))
                        })
                    }),
            )
            .when(!task.description.is_empty(), |panel| {
                panel.child(div().text_sm().child(task.description.clone()))
            })
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Checklist"),
            )
            .children(task.subtasks.iter().map(|subtask| {
                let toggle_task = task.id.clone();
                let toggle_item = subtask.id.clone();
                let remove_task = task.id.clone();
                let remove_item = subtask.id.clone();
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(self.task_action_button(
                        format!("inspector-toggle-{}", subtask.id),
                        if subtask.completed { "Done" } else { "To do" },
                        !busy,
                        move |this, cx| {
                            this.toggle_subtask(toggle_task.clone(), toggle_item.clone(), cx)
                        },
                        cx,
                    ))
                    .child(div().flex_1().text_sm().child(subtask.title.clone()))
                    .child(self.task_action_button(
                        format!("inspector-remove-{}", subtask.id),
                        "Remove",
                        !busy,
                        move |this, cx| {
                            this.mutate_task(
                                remove_task.clone(),
                                TaskCommand::RemoveSubtask {
                                    subtask_id: remove_item.clone(),
                                },
                                cx,
                            )
                        },
                        cx,
                    ))
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(selection.checklist.clone()))
                    .child(self.task_action_button(
                        "submit-task-checklist",
                        "Add",
                        !busy,
                        |this, cx| this.add_task_checklist_item(cx),
                        cx,
                    )),
            )
    }

    fn add_task_checklist_item(&mut self, cx: &mut Context<Self>) {
        let Some(selection) = self.tasks.selected.as_ref() else {
            return;
        };
        let title = selection.checklist.read(cx).text().trim().to_owned();
        if title.is_empty() || self.tasks.busy.contains(&selection.id) {
            return;
        }
        self.mutate_task(selection.id.clone(), TaskCommand::AddSubtask { title }, cx);
    }
}

fn task_panel(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(380.))
        .max_w(gpui::relative(0.65))
        .min_h_0()
        .flex_none()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_3()
        .border_1()
        .border_color(rgb(LINE))
        .bg(rgb(PANEL))
        .p_4()
}

fn readable_status(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Todo => "To do",
        TaskStatus::InProgress => "In progress",
        TaskStatus::Blocked => "Blocked",
        TaskStatus::Done => "Done",
    }
}

fn inspector_metadata(task: &Task) -> [(&'static str, String); 7] {
    let tags = task
        .tags
        .iter()
        .filter(|tag| !is_reserved(tag))
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    let target = task
        .people
        .first()
        .map_or_else(String::new, |person| person.name.clone());
    let cooperators = task
        .people
        .iter()
        .skip(1)
        .map(|person| person.name.clone())
        .collect::<Vec<_>>()
        .join(", ");
    [
        (
            "Estimate",
            if task.estimate_minutes == 0 {
                String::new()
            } else {
                format!("{} min", task.estimate_minutes)
            },
        ),
        ("Final deadline", reserved_value(&task.tags, DEADLINE)),
        ("Group", reserved_value(&task.tags, GROUP)),
        ("Tags", tags),
        (
            "Project",
            task.project
                .as_ref()
                .map_or_else(String::new, |project| project.title.clone()),
        ),
        ("Target person", target),
        ("Cooperators", cooperators),
    ]
}

fn fields_from_task(task: &Task) -> TaskFields {
    TaskFields {
        title: task.title.clone(),
        description: task.description.clone(),
        status: task.status,
        target_date: task.target_date.clone(),
        target_time: task.target_time.clone(),
        estimate_minutes: task.estimate_minutes,
        project_id: task
            .project
            .as_ref()
            .map_or_else(String::new, |project| project.id.clone()),
        people_ids: task
            .people
            .iter()
            .map(|person| person.note_id.clone())
            .collect(),
        tags: task.tags.clone(),
    }
}

fn reserved_value(tags: &[String], prefix: &str) -> String {
    tag_value(tags, prefix).to_owned()
}

fn is_reserved(tag: &str) -> bool {
    let tag = tag.to_ascii_lowercase();
    tag.starts_with(GROUP) || tag.starts_with(DEADLINE)
}

fn parse_fields(
    [
        title,
        description,
        date,
        time,
        deadline,
        estimate,
        tags,
        group,
    ]: [&str; FIELDS.len()],
    status: TaskStatus,
    project_id: String,
    people_ids: Vec<String>,
) -> Result<TaskFields> {
    ensure!(!title.is_empty(), "Enter a task title.");
    for (date, label) in [(date, "Due date"), (deadline, "Final deadline")] {
        ensure!(
            date.is_empty()
                || NaiveDate::parse_from_str(date, "%Y-%m-%d")
                    .is_ok_and(|value| value.to_string() == date),
            "{label} must use YYYY-MM-DD."
        );
    }
    let time = if date.is_empty() { "" } else { time };
    ensure!(
        time.is_empty()
            || NaiveTime::parse_from_str(time, "%H:%M")
                .is_ok_and(|value| value.format("%H:%M").to_string() == time),
        "Due time must use HH:MM."
    );
    let estimate_minutes = if estimate.is_empty() {
        0
    } else {
        estimate
            .parse::<i64>()
            .context("Enter a whole number of minutes.")?
    };
    ensure!(estimate_minutes >= 0, "Enter a nonnegative estimate.");
    let mut tags = tags
        .split(',')
        .map(str::trim)
        .filter(|tag| !tag.is_empty() && !is_reserved(tag))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    for (prefix, value) in [(GROUP, group), (DEADLINE, deadline)] {
        if !value.is_empty() {
            tags.push(format!("{prefix}{value}"));
        }
    }
    Ok(TaskFields {
        title: title.into(),
        description: description.into(),
        status,
        target_date: date.into(),
        target_time: time.into(),
        estimate_minutes,
        project_id,
        people_ids,
        tags,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_form_uses_electrons_reserved_tags_and_clears_time_without_a_date() {
        let fields = parse_fields(
            [
                "Task",
                "Description",
                "",
                "13:25",
                "2026-12-10",
                "15",
                "urgent, Deadline:old",
                "Planning",
            ],
            TaskStatus::Blocked,
            "project".into(),
            vec!["people/alex".into()],
        )
        .unwrap();
        assert!(fields.target_time.is_empty());
        assert_eq!(
            fields.tags,
            ["urgent", "group:Planning", "deadline:2026-12-10"]
        );
        assert_eq!(reserved_value(&fields.tags, DEADLINE), "2026-12-10");
        assert_eq!(fields.estimate_minutes, 15);
        assert_eq!(fields.people_ids, ["people/alex"]);
        assert!(
            parse_fields(
                ["Task", "", "2026-02-29", "", "", "", "", ""],
                TaskStatus::Todo,
                String::new(),
                Vec::new(),
            )
            .is_err()
        );
    }
}

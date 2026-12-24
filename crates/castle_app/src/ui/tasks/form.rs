use anyhow::{Context as _, Result, ensure};
use castle_runtime::{
    AppSnapshot, CreateTaskInput, MutateTaskInput, Task, TaskCommand, TaskFields, TaskRecurrence,
    TaskStatus,
};
use chrono::{Local, NaiveDate, NaiveTime};
use gpui::{
    App, Context, Div, Entity, Focusable, FontWeight, SharedString, Stateful, Window, div,
    prelude::*, px, rgb,
};

use gpui_kit::component::{
    Disableable, IndexPath, Sizable,
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
    select::{Select, SelectEvent, SelectItem, SelectState},
};

use super::{
    CastleApp, TASK_STATUSES,
    presentation::{DEADLINE_TAG as DEADLINE, GROUP_TAG as GROUP, TaskGroup, tag_value},
    readable_status,
};
use crate::{
    route::Route,
    theme::*,
    ui::{
        controls::primary_action,
        haptics,
        icons::icon,
        note_editor::FieldInput,
        text_input::{TextInput, TextInputKind},
    },
};

mod inspector;
mod recovery;
pub(super) use recovery::FormRecovery;
mod schedule;
pub(super) use schedule::{REMINDERS, REPEATS, reminder_label, repeat_label};
pub(super) mod parse;
pub(super) mod quick;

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

#[derive(Clone)]
struct StatusOption(TaskStatus);

impl SelectItem for StatusOption {
    type Value = TaskStatus;

    fn title(&self) -> SharedString {
        readable_status(self.0).into()
    }

    fn value(&self) -> &TaskStatus {
        &self.0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum InspectorField {
    Title,
    Schedule,
    Estimate,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum FormMode {
    Full,
    PhoneQuick,
    QuickAdd,
    Inline(InspectorField),
}

pub(super) struct TaskForm {
    original: [String; FIELDS.len()],
    inputs: [FieldInput; FIELDS.len()],
    original_fields: TaskFields,
    status: TaskStatus,
    recurrence: Option<TaskRecurrence>,
    reminder_minutes: Option<u32>,
    status_picker: Entity<SelectState<Vec<StatusOption>>>,
    people: Vec<String>,
    editing: Option<(String, String)>,
    people_open: bool,
    pub(super) busy: bool,
    error: Option<String>,
    mode: FormMode,
    picker: Option<quick::Picker>,
    lift: quick::Lift,
}

impl TaskForm {
    pub(super) fn is_quick(&self) -> bool {
        self.mode == FormMode::PhoneQuick
    }

    fn new(
        fields: TaskFields,
        editing: Option<(String, String)>,
        mode: FormMode,
        library: Option<&AppSnapshot>,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) -> Self {
        let quick = mode == FormMode::PhoneQuick;
        let original = [
            fields.title.clone(),
            editable_description(&fields.description).to_owned(),
            fields.target_date.clone(),
            fields.target_time.clone(),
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
            let (id, label, placeholder) = FIELDS[index];
            if id == "task-description" {
                let task = editing
                    .as_ref()
                    .and_then(|(id, _)| library?.tasks.iter().find(|task| task.id == *id));
                let note_id = task.map_or("", |task| task.note_id.as_str());
                return FieldInput::markdown(&original[index], label, note_id, cx);
            }
            let input = cx.new(|cx| {
                let placeholder = quick
                    .then(|| quick::placeholder(index))
                    .flatten()
                    .unwrap_or(placeholder);
                let mut input =
                    TextInput::new(cx, TextInputKind::FormField(id), placeholder).label(label);
                input.set_plain(quick && quick::PLAIN.contains(&index));
                input.set_text(&original[index], cx);
                input
            });
            cx.observe(&input, |_, _, cx| cx.notify()).detach();
            FieldInput::Plain(input)
        });
        let selected = TASK_STATUSES
            .iter()
            .position(|status| *status == fields.status);
        let status_picker = cx.new(|cx| {
            SelectState::new(
                TASK_STATUSES.map(StatusOption).to_vec(),
                selected.map(|row| IndexPath::default().row(row)),
                window,
                cx,
            )
        });
        cx.subscribe(&status_picker, |this, picker, event, cx| {
            if let SelectEvent::Confirm(Some(status)) = event
                && let Some(form) = this.editable_task_form()
                && form.status_picker == picker
            {
                form.status = *status;
                cx.notify();
            }
        })
        .detach();
        Self {
            original,
            inputs,
            status: fields.status,
            recurrence: fields.recurrence,
            reminder_minutes: fields.reminder_minutes,
            status_picker,
            people: fields.people_ids.clone(),
            original_fields: fields,
            editing,
            people_open: false,
            busy: false,
            error: None,
            mode,
            picker: None,
            lift: quick::Lift::default(),
        }
    }

    fn dirty(&self, cx: &App) -> bool {
        self.status != self.original_fields.status
            || self.recurrence != self.original_fields.recurrence
            || self.reminder_minutes != self.original_fields.reminder_minutes
            || self.people != self.original_fields.people_ids
            || self
                .inputs
                .iter()
                .zip(&self.original)
                .any(|(input, original)| input.text(cx) != original)
    }

    fn fields(&self, cx: &App) -> Result<TaskFields> {
        let inputs = self.inputs.each_ref().map(|input| input.text(cx).trim());
        // An inline edit must not reserialize people, tags or text in other fields.
        if let FormMode::Inline(field) = self.mode {
            let mut fields = self.original_fields.clone();
            match field {
                InspectorField::Title => fields.title = parse_title(inputs[0])?,
                InspectorField::Schedule => {
                    (fields.target_date, fields.target_time) =
                        parse_schedule(inputs[2], inputs[3])?;
                    if fields.target_date.is_empty() {
                        fields.recurrence = None;
                        fields.reminder_minutes = None;
                    }
                }
                InspectorField::Estimate => fields.estimate_minutes = parse_estimate(inputs[5])?,
            }
            return Ok(fields);
        }
        let mut fields = parse_fields(inputs, self.status, self.people.clone())?;
        if self.original[1] == self.inputs[1].text(cx) {
            fields
                .description
                .clone_from(&self.original_fields.description);
        }
        ensure!(
            !fields.target_date.is_empty()
                || (self.recurrence.is_none() && self.reminder_minutes.is_none()),
            "Set a due date for repeats and reminders."
        );
        fields.recurrence = self.recurrence;
        fields.reminder_minutes = self.reminder_minutes;
        Ok(fields)
    }

    fn input(
        &self,
        index: usize,
        app: &CastleApp,
        cx: &mut Context<CastleApp>,
    ) -> gpui::AnyElement {
        let input = &self.inputs[index];
        if !self.busy {
            return input.clone().into_any_element();
        }
        let text = input.text(cx).to_owned();
        if let FieldInput::Markdown(_) = input {
            let id = self.editing.as_ref().map_or("", |(id, _)| id.as_str());
            return app
                .render_description(&text, id, cx)
                .overflow_hidden()
                .into_any_element();
        }
        div()
            .truncate()
            .text_sm()
            .text_color(rgb(MUTED))
            .child(text)
            .into_any_element()
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct SelectedTask {
    pub(super) id: String,
    pub(super) checklist: Entity<TextInput>,
    /// Automatic selections can fill a wide inspector, but should never cover a narrow list.
    pub(super) automatic: bool,
}

impl SelectedTask {
    pub(super) fn new(id: String, cx: &mut Context<CastleApp>) -> Self {
        Self {
            id,
            automatic: false,
            checklist: cx.new(|cx| {
                TextInput::new(
                    cx,
                    TextInputKind::FormField("task-new-checklist"),
                    "Add checklist item",
                )
            }),
        }
    }

    pub(super) fn initial(id: String, cx: &mut Context<CastleApp>) -> Self {
        Self {
            automatic: true,
            ..Self::new(id, cx)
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

    pub(in crate::ui) fn select_task(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.can_leave_task_form(cx) {
            return false;
        }
        self.tasks.form = None;
        self.tasks.inspector_dismissed = false;
        self.tasks.relation_picker = None;
        if self
            .tasks
            .selected
            .as_ref()
            .is_none_or(|selected| selected.id != id)
        {
            self.tasks.selected = Some(SelectedTask::new(id.to_owned(), cx));
        } else if let Some(selected) = self.tasks.selected.as_mut() {
            selected.automatic = false;
        }
        if self.on_phone() {
            self.prepare_phone_task_detail(window, cx);
        }
        self.focus_shell(window, cx);
        cx.notify();
        true
    }

    pub(in crate::ui) fn open_task_form(
        &mut self,
        task_id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The phone edits a task in place on its screen.
        if self.on_phone()
            && let Some(id) = task_id
        {
            self.open_phone_task_detail(id, None, window, cx);
            return;
        }
        let mode = if task_id.is_some() {
            FormMode::Full
        } else {
            FormMode::QuickAdd
        };
        self.start_task_form(task_id, mode, window, cx);
    }

    pub(in crate::ui) fn task_from_code(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigate(crate::route::Route::Tasks, cx);
        if !self.route.is_tasks() || self.tasks.form.is_some() {
            return;
        }
        self.start_task_form(None, FormMode::Full, window, cx);
        if let Some(form) = self.tasks.form.as_ref() {
            let title = text
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("Review code")
                .trim_start_matches(['#', ' ', '*', '-'])
                .chars()
                .take(100)
                .collect::<String>();
            form.inputs[0].set_text(&title, cx);
            form.inputs[1].set_text(text, cx);
        }
    }

    fn start_task_form(
        &mut self,
        task_id: Option<&str>,
        mode: FormMode,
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
                    recurrence: None,
                    reminder_minutes: None,
                    estimate_minutes: 0,
                    people_ids: Vec::new(),
                    tags,
                    status,
                },
                None,
            )
        };
        let form = TaskForm::new(
            fields,
            editing,
            mode,
            self.library_state.snapshot().map(AsRef::as_ref),
            window,
            cx,
        );
        let focus = match mode {
            FormMode::Inline(InspectorField::Schedule) => 2,
            FormMode::Inline(InspectorField::Estimate) => 5,
            _ => 0,
        };
        self.tasks.relation_picker = None;
        self.tasks.group_draft = None;
        window.focus(&form.inputs[focus].focus_handle(cx), cx);
        self.tasks.form = Some(form);
        cx.notify();
    }

    pub(in crate::ui) fn submit_task_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .tasks
            .relation_picker
            .as_ref()
            .is_some_and(|picker| picker.query.focus_handle(cx).is_focused(window))
        {
            self.submit_relation_picker(cx);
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
        // Return on an emptied quick entry, as after adding a task, does nothing.
        if form.is_quick() && form.inputs[0].text(cx).trim().is_empty() {
            return;
        }
        if matches!(form.mode, FormMode::PhoneQuick | FormMode::QuickAdd) {
            quick::apply_typed_details(form, cx);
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
        self.journal_task_form(cx);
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
                let quick = form.is_quick();
                let inline = matches!(form.mode, FormMode::Inline(_));
                match result {
                    Ok(saved) => {
                        if !quick {
                            this.tasks.form = None;
                            this.journal_task_form(cx);
                        }
                        if inline {
                            this.reconcile_task_selection(cx);
                            this.focus_shell(window, cx);
                            cx.notify();
                            return;
                        }
                        if !this
                            .tasks
                            .group
                            .matches(&saved.task, Local::now().date_naive())
                        {
                            this.tasks.group = TaskGroup::All;
                        }
                        this.tasks.filter = None;
                        this.task_search_input
                            .update(cx, |input, cx| input.clear(cx));
                        // A quick entry stays open for the next task, and
                        // shows where this one went in the list behind it.
                        if quick {
                            haptics::success();
                            this.show_fresh_phone_task(saved.task.id, cx);
                            this.ready_next_quick_task(window, cx);
                            this.journal_task_form(cx);
                        } else {
                            this.tasks.inspector_dismissed = false;
                            this.tasks.selected = Some(SelectedTask::new(saved.task.id, cx));
                            this.focus_shell(window, cx);
                        }
                    }
                    Err(error) => {
                        form.busy = false;
                        form.error = Some(format!("{error:#}"));
                        this.journal_task_form(cx);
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
        layout: super::PanelLayout,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let compact = form.mode == FormMode::QuickAdd;
        let desktop = layout == super::PanelLayout::Sidebar;
        let today = Local::now().date_naive();
        let parsed = compact.then(|| parse::parse_quick(form.inputs[0].text(cx), today));
        let schedule = parsed
            .as_ref()
            .and_then(|typed| quick::suggested_schedule(form, typed, today, cx));
        let show_time = schedule.is_none() && !form.inputs[3].text(cx).is_empty();
        let fields = form
            .inputs
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                !compact || matches!(index, 0 | 2 | 7) || (*index == 3 && show_time)
            })
            .map(|(index, input)| {
                let mut field = div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(TEXT_SECONDARY))
                            .child(FIELDS[index].1),
                    )
                    .child(
                        if index == 2
                            && let Some(label) = &schedule
                        {
                            Button::new("edit-parsed-date")
                                .small()
                                .w_full()
                                .label(label.clone())
                                .accessibility_label(format!("Edit due date, {label}"))
                                .tooltip("Edit due date")
                                .disabled(form.busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if let Some(form) = this.editable_task_form() {
                                        quick::apply_typed_details(form, cx);
                                        form.inputs[2].focus_handle(cx).focus(window, cx);
                                    }
                                }))
                                .into_any_element()
                        } else {
                            div()
                                .h(px(if index == 1 { 95. } else { 28. }))
                                .child(form.input(index, self, cx))
                                .into_any_element()
                        },
                    );
                if index == 0
                    && let Some(typed) = &parsed
                {
                    let tags = quick::tag_preview(typed, form, cx);
                    if !tags.is_empty() {
                        field = field.child(
                            Button::new("edit-parsed-tags")
                                .debug_selector(|| "task-tag-preview".into())
                                .ghost()
                                .xsmall()
                                .accessibility_label(format!("Edit tags, {tags}"))
                                .child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .text_color(rgb(ACCENT_HOVER))
                                        .child(tags),
                                )
                                .disabled(form.busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if let Some(form) = this.editable_task_form() {
                                        quick::apply_typed_details(form, cx);
                                        form.mode = FormMode::Full;
                                        form.inputs[6].focus_handle(cx).focus(window, cx);
                                        cx.notify();
                                    }
                                })),
                        );
                    } else if input.text(cx).is_empty() {
                        field = field.child(
                            div()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .child("Try “Book venue tomorrow 9am #event”"),
                        );
                    }
                }
                if compact && index == 2 {
                    field = field.child(self.task_date_choices(cx));
                }
                if compact && index == 7 {
                    let names = self.task_group_names();
                    if !names.is_empty() {
                        let group = input.clone();
                        field = field.child(
                            Button::new("pick-task-group")
                                .small()
                                .ghost()
                                .disabled(form.busy)
                                .label("Choose group")
                                .dropdown_caret(true)
                                .dropdown_menu(move |menu, _, _| {
                                    std::iter::once(String::new())
                                        .chain(names.iter().cloned())
                                        .fold(menu, |menu, name| {
                                            let group = group.clone();
                                            menu.item(
                                                PopupMenuItem::new(if name.is_empty() {
                                                    "Inbox".to_owned()
                                                } else {
                                                    name.clone()
                                                })
                                                .on_click(move |_, _, cx| {
                                                    group.set_text(&name, cx)
                                                }),
                                            )
                                        })
                                }),
                        );
                    }
                }
                field
            })
            .collect::<Vec<_>>();
        let body = div()
            .id("task-form-fields")
            .min_h_0()
            .flex_1()
            .when(compact && desktop, |fields| fields.flex_initial())
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .pr_1()
            .children(fields)
            .when(!compact, |body| {
                body.child(
                    div()
                        .text_xs()
                        .text_color(rgb(TEXT_SECONDARY))
                        .child("Status"),
                )
                .child(
                    div().h(px(32.)).flex_none().child(
                        Select::new(&form.status_picker)
                            .id("task-status")
                            .accessibility_label("Task status")
                            .small()
                            .w_full()
                            .disabled(form.busy),
                    ),
                )
                .child(self.task_schedule_choices(form, cx))
                .child(self.render_task_relations(form, library, cx))
            });
        task_panel("task-form-panel", layout)
            .when(desktop, |panel| {
                panel.child(
                    div()
                        .flex_none()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(if form.editing.is_some() {
                            "Edit task"
                        } else {
                            "New task"
                        }),
                )
            })
            .child(body)
            .when_some(form.error.as_ref(), |panel, error| {
                panel.child(form_error(error))
            })
            .when(desktop, |panel| {
                panel.child(self.task_form_actions(form, cx))
            })
    }

    fn task_date_choices(&self, cx: &mut Context<Self>) -> Div {
        div().flex().flex_wrap().gap_1().children(
            quick::date_choices(Local::now().date_naive()).map(|(label, date)| {
                Button::new(label)
                    .ghost()
                    .xsmall()
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(form) = this.editable_task_form() {
                            quick::apply_typed_details(form, cx);
                            form.inputs[2]
                                .set_text(date.map(|d| d.to_string()).unwrap_or_default(), cx);
                            if date.is_none() {
                                form.inputs[3].set_text("", cx);
                            }
                        }
                    }))
            }),
        )
    }

    fn task_form_actions(&self, form: &TaskForm, cx: &mut Context<Self>) -> Div {
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .when(form.mode == FormMode::QuickAdd, |actions| {
                actions.child(
                    Button::new("expand-task-form")
                        .small()
                        .ghost()
                        .label("More")
                        .disabled(form.busy)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(form) = this.editable_task_form() {
                                quick::apply_typed_details(form, cx);
                                form.mode = FormMode::Full;
                                cx.notify();
                            }
                        })),
                )
            })
            .child(div().flex_1())
            .child(
                Button::new("cancel-task-form")
                    .small()
                    .ghost()
                    .label("Cancel")
                    .disabled(form.busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_task_overlays(cx);
                        this.focus_shell(window, cx);
                    })),
            )
            .child(
                primary_action(
                    "submit-task-form",
                    if form.busy {
                        "Saving…"
                    } else if form.editing.is_none() {
                        "Add task"
                    } else {
                        "Save"
                    },
                    cx,
                )
                .disabled(form.busy)
                .on_click(cx.listener(|this, _, window, cx| this.submit_task_form(window, cx))),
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
        let people_label = form
            .people
            .iter()
            .filter_map(|id| library.note_by_id(id).map(|note| note.title.as_str()))
            .collect::<Vec<_>>()
            .join(", ");
        let mut section = div().flex().flex_col().gap_2();
        let value = if people_label.is_empty() {
            "No people"
        } else {
            &people_label
        };
        section = section.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Button::new("task-people")
                        .ghost()
                        .small()
                        .label("People")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(form) = this.editable_task_form() {
                                form.people_open = !form.people_open;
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
        if form.people_open {
            let choices: Vec<_> = library
                .notes
                .iter()
                .filter(|note| note.section == "people")
                .map(|note| (note.id.as_str(), note.title.as_str()))
                .collect();
            section = section.child(
                div()
                    .id("task-relation-options")
                    .max_h(px(185.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(choices.into_iter().map(|(value, title)| {
                        let selected = form.people.iter().any(|id| id == value);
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
                                    if let Some(index) =
                                        form.people.iter().position(|id| id == &value)
                                    {
                                        form.people.remove(index);
                                    } else {
                                        form.people.push(value.clone());
                                    }
                                    cx.notify();
                                }
                            }))
                            .child(title.to_owned())
                    })),
            );
        }
        section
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

fn form_error(text: &str) -> Div {
    div()
        .flex_none()
        .text_sm()
        .text_color(rgb(DANGER))
        .child(text.to_owned())
}

fn task_panel(id: &'static str, layout: super::PanelLayout) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(super::INSPECTOR_WIDTH))
        .min_h_0()
        .flex_none()
        .when(layout == super::PanelLayout::FullScreen, |panel| {
            panel.w_full().flex_1()
        })
        .flex()
        .flex_col()
        .gap_3()
        .border_l_1()
        .border_color(rgb(LINE))
        .bg(rgb(PANEL))
        .p_4()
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
        ("Final deadline", reserved_value(&task.tags, DEADLINE)),
        (
            "Repeat",
            task.recurrence
                .map(|r| repeat_label(Some(r)).to_owned())
                .unwrap_or_default(),
        ),
        (
            "Reminder",
            task.reminder_minutes
                .map(|n| reminder_label(Some(n)))
                .unwrap_or_default(),
        ),
        ("Group", reserved_value(&task.tags, GROUP)),
        ("Tags", tags),
        ("Assignee", target),
        ("Collaborators", cooperators),
    ]
}

/// The library supplies a reading prompt when a task has no preview. Leave
/// the field empty so typing a description never saves that prompt as text.
pub(super) fn editable_description(description: &str) -> &str {
    if description == castle_runtime::NO_EXCERPT {
        ""
    } else {
        description
    }
}

pub(super) fn fields_from_task(task: &Task) -> TaskFields {
    TaskFields {
        title: task.title.clone(),
        description: task.description.clone(),
        status: task.status,
        target_date: task.target_date.clone(),
        target_time: task.target_time.clone(),
        recurrence: task.recurrence,
        reminder_minutes: task.reminder_minutes,
        estimate_minutes: task.estimate_minutes,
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

pub(super) fn is_reserved(tag: &str) -> bool {
    let tag = tag.to_ascii_lowercase();
    tag.starts_with(GROUP) || tag.starts_with(DEADLINE)
}

fn parse_title(title: &str) -> Result<String> {
    ensure!(!title.is_empty(), "Enter a task title.");
    Ok(title.to_owned())
}

fn validate_date(date: &str, label: &str) -> Result<()> {
    ensure!(
        date.is_empty()
            || NaiveDate::parse_from_str(date, "%Y-%m-%d")
                .is_ok_and(|value| value.to_string() == date),
        "{label} must use YYYY-MM-DD."
    );
    Ok(())
}

fn parse_schedule(date: &str, time: &str) -> Result<(String, String)> {
    validate_date(date, "Due date")?;
    let time = if date.is_empty() { "" } else { time };
    ensure!(
        time.is_empty()
            || NaiveTime::parse_from_str(time, "%H:%M")
                .is_ok_and(|value| value.format("%H:%M").to_string() == time),
        "Due time must use HH:MM."
    );
    Ok((date.to_owned(), time.to_owned()))
}

fn parse_estimate(estimate: &str) -> Result<i64> {
    let estimate_minutes = if estimate.is_empty() {
        0
    } else {
        estimate
            .parse::<i64>()
            .context("Enter a whole number of minutes.")?
    };
    ensure!(estimate_minutes >= 0, "Enter a nonnegative estimate.");
    Ok(estimate_minutes)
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
    people_ids: Vec<String>,
) -> Result<TaskFields> {
    let title = parse_title(title)?;
    let (target_date, target_time) = parse_schedule(date, time)?;
    validate_date(deadline, "Final deadline")?;
    let estimate_minutes = parse_estimate(estimate)?;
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
        title,
        description: description.into(),
        status,
        target_date,
        target_time,
        recurrence: None,
        reminder_minutes: None,
        estimate_minutes,
        people_ids,
        tags,
    })
}

#[cfg(test)]
mod desktop_tests;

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
                Vec::new(),
            )
            .is_err()
        );
    }
}

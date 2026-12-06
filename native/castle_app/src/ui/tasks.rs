mod browser;
mod context_menu;
mod form;
mod ordering;
mod phone;
mod presentation;
pub(super) mod relations;

use std::collections::{HashMap, HashSet};

use castle_runtime::{
    DeleteTaskInput, DeleteTaskResult, MutateTaskInput, RestoreTaskInput, Task, TaskCommand,
    TaskMoveTarget, TaskStatus, TaskViewMode, UpdateViewPreference,
};
use chrono::Local;
use gpui::{
    AnyElement, Context, Entity, FontWeight, ScrollHandle, SharedString, Window, div, prelude::*,
    px, rgb,
};

use super::{
    CastleApp, form_factor::Policy, icons::icon, library_creation::button, text_input::TextInput,
};
use crate::theme::*;
use presentation::TaskGroup;

#[derive(Default)]
pub(super) struct TasksState {
    filter: Option<TaskStatus>,
    /// Tasks just completed on the phone, kept crossed out in the section
    /// they were in until they settle into Completed.
    lingering: HashMap<String, presentation::DateGroup>,
    /// Whether the phone list shows its completed tasks, or only a row
    /// counting them.
    completed_open: bool,
    /// Whether the phone list shows its search field.
    phone_search_open: bool,
    toast: Option<phone::TaskToast>,
    toast_serial: u64,
    /// A task just added on the phone, which its list scrolls to and lights.
    fresh: Option<phone::FreshTask>,
    fresh_serial: u64,
    /// The phone's task screen, edited in place.
    detail: Option<phone::TaskDetail>,
    /// The phone row being swiped, or the last one, while it settles.
    swipe: Option<phone::RowSwipe>,
    swipe_serial: u64,
    form: Option<form::TaskForm>,
    selected: Option<form::SelectedTask>,
    notice: Option<String>,
    pending_delete: Option<String>,
    last_deleted: Option<DeleteTaskResult>,
    busy: HashSet<String>,
    group: TaskGroup,
    group_draft: Option<Entity<TextInput>>,
    hide_completed: bool,
    list_scroll: ScrollHandle,
    phone_list: phone::PhoneList,
    /// The picker adding a relation to a task, while it is open.
    relation_picker: Option<relations::RelationPicker>,
}

impl TasksState {
    /// A fresh state, open on Today or on all tasks.
    pub(super) fn new(policy: &Policy) -> Self {
        Self {
            group: if policy.starts_on_today {
                TaskGroup::Today
            } else {
                TaskGroup::All
            },
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PanelLayout {
    Sidebar,
    FullScreen,
}

enum TaskEdit {
    Command(TaskCommand),
    Move {
        target: TaskMoveTarget,
        revision: String,
    },
}

impl CastleApp {
    pub(super) fn render_tasks_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut filters = div().flex().items_center().gap_1();
        for (label, status) in [
            ("ALL", None),
            ("TO DO", Some(TaskStatus::Todo)),
            ("IN PROGRESS", Some(TaskStatus::InProgress)),
            ("BLOCKED", Some(TaskStatus::Blocked)),
            ("DONE", Some(TaskStatus::Done)),
        ] {
            filters = filters.child(self.task_filter_button(label, status, cx));
        }
        let mode = self.library_state.preferences().task_view_mode;
        div().flex().flex_col().flex_none().child(
            div()
                .h(px(44.0))
                .w_full()
                .flex_none()
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .border_b_1()
                .border_color(rgb(LINE))
                .bg(rgb(NAV))
                .child(filters)
                .child(div().flex_1())
                .child(self.task_search_input.clone())
                .children(
                    [
                        (TaskViewMode::List, "List"),
                        (TaskViewMode::Kanban, "Board"),
                    ]
                    .map(|(value, label)| {
                        button(label, label)
                            .when(mode == value, |button| button.bg(rgb(ACTIVE)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.update_preference(UpdateViewPreference::TaskMode(value), cx);
                            }))
                    }),
                )
                .child(
                    div()
                        .id("new-task")
                        .h(px(28.0))
                        .flex()
                        .items_center()
                        .tab_index(0)
                        .px_3()
                        .bg(rgb(ACCENT))
                        .cursor_pointer()
                        .text_size(px(9.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(TEXT))
                        .hover(|style| style.bg(rgb(ACCENT_HOVER)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_task_form(None, window, cx);
                        }))
                        .child("+ NEW TASK"),
                ),
        )
    }

    fn task_filter_button(
        &self,
        label: &'static str,
        status: Option<TaskStatus>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selected = self.tasks.filter == status;
        let button = div()
            .id(SharedString::from(format!("task-filter-{label}")))
            .h(px(26.0))
            .flex()
            .items_center()
            .px_2()
            .border_b_2()
            .border_color(rgb(if selected { ACCENT } else { NAV }))
            .cursor_pointer()
            .tab_index(0)
            .text_size(px(9.0))
            .font_weight(FontWeight::BOLD)
            .text_color(rgb(if selected { TEXT } else { MUTED }))
            .hover(|style| style.text_color(rgb(TEXT)).bg(rgb(HOVER)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.tasks.filter = status;
                this.reconcile_task_selection(cx);
                cx.notify();
            }))
            .child(label);
        match status {
            Some(status) => self.task_drop_target(button, TaskMoveTarget::End(status), cx),
            None => button,
        }
    }

    pub(super) fn render_tasks(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(library) = self.library_state.snapshot() else {
            return div().p_8().child("Tasks are loading…").into_any_element();
        };
        let today = Local::now().date_naive();
        let visible = self.visible_tasks(library, today, cx);
        let groups = self.render_task_groups(library, today, cx);
        let browser = match self.library_state.preferences().task_view_mode {
            TaskViewMode::List => self.render_task_list(
                visible,
                today,
                |_, task, _| icon("circle", 12, status_color(task.status)).into_any_element(),
                cx,
            ),
            TaskViewMode::Kanban => self.render_task_board(&visible, cx),
        };

        let panel = self
            .tasks
            .form
            .as_ref()
            .map(|form| self.render_task_form(form, library, PanelLayout::Sidebar, cx))
            .or_else(|| {
                let selection = self.tasks.selected.as_ref()?;
                let task = library.tasks.iter().find(|task| task.id == selection.id)?;
                Some(self.render_task_inspector(task, selection, PanelLayout::Sidebar, cx))
            });
        div()
            .id("tasks-page")
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .bg(rgb(CANVAS))
            .p_6()
            .when_some(self.tasks.notice.clone(), |page, notice| {
                page.child(
                    div()
                        .flex_none()
                        .mb_4()
                        .p_3()
                        .border_1()
                        .border_color(rgb(LINE))
                        .bg(rgb(PANEL))
                        .text_xs()
                        .text_color(rgb(TEXT_SECONDARY))
                        .child(notice)
                        .when(self.tasks.last_deleted.is_some(), |notice| {
                            notice.child(
                                div()
                                    .id("undo-delete-task")
                                    .mt_2()
                                    .cursor_pointer()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(ACCENT_HOVER))
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.restore_last_task(cx)),
                                    )
                                    .child("UNDO DELETE"),
                            )
                        }),
                )
            })
            .child(
                div()
                    .min_h_0()
                    .flex_1()
                    .flex()
                    .gap_3()
                    .child(groups)
                    .child(browser)
                    .when_some(panel, |row, panel| row.child(panel)),
            )
            .into_any_element()
    }

    fn render_task_board(
        &self,
        tasks: &[&Task],
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let has_selected = self
            .tasks
            .selected
            .as_ref()
            .is_some_and(|selection| tasks.iter().any(|task| task.id == selection.id));
        let mut board = self.task_order_keys(
            div()
                .id("task-board")
                .key_context("CastleTaskBrowser")
                .when(!has_selected, |board| {
                    board.track_focus(&self.task_list_focus)
                })
                .tab_index(0)
                .min_h_0()
                .min_w_0()
                .flex_1()
                .flex()
                .gap_3()
                .overflow_x_scroll(),
            cx,
        );
        for status in TASK_STATUSES
            .into_iter()
            .filter(|status| self.tasks.filter.is_none_or(|filter| filter == *status))
        {
            let column = tasks
                .iter()
                .copied()
                .filter(|task| task.status == status)
                .collect::<Vec<_>>();
            board = board.child(self.task_column(status, &column, cx));
        }
        board
    }

    fn task_column(
        &self,
        status: TaskStatus,
        tasks: &[&Task],
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let count = tasks.len();
        let mut list = div()
            .id(SharedString::from(format!(
                "task-column-{}",
                status.as_str()
            )))
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .p_2();
        list = self.task_drop_target(list, TaskMoveTarget::End(status), cx);
        for task in tasks {
            list = list.child(self.task_card(task, cx));
        }
        div()
            .min_w(px(260.0))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(NAV))
            .child(
                div()
                    .h(px(38.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .px_3()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .text_size(px(9.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(status_color(status)))
                    .child(status_label(status))
                    .child(div().flex_1())
                    .child(div().text_color(rgb(MUTED)).child(count.to_string())),
            )
            .child(list)
    }

    fn task_card(&self, task: &Task, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.tasks.busy.contains(&task.id) || self.task_form_edits(&task.id);
        let task_id = task.id.clone();
        let inspect_id = task.id.clone();
        let previous = previous_status(task.status);
        let next = next_status(task.status);
        let mut subtasks = div().mt_3().flex().flex_col().gap_1();
        for subtask in task.subtasks.clone() {
            let task_id = task.id.clone();
            let subtask_id = subtask.id.clone();
            subtasks = subtasks.child(
                div()
                    .id(SharedString::from(format!("subtask-{}", subtask.id)))
                    .flex()
                    .items_start()
                    .gap_2()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(rgb(if subtask.completed {
                        MUTED
                    } else {
                        TEXT_SECONDARY
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_subtask(task_id.clone(), subtask_id.clone(), cx)
                    }))
                    .child(
                        div()
                            .size(px(13.0))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .border_1()
                            .border_color(rgb(if subtask.completed {
                                ACCENT_HOVER
                            } else {
                                MUTED
                            }))
                            .when(subtask.completed, |checkbox| {
                                checkbox.child(icon("tick", 11, ACCENT_HOVER))
                            }),
                    )
                    .child(subtask.title),
            );
        }

        let card_id = SharedString::from(format!("task-card-{}", task.id));
        let card = div()
            .id(card_id.clone())
            .debug_selector(move || card_id.to_string())
            .when(
                self.tasks
                    .selected
                    .as_ref()
                    .is_some_and(|selection| selection.id == task.id),
                |card| card.track_focus(&self.task_list_focus),
            )
            .mb_2()
            .p_4()
            .border_1()
            .border_color(rgb(if busy { ACCENT } else { LINE }))
            .bg(rgb(PANEL))
            .child(
                div()
                    .id(SharedString::from(format!("open-task-{}", task.id)))
                    .cursor_pointer()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .hover(|style| style.text_color(rgb(ACCENT_HOVER)))
                    .tab_index(0)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.select_task(&inspect_id, window, cx) {
                            this.task_list_focus.focus(window, cx);
                        }
                    }))
                    .child(task.title.clone()),
            );
        let all = self
            .library_state
            .snapshot()
            .map_or(&[][..], |library| library.tasks.as_slice());
        let parent = relations::parent_title(all, task).map(str::to_owned);
        let waiting = relations::waiting_label(all, task);
        let card = self
            .task_reorderable(card, task, cx)
            .when_some(parent, |card, parent| {
                card.child(
                    div()
                        .mt_1()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child(icon("diagram-tree", 11, MUTED))
                        .child(parent),
                )
            })
            .when_some(waiting, |card, waiting| {
                card.child(
                    div()
                        .mt_1()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(rgb(WAITING))
                        .child(icon("time", 11, WAITING))
                        .child(waiting),
                )
            })
            .when(!task.description.is_empty(), |card| {
                card.child(
                    div()
                        .mt_2()
                        .line_clamp(3)
                        .text_xs()
                        .line_height(px(18.0))
                        .text_color(rgb(MUTED))
                        .child(task.description.clone()),
                )
            })
            .when(!task.target_date.is_empty(), |card| {
                card.child(
                    div()
                        .mt_3()
                        .text_size(px(9.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(ACCENT_HOVER))
                        .child(format!("DUE {} {}", task.target_date, task.target_time)),
                )
            })
            .when(!task.subtasks.is_empty(), |card| card.child(subtasks))
            .child(
                div()
                    .mt_4()
                    .pt_3()
                    .border_t_1()
                    .border_color(rgb(LINE_SOFT))
                    .flex()
                    .items_center()
                    .gap_2()
                    .when_some(previous, |actions, status| {
                        let action_id = format!("task-move-back-{task_id}");
                        let task_id = task_id.clone();
                        actions.child(self.task_action_button(
                            action_id,
                            icon("arrow-left", 14, if busy { MUTED } else { TEXT_SECONDARY }),
                            !busy,
                            move |this, cx| this.change_task_status(task_id.clone(), status, cx),
                            cx,
                        ))
                    })
                    .when_some(next, |actions, status| {
                        let action_id = format!("task-move-forward-{task_id}");
                        let task_id = task_id.clone();
                        actions.child(self.task_action_button(
                            action_id,
                            icon("arrow-right", 14, if busy { MUTED } else { TEXT_SECONDARY }),
                            !busy,
                            move |this, cx| this.change_task_status(task_id.clone(), status, cx),
                            cx,
                        ))
                    })
                    .child(div().flex_1())
                    .child(self.task_delete_button(&task_id, busy, cx)),
            );
        self.task_context_menu(card, task, cx)
    }

    fn task_delete_button(
        &self,
        task_id: &str,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let label = if self.tasks.pending_delete.as_deref() == Some(task_id) {
            "Confirm move to Trash"
        } else {
            "Move to Trash"
        };
        let task_id = task_id.to_owned();
        self.task_action_button(
            format!("delete-task-{task_id}"),
            label,
            !busy,
            move |this, cx| this.request_delete_task(task_id.clone(), cx),
            cx,
        )
    }

    fn task_action_button(
        &self,
        id: impl Into<SharedString>,
        label: impl gpui::IntoElement,
        enabled: bool,
        handler: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(id.into())
            .h(px(24.0))
            .flex()
            .items_center()
            .px_2()
            .border_1()
            .border_color(rgb(LINE))
            .text_size(px(8.0))
            .font_weight(FontWeight::BOLD)
            .text_color(rgb(if enabled { TEXT_SECONDARY } else { MUTED }))
            .when(enabled, |button| {
                button
                    .tab_index(0)
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(HOVER)).text_color(rgb(TEXT)))
                    .on_click(cx.listener(move |this, _, _, cx| handler(this, cx)))
            })
            .child(label)
    }

    fn change_task_status(&mut self, task_id: String, status: TaskStatus, cx: &mut Context<Self>) {
        self.mutate_task(task_id, TaskCommand::ChangeStatus { status }, cx);
    }

    fn toggle_subtask(&mut self, task_id: String, subtask_id: String, cx: &mut Context<Self>) {
        self.mutate_task(task_id, TaskCommand::ToggleSubtask { subtask_id }, cx);
    }

    /// Whether an edit to the task is on its way to the library.
    pub(super) fn tasks_busy(&self, task_id: &str) -> bool {
        self.tasks.busy.contains(task_id)
    }

    /// Whether the picker adding a relation is open.
    pub(super) fn tasks_relation_picker_open(&self) -> bool {
        self.tasks.relation_picker.is_some()
    }

    pub(super) fn mutate_task(
        &mut self,
        task_id: String,
        command: TaskCommand,
        cx: &mut Context<Self>,
    ) {
        self.run_task_edit(task_id, TaskEdit::Command(command), cx);
    }

    fn run_task_edit(&mut self, task_id: String, edit: TaskEdit, cx: &mut Context<Self>) {
        if self.task_form_edits(&task_id) {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        if !self.tasks.busy.insert(task_id.clone()) {
            return;
        }
        let revision = self.library_state.snapshot().and_then(|library| {
            let task = library.tasks.iter().find(|task| task.id == task_id)?;
            library
                .task_source_revision(&task.note_id)
                .map(str::to_owned)
        });
        let added_title = match &edit {
            TaskEdit::Command(TaskCommand::AddSubtask { title }) => Some(title.clone()),
            _ => None,
        };
        let edited_task = task_id.clone();
        let epoch = client.epoch();
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move {
                    match edit {
                        TaskEdit::Command(command) => client
                            .mutate_task_at_revision(
                                MutateTaskInput {
                                    task_id: edited_task,
                                    command,
                                },
                                revision,
                            )
                            .map(|_| ()),
                        TaskEdit::Move { target, revision } => {
                            client.move_task(edited_task, target, revision).map(|_| ())
                        }
                    }
                })
                .await;
            let _ = this.update(&mut *cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                this.tasks.busy.remove(&task_id);
                if result.is_ok()
                    && let Some(title) = &added_title
                    && let Some(selection) = this
                        .tasks
                        .selected
                        .as_ref()
                        .filter(|selection| selection.id == task_id)
                {
                    selection.clear_checklist_title(title, cx);
                }
                if result.is_err() {
                    this.drop_phone_detail_edits(&task_id);
                }
                this.tasks.notice = result
                    .err()
                    .map(|reason| format!("Task update failed: {reason:#}"));
                this.flush_phone_detail(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn request_delete_task(&mut self, task_id: String, cx: &mut Context<Self>) {
        if self.task_form_edits(&task_id) {
            return;
        }
        if !self.policy().confirms_task_delete
            || self.tasks.pending_delete.as_deref() == Some(&task_id)
        {
            self.delete_task(task_id, cx);
        } else {
            self.tasks.pending_delete = Some(task_id);
            self.tasks.notice = Some("Choose Confirm move to Trash to remove this task.".into());
            cx.notify();
        }
    }

    fn delete_task(&mut self, task_id: String, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        if !self.tasks.busy.insert(task_id.clone()) {
            return;
        }
        self.tasks.pending_delete = None;
        let epoch = client.epoch();
        let background = cx.background_executor().clone();
        let deleting_task_id = task_id.clone();
        cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move {
                    client.delete_task(DeleteTaskInput {
                        task_id: deleting_task_id,
                    })
                })
                .await;
            let _ = this.update(&mut *cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                this.tasks.busy.remove(&task_id);
                match result {
                    Ok(deleted) => {
                        if this
                            .tasks
                            .selected
                            .as_ref()
                            .is_some_and(|selection| selection.id == task_id)
                        {
                            this.tasks.selected = None;
                        }
                        if this.policy().task_toasts {
                            this.tasks.notice = None;
                            this.show_task_toast(
                                format!("Moved ‘{}’ to Trash", deleted.task.title),
                                Some(phone::TaskUndo::Restore),
                                cx,
                            );
                        } else {
                            this.tasks.notice = Some(format!(
                                "Deleted ‘{}’. The source can be restored.",
                                deleted.task.title
                            ));
                        }
                        this.tasks.last_deleted = Some(deleted);
                    }
                    Err(reason) => {
                        this.tasks.notice = Some(format!("Could not delete task: {reason:#}"))
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn restore_last_task(&mut self, cx: &mut Context<Self>) {
        let Some(deleted) = self.tasks.last_deleted.take() else {
            return;
        };
        let Some(client) = self.client.clone() else {
            self.tasks.last_deleted = Some(deleted);
            return;
        };
        let input = RestoreTaskInput {
            task_id: deleted.task.id.clone(),
            note_id: deleted.source.note_id.clone(),
            source_file: deleted.source.source_file.clone(),
            trash_id: deleted.source.trash_id.clone(),
        };
        let retry = deleted.clone();
        let epoch = client.epoch();
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move { client.restore_task(input) })
                .await;
            let _ = this.update(&mut *cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                match result {
                    Ok(restored) if this.policy().task_toasts => this.show_task_toast(
                        format!("Restored ‘{}’", restored.task.title),
                        None,
                        cx,
                    ),
                    Ok(restored) => {
                        this.tasks.notice = Some(format!("Restored ‘{}’.", restored.task.title))
                    }
                    Err(reason) => {
                        this.tasks.last_deleted = Some(retry);
                        this.tasks.notice = Some(format!("Could not restore task: {reason:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens the Tasks page on `id`, as from a task card elsewhere.
    pub(super) fn show_task_in_tasks(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigate(crate::route::Route::Tasks, cx);
        if self.route.is_tasks() {
            self.select_task(id, window, cx);
        }
    }

    pub(super) fn close_task_overlays(&mut self, cx: &mut Context<Self>) {
        if self.tasks.relation_picker.take().is_some() {
            cx.notify();
            return;
        }
        if self.tasks.group_draft.take().is_some() {
            cx.notify();
            return;
        }
        if self.tasks.form.as_ref().is_some_and(|form| form.busy) {
            return;
        }
        if self.tasks.form.take().is_none() {
            self.close_phone_task_detail(cx);
            self.tasks.selected = None;
        }
        self.tasks.pending_delete = None;
        cx.notify();
    }
}

pub(super) const TASK_STATUSES: [TaskStatus; 4] = [
    TaskStatus::Todo,
    TaskStatus::InProgress,
    TaskStatus::Blocked,
    TaskStatus::Done,
];

fn status_label(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Todo => "TO DO",
        TaskStatus::InProgress => "IN PROGRESS",
        TaskStatus::Blocked => "BLOCKED",
        TaskStatus::Done => "DONE",
    }
}

pub(super) fn status_color(status: TaskStatus) -> u32 {
    match status {
        TaskStatus::Todo => TEXT_SECONDARY,
        TaskStatus::InProgress => ACCENT_HOVER,
        TaskStatus::Blocked => 0xd28c55,
        TaskStatus::Done => 0x6faa87,
    }
}

fn previous_status(status: TaskStatus) -> Option<TaskStatus> {
    match status {
        TaskStatus::Todo => None,
        TaskStatus::InProgress => Some(TaskStatus::Todo),
        TaskStatus::Blocked => Some(TaskStatus::InProgress),
        TaskStatus::Done => Some(TaskStatus::Blocked),
    }
}

fn next_status(status: TaskStatus) -> Option<TaskStatus> {
    match status {
        TaskStatus::Todo => Some(TaskStatus::InProgress),
        TaskStatus::InProgress => Some(TaskStatus::Blocked),
        TaskStatus::Blocked => Some(TaskStatus::Done),
        TaskStatus::Done => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{next_status, previous_status};
    use castle_runtime::TaskStatus;

    #[test]
    fn task_workflow_has_stable_neighbors() {
        assert_eq!(previous_status(TaskStatus::Todo), None);
        assert_eq!(next_status(TaskStatus::Todo), Some(TaskStatus::InProgress));
        assert_eq!(next_status(TaskStatus::Blocked), Some(TaskStatus::Done));
        assert_eq!(next_status(TaskStatus::Done), None);
    }
}

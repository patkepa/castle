use castle_runtime::{
    AppSnapshot, Task, TaskStatus, TaskViewMode, UpdateViewPreference, compare_task_order,
};
use chrono::{Local, NaiveDate};
use gpui::{
    App, Context, Div, FontWeight, Role, SharedString, Stateful, Window, div, prelude::*, px, rgb,
};

use gpui_kit::base::Checkbox;

use super::{
    CastleApp,
    form::SelectedTask,
    ordering::TaskFace,
    presentation::{
        DateGroup, PERSONAL, TaskGroup, default_task, due_label, task_date, task_matches,
    },
    readable_status,
    relations::{parent_title, waiting_label},
    status_color,
};
use crate::{
    theme::*,
    ui::actions::{LibraryDown, LibraryUp, NextTask, PreviousTask, TaskListFirst, TaskListLast},
    ui::controls::{completion_checkbox, completion_indicator},
};

#[derive(Clone, Copy)]
enum ListRow<T> {
    Header(DateGroup, f32),
    Task(T),
}

fn list_rows<'a>(
    mut tasks: Vec<&'a Task>,
    today: NaiveDate,
    state: &super::TasksState,
) -> Vec<ListRow<&'a Task>> {
    // The incoming order already reflects each task's persisted sort order.
    // Within a day, tasks waiting on unfinished blockers follow those ready.
    let section = |task: &Task| {
        state
            .completing
            .get(&task.id)
            .map_or_else(|| DateGroup::for_task(task, today), |c| c.group)
    };
    tasks.sort_by_key(|task| (section(task), task.waiting));
    let mut rows = Vec::new();
    for group in tasks.chunk_by(|a, b| section(a) == section(b)) {
        // Let the heading leave with the last row in the section.
        let remaining = group
            .iter()
            .map(|task| state.completing.get(&task.id).map_or(1., |c| c.remaining))
            .fold(0., f32::max);
        rows.push(ListRow::Header(section(group[0]), remaining));
        rows.extend(group.iter().copied().map(ListRow::Task));
    }
    rows
}

impl CastleApp {
    pub(super) fn visible_tasks<'a>(
        &self,
        library: &'a AppSnapshot,
        today: NaiveDate,
        cx: &App,
    ) -> Vec<&'a Task> {
        let query = self.task_search_input.read(cx).text().trim().to_lowercase();
        let mut visible = library
            .tasks
            .iter()
            .filter(|task| {
                if task.status == TaskStatus::Done && self.tasks.completing.contains_key(&task.id) {
                    return task_matches(task, None, &query);
                }
                self.tasks.group.matches(task, today)
                    && (!self.tasks.hide_completed
                        || self.tasks.group == TaskGroup::Completed
                        || self.tasks.filter == Some(TaskStatus::Done)
                        || task.status != TaskStatus::Done)
                    && task_matches(task, self.tasks.filter, &query)
            })
            .collect::<Vec<_>>();
        visible.sort_by(|left, right| compare_task_order(left, right));
        visible
    }

    pub(in crate::ui) fn resume_task_selection(&mut self, cx: &mut Context<Self>) {
        if self.tasks.selected.is_some() || self.tasks.inspector_dismissed {
            self.reconcile_task_selection(cx);
        } else {
            self.reset_task_selection(cx);
        }
    }

    pub(in crate::ui) fn reset_task_selection(&mut self, cx: &mut Context<Self>) {
        self.tasks.swipe = None;
        self.tasks.completing.clear();
        let id = self.library_state.snapshot().and_then(|library| {
            let today = Local::now().date_naive();
            default_task(&self.visible_tasks(library, today, cx))
        });
        self.tasks.relation_picker = None;
        self.tasks.selected = id
            .filter(|_| {
                self.policy().selects_first_task
                    && !self.tasks.inspector_dismissed
                    && self.library_state.preferences().task_view_mode == TaskViewMode::List
            })
            .map(|id| SelectedTask::initial(id, cx));
        self.tasks.list_scroll = Default::default();
        self.tasks.phone_list.to_top();
        cx.notify();
    }

    pub(in crate::ui) fn reconcile_task_selection(&mut self, cx: &mut Context<Self>) {
        // The phone's task screen stays on its task whatever list it leaves,
        // until the task itself is gone.
        if self.on_phone() {
            if let Some(library) = self.library_state.snapshot() {
                self.tasks.acknowledged.retain(|_, saved| {
                    library
                        .task_source_revision(&saved.task.note_id)
                        .is_some_and(|revision| revision != saved.source.revision)
                });
            }
            let gone = self.tasks.selected.as_ref().is_some_and(|selection| {
                self.library_state.snapshot().is_some_and(|library| {
                    !library.tasks.iter().any(|task| task.id == selection.id)
                })
            });
            if gone {
                self.tasks.selected = None;
                self.tasks.detail = None;
            }
            return;
        }
        if !self.route.is_tasks() {
            return;
        }
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        if self.tasks.form.is_some() {
            return;
        }
        let Some(selection) = self.tasks.selected.as_ref() else {
            return;
        };
        let visible = self.visible_tasks(library, Local::now().date_naive(), cx);
        if !visible.iter().any(|task| task.id == selection.id) {
            self.tasks.relation_picker = None;
            self.tasks.selected = visible
                .first()
                .filter(|_| self.library_state.preferences().task_view_mode == TaskViewMode::List)
                .map(|task| SelectedTask::initial(task.id.clone(), cx));
        }
    }

    pub(super) fn select_task_group(&mut self, group: TaskGroup, cx: &mut Context<Self>) {
        if self.tasks.group.same_filter(&group) || !self.can_leave_task_form(cx) {
            return;
        }
        self.tasks.lingering.clear();
        self.tasks.form = None;
        self.tasks.group_draft = None;
        self.tasks.group = group;
        self.tasks.filter = None;
        self.reset_task_selection(cx);
    }

    pub(super) fn submit_task_group(&mut self, cx: &mut Context<Self>) {
        let Some(input) = &self.tasks.group_draft else {
            return;
        };
        let name = input.read(cx).value().trim().to_owned();
        if name.is_empty() || !self.can_leave_task_form(cx) {
            return;
        }
        let Some(client) = &self.client else {
            return;
        };
        match client.update_view_preference(UpdateViewPreference::AddTaskGroup {
            workspace: PERSONAL.to_owned(),
            name: name.clone(),
        }) {
            Ok(()) => {
                self.library_state.preference_queued();
                self.tasks.group_draft = None;
                self.select_task_group(TaskGroup::Custom(name), cx);
                cx.notify();
            }
            Err(error) => {
                self.tasks.notice = Some(format!("Could not add group. {error:#}"));
                cx.notify();
            }
        }
    }

    pub(super) fn empty_tasks(&self, cx: &App) -> Div {
        let query = self.task_search_input.read(cx).text().trim();
        let (title, hint) = if !query.is_empty() {
            (
                "No matching tasks".to_owned(),
                "Try a different search or clear the filter.",
            )
        } else if self.tasks.filter.is_some() {
            (
                "No tasks with this status".to_owned(),
                "Choose another status to see more tasks.",
            )
        } else if self.tasks.form.is_some() {
            (
                "No tasks here yet".to_owned(),
                "Save your task to see it here.",
            )
        } else if self.tasks.group == TaskGroup::All
            && self
                .library_state
                .snapshot()
                .is_some_and(|library| library.tasks.is_empty())
        {
            (
                "No tasks yet".to_owned(),
                "Choose New task to add your first one.",
            )
        } else {
            let hint = match self.tasks.group {
                TaskGroup::Completed => "Tasks you finish will appear here.",
                TaskGroup::Today | TaskGroup::Upcoming => "Set a due date to see tasks here.",
                TaskGroup::All => "You have no open tasks.",
                _ => "Choose New task to add one here.",
            };
            (self.tasks.group.empty_title(), hint)
        };
        div()
            .debug_selector(|| "task-empty-state".into())
            .py_12()
            .px_4()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .text_sm()
            .text_color(rgb(TEXT))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().text_color(rgb(MUTED)).child(hint))
    }

    pub(super) fn render_task_list(
        &self,
        tasks: Vec<&Task>,
        today: NaiveDate,
        reveal: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let rows = list_rows(tasks, today, &self.tasks);
        let selected = rows
            .iter()
            .position(|row| matches!(row, ListRow::Task(task) if self.task_selected(&task.id)));
        let viewport = &self.tasks.list_scroll;
        viewport.prepare(
            rows.len(),
            ROW_HEIGHT,
            selected,
            &self.task_list_focus,
            reveal,
        );
        let list = div()
            .id("task-date-list")
            .key_context("CastleTaskList CastleTaskBrowser")
            .when(selected.is_none(), |list| {
                list.track_focus(&self.task_list_focus)
            })
            .tab_index(0)
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .flex_1()
            .bg(rgb(CANVAS))
            .pb_4()
            .on_action(cx.listener(|this, _: &LibraryUp, window, cx| {
                this.move_task_selection(TaskMove::Step(-1), window, cx)
            }))
            .on_action(cx.listener(|this, _: &LibraryDown, window, cx| {
                this.move_task_selection(TaskMove::Step(1), window, cx)
            }))
            .on_action(cx.listener(|this, _: &TaskListFirst, window, cx| {
                this.move_task_selection(TaskMove::First, window, cx)
            }))
            .on_action(cx.listener(|this, _: &TaskListLast, window, cx| {
                this.move_task_selection(TaskMove::Last, window, cx)
            }));
        let list = self.task_order_keys(list, cx);
        if rows.is_empty() {
            return list.child(self.empty_tasks(cx));
        }
        let library = self
            .library_state
            .snapshot()
            .expect("task list has a library")
            .clone();
        let rows = rows
            .into_iter()
            .map(|row| match row {
                ListRow::Header(group, remaining) => ListRow::Header(group, remaining),
                ListRow::Task(task) => ListRow::Task(
                    library
                        .task_index_by_id(&task.id)
                        .expect("task belongs to this snapshot"),
                ),
            })
            .collect::<Vec<_>>();
        let items = gpui::list(
            viewport.state.clone(),
            cx.processor(move |this, index: usize, _, cx| match rows[index] {
                ListRow::Header(group, remaining) => div()
                    .flex_none()
                    .h(px(38. * remaining))
                    .overflow_hidden()
                    .opacity(remaining)
                    .px_4()
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(rgb(LINE_SOFT))
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(if group == DateGroup::Overdue {
                        DANGER
                    } else {
                        MUTED
                    }))
                    .child(group.label())
                    .into_any_element(),
                ListRow::Task(index) => {
                    let task = &library.tasks[index];
                    let id = task.id.clone();
                    let selected = this.task_selected(&id);
                    let row_id = SharedString::from(format!("task-list-{id}"));
                    let row = task_row_frame(selected)
                        .when_some(this.tasks.completing.get(&id), |row, completion| {
                            row.h(px(ROW_HEIGHT * completion.remaining))
                                .overflow_hidden()
                                .opacity(completion.remaining)
                        })
                        .id(row_id.clone())
                        .debug_selector(move || row_id.to_string())
                        .when(selected, |row| row.track_focus(&this.task_list_focus))
                        .when(!selected, |row| row.hover(|style| style.bg(rgb(HOVER))))
                        .child(this.task_checkbox(task, cx))
                        .child(
                            this.task_row_content(task, today)
                                .id(SharedString::from(format!("open-task-{id}")))
                                .tab_index(0)
                                .cursor_pointer()
                                .role(Role::Button)
                                .aria_label(format!(
                                    "{}, {}, {}",
                                    task.title,
                                    readable_status(task.status),
                                    due_label(task, today)
                                ))
                                .focus(|style| style.border_color(rgb(ACCENT)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if this.on_tablet() && this.close_task_swipe(cx) {
                                        return;
                                    }
                                    if this.select_task(&id, window, cx) {
                                        this.task_list_focus.focus(window, cx);
                                    }
                                })),
                        );
                    let row = this.task_reorderable(row, task, TaskFace::Row, cx);
                    let row = if this.on_tablet() {
                        this.swipeable_task(task, row, cx)
                    } else {
                        row
                    };
                    let row = this.task_context_menu(row, task, cx).into_any_element();
                    this.lift(SharedString::from(format!("task-target-{}", task.id)), row)
                }
            }),
        );
        list.child(items.size_full())
    }

    pub(super) fn task_selected(&self, id: &str) -> bool {
        self.tasks
            .selected
            .as_ref()
            .is_some_and(|selection| selection.id == id)
    }

    /// A list row as it looks while it is dragged. It keeps the highlight the
    /// pointer gave it, which also hides the rows it passes over.
    pub(super) fn task_row_preview(&self, task: &Task, today: NaiveDate) -> Div {
        let selected = self.task_selected(&task.id);
        task_row_frame(selected)
            .when(!selected, |row| row.bg(rgb(HOVER)).border_color(rgb(HOVER)))
            .child(completion_indicator(task.status == TaskStatus::Done))
            .child(self.task_row_content(task, today))
    }

    /// Everything in a list row after its checkbox.
    fn task_row_content(&self, task: &Task, today: NaiveDate) -> Div {
        let all = self
            .library_state
            .snapshot()
            .map_or(&[][..], |library| library.tasks.as_slice());
        let done = task.status == TaskStatus::Done;
        div()
            .flex()
            .min_w_0()
            .flex_1()
            .h_full()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(rgb(LINE_SOFT))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .line_height(px(19.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(if done { MUTED } else { TEXT }))
                            .when(done, |title| title.line_through())
                            .child(task.title.clone()),
                    )
                    .child(task_row_labels(all, task)),
            )
            .when(task_date(task).is_some(), |row| {
                row.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(rgb(due_color(task, today)))
                        .child(due_label(task, today)),
                )
            })
    }

    /// Browsing also works before the first row is focused, e.g. after changing groups.
    pub(in crate::ui) fn task_browse_keys(&self, shell: Div, cx: &mut Context<Self>) -> Div {
        if !self.route.is_tasks()
            || self.on_phone()
            || !self.can_navigate_from_shell()
            || self.tasks.form.is_some()
            || self.tasks.group_draft.is_some()
            || self.tasks.relation_picker.is_some()
            || self.tasks.card_drag.is_some()
            || cx.has_active_drag()
        {
            return shell;
        }
        shell
            .key_context("Castle CastleTasks")
            .on_action(cx.listener(|this, _: &PreviousTask, window, cx| {
                this.move_task_selection(TaskMove::Previous, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextTask, window, cx| {
                this.move_task_selection(TaskMove::Next, window, cx)
            }))
    }

    fn move_task_selection(
        &mut self,
        movement: TaskMove,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let today = Local::now().date_naive();
        let visible = self.visible_tasks(library, today, cx);
        let tasks: Vec<_> = match self.library_state.preferences().task_view_mode {
            TaskViewMode::List => list_rows(visible, today, &self.tasks)
                .into_iter()
                .filter_map(|row| match row {
                    ListRow::Task(task) => Some(task),
                    ListRow::Header(..) => None,
                })
                .collect(),
            TaskViewMode::Kanban => self
                .task_board_columns(&visible)
                .flat_map(|(_, _, cards)| cards)
                .collect(),
        };
        if tasks.is_empty() {
            return;
        }
        let current = self
            .tasks
            .selected
            .as_ref()
            .and_then(|selection| tasks.iter().position(|task| task.id == selection.id));
        let last = tasks.len() - 1;
        let index = match movement {
            TaskMove::First => 0,
            TaskMove::Last => last,
            TaskMove::Step(step) => {
                current.map_or(0, |row| row.saturating_add_signed(step).min(last))
            }
            TaskMove::Previous => current.and_then(|row| row.checked_sub(1)).unwrap_or(last),
            TaskMove::Next => current.map_or(0, |row| (row + 1) % tasks.len()),
        };
        let id = tasks[index].id.clone();
        if self.select_task(&id, window, cx) {
            self.task_list_focus.focus(window, cx);
            self.tasks.reveal_selection.set(true);
        }
    }
}

enum TaskMove {
    First,
    Last,
    Step(isize),
    Previous,
    Next,
}

pub(in crate::ui) fn due_color(task: &Task, today: NaiveDate) -> u32 {
    match DateGroup::for_task(task, today) {
        DateGroup::Overdue => DANGER,
        DateGroup::Today => ACCENT_HOVER,
        _ => MUTED,
    }
}

pub(super) fn progress(task: &Task) -> Option<String> {
    (!task.subtasks.is_empty()).then(|| {
        let count = task.subtasks.iter().filter(|item| item.completed).count();
        format!("{count}/{}", task.subtasks.len())
    })
}

const ROW_HEIGHT: f32 = 56.;

fn task_row_frame(selected: bool) -> Div {
    div()
        .flex_none()
        .h(px(ROW_HEIGHT))
        .w_full()
        .flex()
        .items_center()
        .gap_3()
        .pl_3()
        .pr_4()
        .border_l_2()
        .border_color(rgb(if selected { ACCENT } else { CANVAS }))
        .when(selected, |row| row.bg(rgb(ACTIVE)))
}

fn task_row_labels(all: &[Task], task: &Task) -> Div {
    let waiting = waiting_label(all, task);
    let status = (!matches!(task.status, TaskStatus::Todo | TaskStatus::Done))
        .then(|| readable_status(task.status));
    let next = task
        .subtasks
        .iter()
        .find(|item| !item.completed)
        .filter(|_| !task.status.is_closed())
        .map(|item| item.title.as_str());
    let preview = waiting
        .as_deref()
        .or_else(|| parent_title(all, task))
        .or(next);
    div()
        .flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .text_xs()
        .line_height(px(16.))
        .text_color(rgb(MUTED))
        .when_some(status, |labels, status| {
            labels.child(
                div()
                    .flex_none()
                    .text_color(rgb(status_color(task.status)))
                    .child(status),
            )
        })
        .when_some(progress(task), |labels, count| {
            labels.child(div().flex_none().child(count))
        })
        .when_some(preview, |labels, preview| {
            labels.child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(waiting.is_some(), |label| label.text_color(rgb(WAITING)))
                    .child(preview.to_owned()),
            )
        })
}

impl CastleApp {
    pub(super) fn task_checkbox(&self, task: &Task, cx: &mut Context<Self>) -> Checkbox {
        let id = task.id.clone();
        completion_checkbox(
            format!("complete-{id}"),
            format!("Complete {}", task.title),
            task.status == TaskStatus::Done,
            self.client.is_none() || self.tasks_busy(&id) || self.task_form_edits(&id),
            cx.listener(move |this, checked: &bool, _, cx| {
                cx.stop_propagation();
                let status = if *checked {
                    TaskStatus::Done
                } else {
                    TaskStatus::Todo
                };
                this.change_task_status(id.clone(), status, cx);
            }),
        )
    }
}

use castle_runtime::{AppSnapshot, Task, UpdateViewPreference, compare_task_order};
use chrono::{Local, NaiveDate};
use gpui::{
    App, Context, Div, Focusable, FontWeight, SharedString, Stateful, Window, div, prelude::*, px,
    rgb,
};

use super::{
    CastleApp,
    form::SelectedTask,
    presentation::{
        DateGroup, PERSONAL, TaskGroup, custom_groups, default_task, due_label, task_matches,
    },
    relations::{parent_title, waiting_label},
};
use crate::{
    theme::*,
    ui::{
        actions::{LibraryDown, LibraryUp, TaskListFirst, TaskListLast},
        icons::icon,
        library_creation::button,
        text_input::{TextInput, TextInputKind},
    },
};

enum ListRow<'a> {
    Header(DateGroup),
    Task(&'a Task),
}

fn list_rows(mut tasks: Vec<&Task>, today: NaiveDate) -> Vec<ListRow<'_>> {
    // The incoming order already reflects each task's persisted sort order.
    // Within a day, tasks waiting on unfinished blockers follow those ready.
    tasks.sort_by_key(|task| (DateGroup::for_task(task, today), task.waiting));
    let mut group = None;
    let mut rows = Vec::new();
    for task in tasks {
        let next = DateGroup::for_task(task, today);
        if group != Some(next) {
            rows.push(ListRow::Header(next));
            group = Some(next);
        }
        rows.push(ListRow::Task(task));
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
                self.tasks.group.matches(task, today)
                    && task_matches(task, self.tasks.filter, &query)
            })
            .collect::<Vec<_>>();
        visible.sort_by(|left, right| compare_task_order(left, right));
        visible
    }

    pub(in crate::ui) fn reset_task_selection(&mut self, cx: &mut Context<Self>) {
        let id = self.library_state.snapshot().and_then(|library| {
            let today = Local::now().date_naive();
            default_task(&self.visible_tasks(library, today, cx))
        });
        self.tasks.selected = id
            .filter(|_| self.policy().selects_first_task)
            .map(|id| SelectedTask::new(id, cx));
        self.tasks.list_scroll = gpui::ScrollHandle::new();
        self.tasks.phone_list.to_top();
        cx.notify();
    }

    pub(in crate::ui) fn reconcile_task_selection(&mut self, cx: &mut Context<Self>) {
        // The phone's task screen stays on its task whatever list it leaves,
        // until the task itself is gone.
        if self.on_phone() {
            let gone = self.tasks.selected.as_ref().is_some_and(|selection| {
                self.library_state.snapshot().is_some_and(|library| {
                    !library.tasks.iter().any(|task| task.id == selection.id)
                })
            });
            if gone {
                self.tasks.selected = None;
                self.tasks.detail = None;
            }
            self.flush_phone_detail(cx);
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
            self.tasks.selected = visible
                .first()
                .map(|task| SelectedTask::new(task.id.clone(), cx));
        }
    }

    pub(super) fn render_task_groups(
        &self,
        library: &AppSnapshot,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> Div {
        let tasks = library.tasks.iter().collect::<Vec<_>>();
        let saved = self
            .library_state
            .preferences()
            .task_groups
            .values()
            .flatten()
            .cloned()
            .collect::<Vec<_>>();
        let groups = TaskGroup::BUILT_IN
            .into_iter()
            .filter(|group| !self.tasks.hide_completed || *group != TaskGroup::Completed)
            .chain(
                custom_groups(&saved, &tasks)
                    .into_iter()
                    .map(TaskGroup::Custom),
            );
        div()
            .flex()
            .flex_col()
            .gap_2()
            .flex_none()
            .w(px(150.))
            .min_h_0()
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(NAV))
            .p_2()
            .child(
                div()
                    .px_2()
                    .pt_1()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Groups"),
            )
            .child(
                div()
                    .id("task-groups")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(groups.map(|group| {
                        let label = group.label().to_owned();
                        let count = tasks
                            .iter()
                            .filter(|task| group.matches(task, today))
                            .count();
                        selectable(
                            format!("task-group-{group:?}"),
                            group.same_filter(&self.tasks.group),
                        )
                        .child(div().min_w_0().flex_1().truncate().child(label))
                        .child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .child(count.to_string()),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select_task_group(group.clone(), cx)
                        }))
                    }))
                    .when_some(self.tasks.group_draft.as_ref(), |groups, input| {
                        groups.child(input.clone()).child(
                            button("save-task-group", "Add group")
                                .on_click(cx.listener(|this, _, _, cx| this.submit_task_group(cx))),
                        )
                    }),
            )
            .child(
                button(
                    "task-toggle-completed",
                    if self.tasks.hide_completed {
                        "Show completed"
                    } else {
                        "Hide completed"
                    },
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.tasks.group == TaskGroup::Completed && !this.can_leave_task_form(cx) {
                        return;
                    }
                    this.tasks.hide_completed = !this.tasks.hide_completed;
                    if this.tasks.hide_completed && this.tasks.group == TaskGroup::Completed {
                        this.select_task_group(TaskGroup::All, cx);
                    }
                    cx.notify();
                })),
            )
            .when(
                self.client.is_some() && self.tasks.group_draft.is_none(),
                |panel| {
                    panel.child(button("new-task-group", "New group").on_click(cx.listener(
                        |this, _, window, cx| {
                            if !this.can_leave_task_form(cx) {
                                return;
                            }
                            let input = cx.new(|cx| {
                                TextInput::new(
                                    cx,
                                    TextInputKind::FormField("task-group-name"),
                                    "Group name",
                                )
                            });
                            window.focus(&input.focus_handle(cx), cx);
                            this.tasks.group_draft = Some(input);
                            cx.notify();
                        },
                    )))
                },
            )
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
        let name = input.read(cx).text().trim().to_owned();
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

    pub(super) fn render_task_list(
        &self,
        tasks: Vec<&Task>,
        today: NaiveDate,
        status_control: impl Fn(&Self, &Task, &mut Context<Self>) -> gpui::AnyElement,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let rows = list_rows(tasks, today);
        let all = self
            .library_state
            .snapshot()
            .map_or(&[][..], |library| library.tasks.as_slice());
        let has_selected = self.tasks.selected.as_ref().is_some_and(|selection| {
            rows.iter()
                .any(|row| matches!(row, ListRow::Task(task) if task.id == selection.id))
        });
        let list = div()
            .id("task-date-list")
            .key_context("CastleTaskList CastleTaskBrowser")
            .when(!has_selected, |list| {
                list.track_focus(&self.task_list_focus)
            })
            .tab_index(0)
            .track_scroll(&self.tasks.list_scroll)
            .overflow_y_scroll()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .flex_1()
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(NAV))
            .on_action(cx.listener(|this, _: &LibraryUp, window, cx| {
                this.move_task_list_selection(ListMove::Step(-1), window, cx)
            }))
            .on_action(cx.listener(|this, _: &LibraryDown, window, cx| {
                this.move_task_list_selection(ListMove::Step(1), window, cx)
            }))
            .on_action(cx.listener(|this, _: &TaskListFirst, window, cx| {
                this.move_task_list_selection(ListMove::First, window, cx)
            }))
            .on_action(cx.listener(|this, _: &TaskListLast, window, cx| {
                this.move_task_list_selection(ListMove::Last, window, cx)
            }));
        self.task_order_keys(list, cx)
            .when(rows.is_empty(), |list| {
                list.child(
                    div()
                        .p_3()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .child("No tasks match."),
                )
            })
            .children(rows.into_iter().map(|row| {
                match row {
                    ListRow::Header(group) => div()
                        .flex_none()
                        .px_3()
                        .py_2()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(MUTED))
                        .child(group.label())
                        .into_any_element(),
                    ListRow::Task(task) => {
                        let id = task.id.clone();
                        let selected = self
                            .tasks
                            .selected
                            .as_ref()
                            .is_some_and(|selection| selection.id == id);
                        let row = selectable(format!("task-list-{id}"), selected)
                            .when(selected, |row| row.track_focus(&self.task_list_focus))
                            .rounded_none()
                            .border_b_1()
                            .border_color(rgb(LINE_SOFT))
                            .min_h(px(39.))
                            .child(status_control(self, task, cx))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .child(div().truncate().child(task.title.clone()))
                                    .child(task_row_labels(all, task)),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(rgb(MUTED))
                                    .child(due_label(task, today)),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.select_task(&id, window, cx) {
                                    this.task_list_focus.focus(window, cx);
                                }
                            }));
                        let row = self.task_reorderable(row, task, cx);
                        self.task_context_menu(row, task, cx).into_any_element()
                    }
                }
            }))
    }

    fn move_task_list_selection(
        &mut self,
        movement: ListMove,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let today = Local::now().date_naive();
        let tasks = list_rows(self.visible_tasks(library, today, cx), today)
            .into_iter()
            .enumerate()
            .filter_map(|(index, row)| match row {
                ListRow::Task(task) => Some((index, task.id.as_str())),
                ListRow::Header(_) => None,
            })
            .collect::<Vec<_>>();
        if tasks.is_empty() {
            return;
        }
        let current = self
            .tasks
            .selected
            .as_ref()
            .and_then(|selection| tasks.iter().position(|(_, id)| *id == selection.id));
        let index = match movement {
            ListMove::First => 0,
            ListMove::Last => tasks.len() - 1,
            ListMove::Step(step) => current.map_or(0, |row| {
                row.saturating_add_signed(step).min(tasks.len() - 1)
            }),
        };
        let (scroll_index, id) = tasks[index];
        let id = id.to_owned();
        if self.select_task(&id, window, cx) {
            self.task_list_focus.focus(window, cx);
            self.tasks.list_scroll.scroll_to_item(scroll_index);
        }
    }
}

enum ListMove {
    First,
    Last,
    Step(isize),
}

/// The small lines under a task's title: its parent, what it waits on, and
/// its checklist items, each as a label.
pub(super) fn task_row_labels(all: &[Task], task: &Task) -> Div {
    let label = |name: &'static str, text: String, color: u32| {
        div()
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .text_xs()
            .text_color(rgb(color))
            .child(icon(name, 11, color))
            .child(div().truncate().child(text))
    };
    div()
        .flex()
        .flex_wrap()
        .gap_x_3()
        .when_some(parent_title(all, task), |labels, parent| {
            labels.child(label("diagram-tree", parent.to_owned(), MUTED))
        })
        .when_some(waiting_label(all, task), |labels, waiting| {
            labels.child(label("time", waiting, WAITING))
        })
        .children(task.subtasks.iter().map(|item| {
            label(
                if item.completed {
                    "small-tick"
                } else {
                    "circle"
                },
                item.title.clone(),
                if item.completed {
                    MUTED
                } else {
                    TEXT_SECONDARY
                },
            )
            .when(item.completed, |item| item.line_through())
        }))
}

pub(super) fn selectable(id: String, selected: bool) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .tab_index(0)
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .text_sm()
        .rounded_sm()
        .when(selected, |row| row.bg(rgb(ACTIVE)))
        .focus(|row| row.bg(rgb(RAISED)))
        .hover(|row| row.bg(rgb(HOVER)))
}

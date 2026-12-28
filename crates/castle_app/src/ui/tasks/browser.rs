use castle_runtime::{
    AppSnapshot, Task, TaskStatus, TaskViewMode, UpdateViewPreference, compare_task_order,
};
use chrono::{Local, NaiveDate};
use gpui::{
    App, Context, Corners, Div, FontWeight, Pixels, Role, SharedString, Stateful, Window, div,
    prelude::*, px, relative, rgb, rgba,
};

use gpui_kit::base::{Checkbox, StyledExt as _};

use super::{
    CastleApp,
    form::SelectedTask,
    ordering::TaskFace,
    presentation::{DateGroup, PERSONAL, TaskGroup, default_task, due_label, task_matches},
    readable_status,
    relations::{parent_title, waiting_label},
    stone,
};
use crate::{
    theme::*,
    ui::actions::{LibraryDown, LibraryUp, NextTask, PreviousTask, TaskListFirst, TaskListLast},
    ui::brick::{self, FADED_INK, INK, Place},
    ui::controls::{completion_checkbox_with, focus_ring},
};

enum ListRow<'a> {
    /// A heading with the number of tasks below it, and how much of it is left.
    Header(DateGroup, usize, f32),
    Task(&'a Task, Ends),
    /// Height reserved for a run of rows outside the viewport.
    Space(f32),
}

const HEADER_HEIGHT: f32 = 44.;

impl ListRow<'_> {
    fn height(&self, state: &super::TasksState) -> f32 {
        match self {
            Self::Header(_, _, remaining) => HEADER_HEIGHT * remaining,
            Self::Task(task, _) => {
                let remaining = state.completing.get(&task.id).map_or(1., |c| c.remaining);
                (ROW_HEIGHT + ROW_GAP) * remaining
            }
            Self::Space(height) => *height,
        }
    }
}

/// Whether a row is the first or last one below its heading.
#[derive(Clone, Copy)]
struct Ends {
    first: bool,
    last: bool,
}

impl Ends {
    fn corners(self) -> Corners<Pixels> {
        let corner = |end: bool| px(if end { 9. } else { 3. });
        Corners {
            top_left: corner(self.first),
            top_right: corner(self.first),
            bottom_left: corner(self.last),
            bottom_right: corner(self.last),
        }
    }
}

fn list_rows<'a>(
    mut tasks: Vec<&'a Task>,
    today: NaiveDate,
    state: &super::TasksState,
) -> Vec<ListRow<'a>> {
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
        rows.push(ListRow::Header(section(group[0]), group.len(), remaining));
        rows.extend(group.iter().enumerate().map(|(index, task)| {
            let ends = Ends {
                first: index == 0,
                last: index + 1 == group.len(),
            };
            ListRow::Task(task, ends)
        }));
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
        self.tasks.list_scroll = gpui::ScrollHandle::new();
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

    /// Keep the native scroll handle and its exact scroll extent, including
    /// shrinking rows. The selected row owns keyboard focus and the light even
    /// when scrolled out of view. For a keyboard jump, lay out the destination
    /// before GPUI scrolls to it in prepaint.
    fn rows_in_view<'a>(
        &self,
        rows: Vec<ListRow<'a>>,
        selected: Option<usize>,
        reveal: bool,
        window: &Window,
    ) -> Vec<ListRow<'a>> {
        let scroll = &self.tasks.list_scroll;
        let reveal = selected.filter(|_| reveal);
        // Use the window as an upper bound even on the first frame or a resize.
        let height = f32::from(window.viewport_size().height);
        if window.is_a11y_active() || rows.len() as f32 * (ROW_HEIGHT + ROW_GAP) <= height {
            if let Some(index) = reveal {
                scroll.scroll_to_item(index);
            }
            return rows;
        }
        let total: f32 = rows.iter().map(|row| row.height(&self.tasks)).sum();
        let top = f32::from(-scroll.offset().y).max(0.);
        // Filtering near the end can clamp the scroll offset during layout.
        let start = top.min((total - height).max(0.)) - ROW_HEIGHT;
        let end = top + height + ROW_HEIGHT;
        let destination = reveal.map(|index| {
            rows[..index]
                .iter()
                .map(|row| row.height(&self.tasks))
                .sum::<f32>()
        });
        let mut visible = Vec::new();
        let mut y = 0.;
        for (index, row) in rows.into_iter().enumerate() {
            let h = row.height(&self.tasks);
            let near_destination =
                destination.is_some_and(|target| y + h >= target - height && y <= target + height);
            if selected == Some(index) || (y + h >= start && y <= end) || near_destination {
                if reveal == Some(index) {
                    scroll.scroll_to_item(visible.len());
                }
                visible.push(row);
            } else if let Some(ListRow::Space(space)) = visible.last_mut() {
                *space += h;
            } else {
                visible.push(ListRow::Space(h));
            }
            y += h;
        }
        visible
    }

    pub(super) fn render_task_list(
        &self,
        tasks: Vec<&Task>,
        today: NaiveDate,
        reveal: bool,
        covered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let rows = list_rows(tasks, today, &self.tasks);
        let selected = rows
            .iter()
            .position(|row| matches!(row, ListRow::Task(task, _) if self.task_selected(&task.id)));
        let rows = self.rows_in_view(rows, selected, reveal, window);
        let list = div()
            .id("task-date-list")
            .key_context("CastleTaskList CastleTaskBrowser")
            .when(selected.is_none(), |list| {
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
            .bg(rgb(brick::GROUND))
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
        self.task_order_keys(list, cx)
            .when(rows.is_empty(), |list| list.child(self.empty_tasks(cx)))
            .children(rows.into_iter().map(|row| {
                match row {
                    ListRow::Space(height) => div().flex_none().h(px(height)).into_any_element(),
                    ListRow::Header(group, count, remaining) => div()
                        .flex_none()
                        .h(px(HEADER_HEIGHT * remaining))
                        .overflow_hidden()
                        .opacity(remaining)
                        .px(px(17.))
                        .pt(px(9. * remaining))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(QUIET))
                        .child(group.label())
                        .child(
                            div()
                                .figures()
                                .text_color(rgb(MUTED))
                                .child(count.to_string()),
                        )
                        .into_any_element(),
                    ListRow::Task(task, ends) => {
                        let id = task.id.clone();
                        let selected = self.task_selected(&id);
                        let row_id = SharedString::from(format!("task-list-{id}"));
                        let place = Place::Task(id.clone().into());
                        let on_white = self.brick.is_on(&place);
                        let completing = self.tasks.completing.get(&id);
                        let remaining = completing.map_or(1., |completion| completion.remaining);
                        let crack = stone::Crack::animated(task, window, cx);
                        let row = task_row_frame()
                            .when(completing.is_some(), |row| {
                                row.h(px(ROW_HEIGHT * remaining))
                                    .overflow_hidden()
                                    .opacity(remaining)
                            })
                            .id(row_id.clone())
                            .debug_selector(move || row_id.to_string())
                            .when(selected, |row| row.track_focus(&self.task_list_focus))
                            .group("task-row")
                            .child(
                                self.brick
                                    .stone((selected && !covered).then_some(place))
                                    .corners(ends.corners()),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .corner_radii(ends.corners())
                                    .group_hover("task-row", |stone| {
                                        stone.bg(rgba(brick::POINTED))
                                    }),
                            )
                            .child(stone::cuts(task, crack))
                            .child(self.task_checkbox(task, on_white, cx))
                            .child(
                                self.task_row_content(task, today, on_white, crack)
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
                                    .focus_visible(|row| row.shadow(focus_ring()))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if this.on_tablet() && this.close_task_swipe(cx) {
                                            return;
                                        }
                                        if this.select_task(&id, window, cx) {
                                            this.task_list_focus.focus(window, cx);
                                        }
                                    })),
                            );
                        let row = self.task_reorderable(row, task, TaskFace::Row, cx);
                        let row = if self.on_tablet() {
                            self.swipeable_task(task, row, cx)
                        } else {
                            row
                        };
                        let row = self.task_context_menu(row, task, cx).into_any_element();
                        let row =
                            self.lift(SharedString::from(format!("task-target-{}", task.id)), row);
                        let slot = div()
                            .id(SharedString::from(format!("task-slot-{}", task.id)))
                            .flex_none()
                            .pb(px(ROW_GAP * remaining))
                            .child(row);
                        self.task_drop_zones(slot, task, cx).into_any_element()
                    }
                }
            }))
    }

    pub(super) fn task_selected(&self, id: &str) -> bool {
        self.tasks
            .selected
            .as_ref()
            .is_some_and(|selection| selection.id == id)
    }

    /// A list row as it looks while it is dragged. The white stays in the list,
    /// and the row hides the ones it passes over.
    pub(super) fn task_row_preview(&self, task: &Task, today: NaiveDate) -> Div {
        task_row_frame()
            .bg(rgb(brick::HELD))
            .rounded(brick::CORNER)
            .child(stone::task_mark(task, false))
            .child(self.task_row_content(task, today, false, stone::Crack::for_task(task)))
    }

    /// Everything in a list row after its checkbox.
    fn task_row_content(
        &self,
        task: &Task,
        today: NaiveDate,
        on_white: bool,
        crack: stone::Crack,
    ) -> Div {
        let all = self
            .library_state
            .snapshot()
            .map_or(&[][..], |library| library.tasks.as_slice());
        let title = match (on_white, task.status.is_closed()) {
            (true, _) => INK,
            (false, false) => TEXT,
            (false, true) => MUTED,
        };
        let next = waiting_label(all, task).or_else(|| {
            let step = task.subtasks.iter().find(|step| !step.completed);
            let step = step.filter(|_| !task.status.is_closed());
            step.map(|step| step.title.as_str())
                .or_else(|| parent_title(all, task))
                .map(str::to_owned)
        });
        div()
            .flex()
            .min_w_0()
            .flex_1()
            .h_full()
            .items_center()
            .gap(px(stone::GAP))
            .child(
                div()
                    .min_w_0()
                    .max_w(relative(0.64))
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(title))
                    .child(task.title.clone()),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_color(rgb(if on_white { FADED_INK } else { MUTED }))
                    .children(next),
            )
            .child(stone::steps(task, on_white).ml(px(crack.room)))
            .child(stone::due_column(task, today, on_white).ml(px(2.)))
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
                    ListRow::Task(task, _) => Some(task),
                    ListRow::Header(..) | ListRow::Space(_) => None,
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

const ROW_HEIGHT: f32 = 46.;
/// Rows of one date lie closer together than other stones.
pub(super) const ROW_GAP: f32 = 2.;

fn task_row_frame() -> Div {
    div()
        .relative()
        .flex_none()
        .h(px(ROW_HEIGHT))
        .w_full()
        .flex()
        .items_center()
        .gap(px(stone::GAP))
        .pl(px(17.))
        .text_size(px(UI_SIZE))
        .line_height(px(UI_LINE))
        // Hides the actions behind a row on iPad until it is swiped.
        .bg(rgb(brick::GROUND))
}

impl CastleApp {
    fn task_checkbox(&self, task: &Task, on_white: bool, cx: &mut Context<Self>) -> Checkbox {
        let id = task.id.clone();
        let done = task.status == TaskStatus::Done;
        completion_checkbox_with(
            stone::task_mark(task, on_white),
            format!("complete-{id}"),
            format!("Complete {}", task.title),
            done,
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
        // It takes clicks a little beyond its mark.
        .p(px(6.))
        .m(px(-6.))
    }
}

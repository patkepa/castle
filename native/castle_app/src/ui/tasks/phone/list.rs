//! The iPhone task list: a large title for the chosen list, a row of chips
//! that switches between lists, and the tasks in dated sections. Completed
//! tasks fold into one row at the end until it is opened.

use std::collections::HashMap;

use castle_runtime::{AppSnapshot, Task, TaskStatus, compare_task_order};
use chrono::{Local, NaiveDate};
use gpui::{AnyElement, Context, FontWeight, Hsla, Stateful, div, prelude::*, px, rgb, rgba};
use gpui_kit::component::{
    Selectable,
    button::{Button, ButtonCustomVariant, ButtonVariants},
};

use super::super::presentation::{DateGroup, TaskGroup, task_matches};
use crate::{
    theme::*,
    ui::{CastleApp, icons::icon, phone::tab_bar_clearance},
};

/// A chip's resting fill, as in the quick entry sheet.
const TINT: u32 = 0xffffff14;
const CHIP: f32 = 34.;

pub(super) enum PhoneRow<'a> {
    /// A section's heading, with how many tasks it holds.
    Header(DateGroup, usize),
    Task(&'a Task),
    /// The Completed section's heading, which opens and closes it.
    Completed {
        count: usize,
        open: bool,
    },
}

/// The section `task` shows in: where it was a moment ago while it lingers
/// after being completed, otherwise where its date and status put it.
fn section(task: &Task, today: NaiveDate, lingering: &HashMap<String, DateGroup>) -> DateGroup {
    lingering
        .get(&task.id)
        .copied()
        .unwrap_or_else(|| DateGroup::for_task(task, today))
}

/// Splits `tasks`, already in their saved order, into sections. Completed
/// tasks show only while `completed_open`, and their heading only while
/// `show_completed`.
pub(super) fn phone_rows<'a>(
    mut tasks: Vec<&'a Task>,
    today: NaiveDate,
    lingering: &HashMap<String, DateGroup>,
    show_completed: bool,
    completed_open: bool,
) -> Vec<PhoneRow<'a>> {
    tasks.sort_by_key(|task| section(task, today, lingering));
    let mut rows = Vec::new();
    let mut start = 0;
    while start < tasks.len() {
        let group = section(tasks[start], today, lingering);
        let end = tasks[start..]
            .iter()
            .position(|task| section(task, today, lingering) != group)
            .map_or(tasks.len(), |offset| start + offset);
        let count = end - start;
        if group == DateGroup::Completed {
            if show_completed {
                rows.push(PhoneRow::Completed {
                    count,
                    open: completed_open,
                });
                if completed_open {
                    rows.extend(tasks[start..end].iter().map(|task| PhoneRow::Task(task)));
                }
            }
        } else {
            rows.push(PhoneRow::Header(group, count));
            rows.extend(tasks[start..end].iter().map(|task| PhoneRow::Task(task)));
        }
        start = end;
    }
    rows
}

/// What a list says when it has nothing left to do.
fn empty_message(group: &TaskGroup, query: &str) -> (String, &'static str) {
    if !query.is_empty() {
        return (format!("No tasks match “{query}”"), "Try another word.");
    }
    let title = match group {
        TaskGroup::Today => "Nothing due today".to_owned(),
        TaskGroup::Upcoming => "Nothing scheduled".to_owned(),
        TaskGroup::Inbox => "Inbox is empty".to_owned(),
        TaskGroup::Completed => "Nothing completed yet".to_owned(),
        TaskGroup::All => "All done".to_owned(),
        TaskGroup::Custom(name) => format!("Nothing to do in {name}"),
    };
    (title, "Tap + to add a task.")
}

impl CastleApp {
    /// The tasks the phone list shows: those in the chosen list and status,
    /// matching the search, and any that linger after being completed.
    pub(super) fn phone_visible_tasks<'a>(
        &self,
        library: &'a AppSnapshot,
        today: NaiveDate,
        cx: &gpui::App,
    ) -> Vec<&'a Task> {
        let query = self.task_search_input.read(cx).text().trim().to_lowercase();
        let mut visible = library
            .tasks
            .iter()
            .filter(|task| {
                let listed = self.tasks.lingering.contains_key(&task.id)
                    || (self.tasks.group.matches(task, today)
                        && self.tasks.filter.is_none_or(|status| status == task.status));
                listed && task_matches(task, None, &query)
            })
            .collect::<Vec<_>>();
        visible.sort_by(|left, right| compare_task_order(left, right));
        visible
    }

    /// The Todo tab's badge: tasks late or due today, none without a library.
    pub(in crate::ui) fn phone_todo_badge(&self) -> usize {
        self.library_state.snapshot().map_or(0, |library| {
            super::super::presentation::due_count(&library.tasks, Local::now().date_naive())
        })
    }

    pub(super) fn render_phone_task_list(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        let today = Local::now().date_naive();
        let visible = self.phone_visible_tasks(library, today, cx);
        let open = visible
            .iter()
            .filter(|task| {
                task.status != TaskStatus::Done && !self.tasks.lingering.contains_key(&task.id)
            })
            .count();
        let only_done = self.tasks.filter == Some(TaskStatus::Done);
        let rows = phone_rows(
            visible,
            today,
            &self.tasks.lingering,
            // Narrowed to Done, the list is nothing but completed tasks.
            !self.tasks.hide_completed || only_done,
            self.tasks.completed_open || only_done,
        );
        let nothing_open = !rows.iter().any(|row| matches!(row, PhoneRow::Header(..)));
        let query = self.task_search_input.read(cx).text().trim().to_owned();
        // The rows follow the heading, the chips, and any filter chip and
        // empty state.
        if let Some(fresh) = self
            .tasks
            .fresh
            .as_ref()
            .filter(|fresh| !fresh.scrolled.get())
            && let Some(position) = rows
                .iter()
                .position(|row| matches!(row, PhoneRow::Task(task) if task.id == fresh.id))
        {
            let before = 2 + usize::from(self.tasks.filter.is_some()) + usize::from(nothing_open);
            self.tasks.list_scroll.scroll_to_item(before + position);
            fresh.scrolled.set(true);
        }
        div()
            .id("phone-task-list")
            .track_scroll(&self.tasks.list_scroll)
            .overflow_y_scroll()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .child(self.phone_task_heading(today, open))
            .child(self.phone_task_list_chips(library, today, cx))
            .when_some(self.tasks.filter, |list, status| {
                list.child(self.phone_status_filter_chip(status, cx))
            })
            .when(nothing_open, |list| {
                list.child(self.phone_task_empty(&query))
            })
            .children(rows.into_iter().map(|row| match row {
                PhoneRow::Header(group, count) => section_heading(group.label(), count),
                PhoneRow::Task(task) => self.phone_task_row(task, today, cx),
                PhoneRow::Completed { count, open } => {
                    self.phone_completed_heading(count, open, cx)
                }
            }))
            .child(div().flex_none().h(tab_bar_clearance()))
    }

    fn phone_task_heading(&self, today: NaiveDate, open: usize) -> gpui::Div {
        let subtitle = match self.tasks.group {
            TaskGroup::Today => today.format("%A %-d %B").to_string(),
            _ if open == 0 => "Nothing to do".to_owned(),
            _ if open == 1 => "1 to do".to_owned(),
            _ => format!("{open} to do"),
        };
        div()
            .flex_none()
            .px_4()
            .pt_1()
            .flex()
            .flex_col()
            .child(
                div()
                    .truncate()
                    .text_size(px(32.))
                    .line_height(px(40.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(TEXT))
                    .child(self.tasks.group.label().to_owned()),
            )
            .child(div().text_sm().text_color(rgb(MUTED)).child(subtitle))
    }

    /// The lists to switch between, each with how many tasks it has to do.
    fn phone_task_list_chips(
        &self,
        library: &AppSnapshot,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        let tasks = library.tasks.iter().collect::<Vec<_>>();
        let lists = [
            TaskGroup::Today,
            TaskGroup::Upcoming,
            TaskGroup::Inbox,
            TaskGroup::All,
        ]
        .into_iter()
        .chain(self.task_group_names().into_iter().map(TaskGroup::Custom));
        let chips = lists
            .enumerate()
            .map(|(index, group)| {
                let count = tasks
                    .iter()
                    .filter(|task| task.status != TaskStatus::Done && group.matches(task, today))
                    .count();
                let selected = group.same_filter(&self.tasks.group);
                let label = group.label().to_owned();
                list_chip(("phone-task-list-chip", index), selected, cx)
                    .accessibility_label(format!("{label}, {count} to do"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(div().max_w(px(160.)).truncate().child(label))
                            .when(count > 0, |chip| {
                                chip.child(
                                    div()
                                        .text_color(rgb(if selected { TEXT } else { MUTED }))
                                        .opacity(0.8)
                                        .child(count.to_string()),
                                )
                            }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_task_group(group.clone(), cx);
                    }))
            })
            .collect::<Vec<_>>();
        div()
            .id("phone-task-lists")
            .flex_none()
            .flex()
            .gap_2()
            .px_4()
            .py_3()
            .overflow_x_scroll()
            .children(chips)
    }

    /// Shows the status the list is narrowed to, and clears it when tapped.
    fn phone_status_filter_chip(&self, status: TaskStatus, cx: &mut Context<Self>) -> gpui::Div {
        div().flex_none().px_4().pb_2().flex().child(
            list_chip("phone-task-status-filter", true, cx)
                .accessibility_label(format!(
                    "Showing only {}. Show every status",
                    super::super::form::readable_status(status)
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(format!(
                            "Status: {}",
                            super::super::form::readable_status(status)
                        ))
                        .child(icon("small-cross", 16, TEXT)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tasks.filter = None;
                    cx.notify();
                })),
        )
    }

    fn phone_task_empty(&self, query: &str) -> gpui::Div {
        let (title, hint) = empty_message(&self.tasks.group, query);
        div()
            .flex_none()
            .pt_16()
            .pb_8()
            .px_8()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .child(icon("tick-circle", 40, MUTED))
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(title),
            )
            .when(self.client.is_some(), |empty| {
                empty.child(div().text_sm().text_color(rgb(MUTED)).child(hint))
            })
    }

    fn phone_completed_heading(
        &self,
        count: usize,
        open: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id("phone-task-completed")
            .flex_none()
            .h(px(48.))
            .mt_2()
            .px_4()
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .active(|row| row.bg(rgb(HOVER)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.tasks.completed_open = !this.tasks.completed_open;
                cx.notify();
            }))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(MUTED))
                    .child("Completed"),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(MUTED))
                    .child(count.to_string()),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(ACCENT_HOVER))
                    .child(if open { "Hide" } else { "Show" }),
            )
            .into_any_element()
    }
}

fn section_heading(label: &'static str, count: usize) -> AnyElement {
    let color = if label == DateGroup::Overdue.label() {
        DANGER
    } else {
        MUTED
    };
    div()
        .flex_none()
        .px_4()
        .pt_4()
        .pb_1()
        .flex()
        .items_center()
        .gap_2()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .child(div().text_color(rgb(color)).child(label))
        .child(div().text_color(rgb(MUTED)).child(count.to_string()))
        .into_any_element()
}

pub(super) fn list_chip(
    id: impl Into<gpui::ElementId>,
    selected: bool,
    cx: &mut gpui::App,
) -> Button {
    // The Kit draws a custom fill faintly, and a selected button in its
    // full "active" color, which is how the chosen list stands out.
    let pressed: Hsla = if selected {
        rgb(ACCENT).into()
    } else {
        rgba(0xffffff24).into()
    };
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(rgba(TINT).into())
                .foreground(rgb(if selected { TEXT } else { TEXT_SECONDARY }).into())
                .hover(rgba(TINT).into())
                .active(pressed),
        )
        .selected(selected)
        .h(px(CHIP))
        .px_3()
        .rounded_full()
        .flex_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: &str, date: &str, status: TaskStatus) -> Task {
        Task {
            id: id.into(),
            note_id: format!("tasks/{id}"),
            route: format!("/note/tasks/{id}"),
            title: id.into(),
            description: String::new(),
            status,
            target_date: date.into(),
            target_time: String::new(),
            estimate_minutes: 0,
            created_at: String::new(),
            completed_at: String::new(),
            sort_order: 0.,
            modified_at: String::new(),
            tags: Vec::new(),
            people: Vec::new(),
            subtasks: Vec::new(),
        }
    }

    fn shape(rows: &[PhoneRow<'_>]) -> Vec<String> {
        rows.iter()
            .map(|row| match row {
                PhoneRow::Header(group, count) => format!("{} {count}", group.label()),
                PhoneRow::Task(task) => task.id.clone(),
                PhoneRow::Completed { count, open } => format!("Completed {count} {open}"),
            })
            .collect()
    }

    #[test]
    fn completed_tasks_fold_into_one_row_until_opened() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let late = task("late", "2026-12-04", TaskStatus::Todo);
        let due = task("due", "2026-12-05", TaskStatus::InProgress);
        let done = task("done", "2026-12-05", TaskStatus::Done);
        let tasks = vec![&done, &due, &late];
        let none = HashMap::new();
        assert_eq!(
            shape(&phone_rows(tasks.clone(), today, &none, true, false)),
            [
                "Overdue 1",
                "late",
                "Due today 1",
                "due",
                "Completed 1 false"
            ]
        );
        assert_eq!(
            shape(&phone_rows(tasks.clone(), today, &none, true, true)),
            [
                "Overdue 1",
                "late",
                "Due today 1",
                "due",
                "Completed 1 true",
                "done"
            ]
        );
        assert_eq!(
            shape(&phone_rows(tasks, today, &none, false, true)),
            ["Overdue 1", "late", "Due today 1", "due"]
        );
    }

    #[test]
    fn a_task_just_completed_stays_in_its_section() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let first = task("first", "2026-12-05", TaskStatus::Done);
        let second = task("second", "2026-12-05", TaskStatus::Todo);
        let lingering = HashMap::from([("first".to_owned(), DateGroup::Today)]);
        assert_eq!(
            shape(&phone_rows(
                vec![&first, &second],
                today,
                &lingering,
                true,
                false
            )),
            ["Due today 2", "first", "second"]
        );
    }

    #[test]
    fn empty_lists_say_why() {
        assert_eq!(empty_message(&TaskGroup::Today, "").0, "Nothing due today");
        assert_eq!(
            empty_message(&TaskGroup::Custom("Home".into()), "").0,
            "Nothing to do in Home"
        );
        assert_eq!(
            empty_message(&TaskGroup::All, "milk").0,
            "No tasks match “milk”"
        );
    }
}

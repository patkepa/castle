//! One-step changes made from a row's swipe actions or its long-press menu,
//! such as moving a task to tomorrow or into another group. Each saves at
//! once and offers Undo.

use castle_runtime::{Task, TaskFields};
use chrono::NaiveDate;
use gpui::Context;

use super::{
    super::{
        form::fields_from_task,
        presentation::{GROUP_TAG, tag_value},
    },
    TaskUndo,
};
use crate::ui::CastleApp;

/// `task`'s fields due on `date`, or undated. An undated task keeps no time.
pub(super) fn with_date(task: &Task, date: Option<NaiveDate>) -> TaskFields {
    let mut fields = fields_from_task(task);
    match date {
        Some(date) => fields.target_date = date.format("%Y-%m-%d").to_string(),
        None => {
            fields.target_date.clear();
            fields.target_time.clear();
            fields.recurrence = None;
            fields.reminder_minutes = None;
        }
    }
    fields
}

/// `task`'s fields in `group`, or in no group, which is the Inbox.
pub(super) fn with_group(task: &Task, group: Option<&str>) -> TaskFields {
    let mut fields = fields_from_task(task);
    fields.tags.retain(|tag| {
        !tag.get(..GROUP_TAG.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(GROUP_TAG))
    });
    if let Some(group) = group.map(str::trim).filter(|group| !group.is_empty()) {
        fields.tags.push(format!("{GROUP_TAG}{group}"));
    }
    fields
}

/// What a toast says after `task` moves into `group`.
pub(super) fn group_message(task: &Task, group: Option<&str>) -> String {
    match group {
        Some(group) => format!("Moved ‘{}’ to {group}", task.title),
        None => format!("Moved ‘{}’ to Inbox", task.title),
    }
}

/// Whether `task` already sits in `group`, or in the Inbox when `None`.
pub(super) fn in_group(task: &Task, group: Option<&str>) -> bool {
    let current = tag_value(&task.tags, GROUP_TAG);
    match group {
        Some(group) => current.eq_ignore_ascii_case(group),
        None => current.is_empty(),
    }
}

impl CastleApp {
    /// Saves `fields` over the task's own, and shows `message` with an Undo
    /// that puts the old ones back.
    pub(super) fn quick_update_task(
        &mut self,
        task: &Task,
        fields: TaskFields,
        message: String,
        cx: &mut Context<Self>,
    ) {
        let before = fields_from_task(task);
        if before == fields || self.client.is_none() || self.tasks.busy.contains(&task.id) {
            return;
        }
        let task_id = task.id.clone();
        let Some(revision) = self.task_revision(task) else {
            return;
        };
        if self.tasks.drafts.contains_key(&task.id) {
            return;
        }
        self.queue_task_fields(task, fields, false, cx);
        self.show_task_toast(
            message,
            Some(TaskUndo::Fields {
                task_id,
                fields: Box::new(before),
                revision,
            }),
            cx,
        );
    }

    pub(in crate::ui::tasks) fn set_phone_task_date(
        &mut self,
        task_id: &str,
        date: Option<NaiveDate>,
        label: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = self.find_task(task_id) else {
            return;
        };
        let message = match date {
            Some(_) => format!("Moved ‘{}’ to {label}", task.title),
            None => format!("Removed the date from ‘{}’", task.title),
        };
        self.quick_update_task(&task, with_date(&task, date), message, cx);
    }

    pub(in crate::ui::tasks) fn set_phone_task_group(
        &mut self,
        task_id: &str,
        group: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = self.find_task(task_id) else {
            return;
        };
        let group = group
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty());
        if in_group(&task, group) {
            return;
        }
        let message = group_message(&task, group);
        self.quick_update_task(&task, with_group(&task, group), message, cx);
    }

    /// A copy of the task with `id` in the open library.
    pub(super) fn find_task(&self, id: &str) -> Option<Task> {
        if let Some(saved) = self.tasks.acknowledged.get(id) {
            return Some(saved.task.clone());
        }
        self.library_state
            .snapshot()?
            .tasks
            .iter()
            .find(|task| task.id == id)
            .cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use castle_runtime::TaskStatus;

    fn task(tags: &[&str]) -> Task {
        Task {
            id: "task".into(),
            note_id: "tasks/task".into(),
            route: "/note/tasks/task".into(),
            title: "Water plants".into(),
            description: String::new(),
            status: TaskStatus::Todo,
            target_date: "2026-12-05".into(),
            target_time: "09:00".into(),
            estimate_minutes: 0,
            created_at: String::new(),
            completed_at: String::new(),
            sort_order: 0.,
            modified_at: String::new(),
            tags: tags.iter().map(|tag| (*tag).into()).collect(),
            people: Vec::new(),
            subtasks: Vec::new(),
            ..Default::default()
        }
    }

    #[test]
    fn rescheduling_keeps_the_time_and_clearing_drops_it() {
        let moved = with_date(&task(&[]), NaiveDate::from_ymd_opt(2026, 12, 7));
        assert_eq!(
            (moved.target_date.as_str(), moved.target_time.as_str()),
            ("2026-12-07", "09:00")
        );
        let cleared = with_date(&task(&[]), None);
        assert_eq!(
            (cleared.target_date.as_str(), cleared.target_time.as_str()),
            ("", "")
        );
    }

    #[test]
    fn moving_groups_replaces_only_the_group_tag() {
        let task = task(&["Group:Home", "urgent", "deadline:2026-12-10"]);
        assert_eq!(
            with_group(&task, Some("Work")).tags,
            ["urgent", "deadline:2026-12-10", "group:Work"]
        );
        assert_eq!(
            with_group(&task, None).tags,
            ["urgent", "deadline:2026-12-10"]
        );
        assert!(in_group(&task, Some("home")));
        assert!(!in_group(&task, None));
        assert_eq!(group_message(&task, None), "Moved ‘Water plants’ to Inbox");
    }
}

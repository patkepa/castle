//! The iPhone task screen's state: every field is edited in place and saved
//! on its own, with no Save button.
//!
//! An edit lands in `pending`, which the screen shows at once, and is sent
//! as one update. While a save is in flight, later edits gather in
//! `pending` and go out together once the library reflects the earlier
//! save, so no edit is built on fields that a save is still changing.

use castle_runtime::{Task, TaskCommand, TaskFields};
use chrono::{Datelike, NaiveDate};
use gpui::{AppContext as _, Context, Entity, Subscription, Window};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};

use super::super::{
    form::fields_from_task,
    presentation::{DEADLINE_TAG, GROUP_TAG, tag_value},
};
use crate::ui::CastleApp;

/// A row on the task screen that opens an editor beneath it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::tasks) enum DetailRow {
    Due,
    Time,
    Deadline,
    Group,
    Tags,
    People,
    Estimate,
}

pub(in crate::ui) struct TaskDetail {
    pub(super) id: String,
    pub(super) title: Entity<TextareaState>,
    pub(super) notes: Entity<TextareaState>,
    pub(super) new_tag: Entity<InputState>,
    /// The row whose editor shows, if any.
    pub(super) open: Option<DetailRow>,
    /// The first day of the month the date editor shows.
    pub(super) month: NaiveDate,
    /// Edits not yet in the library.
    pending: Option<TaskFields>,
    /// The source revision the last save was built on. The next waits for
    /// the library to move past it.
    sent_on: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl TaskDetail {
    pub(super) fn new(task: &Task, window: &mut Window, cx: &mut Context<CastleApp>) -> Self {
        let title = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .placeholder("Title")
                .default_value(task.title.clone())
        });
        let notes = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 12)
                .placeholder("Notes")
                .default_value(task.description.clone())
        });
        let new_tag = cx.new(|cx| InputState::new(window, cx).placeholder("Add a tag"));
        let subscriptions = vec![
            cx.subscribe_in(&title, window, |this, title, event, window, cx| {
                match event {
                    // The title is one paragraph: Return finishes it.
                    InputEvent::Change if title.read(cx).value().contains('\n') => {
                        let text = title.read(cx).value().replace('\n', " ");
                        title.update(cx, |title, cx| title.set_value(text, window, cx));
                        this.focus_shell(window, cx);
                        this.save_phone_detail_text(cx);
                    }
                    InputEvent::Blur => this.save_phone_detail_text(cx),
                    _ => {}
                }
            }),
            cx.subscribe_in(&notes, window, |this, _, event, _, cx| {
                if let InputEvent::Blur = event {
                    this.save_phone_detail_text(cx);
                }
            }),
            cx.subscribe_in(&new_tag, window, |this, input, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    let text = input.read(cx).value().to_string();
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                    this.edit_phone_detail(cx, |fields| add_tags(fields, &text));
                }
            }),
        ];
        Self {
            id: task.id.clone(),
            title,
            notes,
            new_tag,
            open: None,
            month: month_of(task),
            pending: None,
            sent_on: None,
            _subscriptions: subscriptions,
        }
    }

    /// The fields the screen shows: the edits not yet saved, or `task`'s.
    pub(super) fn fields(&self, task: &Task) -> TaskFields {
        self.pending
            .clone()
            .unwrap_or_else(|| fields_from_task(task))
    }
}

/// The first day of the month holding `task`'s due date, or this month's.
fn month_of(task: &Task) -> NaiveDate {
    let date = NaiveDate::parse_from_str(&task.target_date, "%Y-%m-%d")
        .unwrap_or_else(|_| chrono::Local::now().date_naive());
    date.with_day0(0).unwrap_or(date)
}

/// Adds each comma-separated tag in `text` that `fields` lacks.
pub(super) fn add_tags(fields: &mut TaskFields, text: &str) {
    for tag in text
        .split(',')
        .map(|tag| tag.trim().trim_start_matches('#'))
    {
        if !tag.is_empty()
            && !fields
                .tags
                .iter()
                .any(|known| known.eq_ignore_ascii_case(tag))
        {
            fields.tags.push(tag.to_owned());
        }
    }
}

/// Replaces the reserved tag starting with `prefix` by `prefix` + `value`,
/// or drops it when `value` is empty.
pub(super) fn set_reserved(fields: &mut TaskFields, prefix: &str, value: &str) {
    fields.tags.retain(|tag| {
        !tag.get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    });
    if !value.is_empty() {
        fields.tags.push(format!("{prefix}{value}"));
    }
}

pub(super) fn deadline(fields: &TaskFields) -> &str {
    tag_value(&fields.tags, DEADLINE_TAG)
}

pub(super) fn group(fields: &TaskFields) -> &str {
    tag_value(&fields.tags, GROUP_TAG)
}

impl CastleApp {
    /// Opens the task screen for `id`, with `row`'s editor showing.
    pub(in crate::ui::tasks) fn open_phone_task_detail(
        &mut self,
        id: &str,
        row: Option<DetailRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.select_task(id, window, cx) {
            return;
        }
        if let Some(detail) = self.tasks.detail.as_mut() {
            detail.open = row;
        }
        cx.notify();
    }

    /// Makes the task screen's state for the selected task, keeping the
    /// one it has.
    pub(in crate::ui::tasks) fn prepare_phone_task_detail(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self
            .tasks
            .selected
            .as_ref()
            .map(|selected| selected.id.clone())
        else {
            self.tasks.detail = None;
            return;
        };
        if self
            .tasks
            .detail
            .as_ref()
            .is_some_and(|detail| detail.id == id)
        {
            return;
        }
        self.close_phone_task_detail(cx);
        self.tasks.detail = self
            .find_task(&id)
            .map(|task| TaskDetail::new(&task, window, cx));
        // The checklist's new item reads as a row of the list, not a field.
        if let Some(selected) = &self.tasks.selected {
            selected.checklist.update(cx, |input, cx| {
                input.set_plain(true);
                cx.notify();
            });
        }
    }

    /// Changes the shown task's fields with `edit`, and saves them.
    pub(super) fn edit_phone_detail(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut TaskFields),
    ) {
        let Some(task) = self
            .tasks
            .detail
            .as_ref()
            .and_then(|detail| self.find_task(&detail.id))
        else {
            return;
        };
        let Some(detail) = self.tasks.detail.as_mut() else {
            return;
        };
        let mut fields = detail.fields(&task);
        edit(&mut fields);
        detail.pending = Some(fields);
        self.flush_phone_detail(cx);
        cx.notify();
    }

    /// Saves the title and notes as typed, if they changed. An emptied
    /// title is put back, since a task needs one.
    pub(super) fn save_phone_detail_text(&mut self, cx: &mut Context<Self>) {
        let Some(detail) = self.tasks.detail.as_ref() else {
            return;
        };
        let title = detail.title.read(cx).value().trim().to_owned();
        let notes = detail.notes.read(cx).value().trim_end().to_owned();
        self.edit_phone_detail(cx, |fields| {
            if !title.is_empty() {
                fields.title = title;
            }
            fields.description = notes;
        });
    }

    /// Sends the pending edits once no save is in flight and the library
    /// reflects the last one. Drops them once the library matches.
    pub(in crate::ui::tasks) fn flush_phone_detail(&mut self, cx: &mut Context<Self>) {
        let Some(detail) = self.tasks.detail.as_ref() else {
            return;
        };
        let Some(pending) = detail.pending.clone() else {
            return;
        };
        let Some(task) = self.find_task(&detail.id) else {
            return;
        };
        if pending == fields_from_task(&task) {
            if let Some(detail) = self.tasks.detail.as_mut() {
                detail.pending = None;
                detail.sent_on = None;
            }
            return;
        }
        let revision = self.library_state.snapshot().and_then(|library| {
            library
                .task_source_revision(&task.note_id)
                .map(str::to_owned)
        });
        if self.tasks.busy.contains(&task.id) || revision == detail.sent_on {
            return;
        }
        if let Some(detail) = self.tasks.detail.as_mut() {
            detail.sent_on = revision;
        }
        self.mutate_task(task.id, TaskCommand::Update { fields: pending }, cx);
    }

    /// After a save of task `id` fails, shows the library's fields again.
    pub(in crate::ui::tasks) fn drop_phone_detail_edits(&mut self, id: &str) {
        if let Some(detail) = self.tasks.detail.as_mut().filter(|detail| detail.id == id) {
            detail.pending = None;
            detail.sent_on = None;
        }
    }

    /// Leaves the task screen, saving what was typed.
    pub(in crate::ui::tasks) fn close_phone_task_detail(&mut self, cx: &mut Context<Self>) {
        self.save_phone_detail_text(cx);
        // A save still waiting goes out from here, after the screen is gone.
        let pending = self
            .tasks
            .detail
            .take()
            .and_then(|detail| detail.pending.map(|fields| (detail.id, fields)));
        if let Some((id, fields)) = pending
            && !self.tasks.busy.contains(&id)
            && self
                .find_task(&id)
                .is_some_and(|task| fields_from_task(&task) != fields)
        {
            self.mutate_task(id, TaskCommand::Update { fields }, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use castle_runtime::TaskStatus;

    fn fields(tags: &[&str]) -> TaskFields {
        TaskFields {
            title: "Task".into(),
            description: String::new(),
            status: TaskStatus::Todo,
            target_date: String::new(),
            target_time: String::new(),
            estimate_minutes: 0,
            people_ids: Vec::new(),
            tags: tags.iter().map(|tag| (*tag).into()).collect(),
        }
    }

    #[test]
    fn typed_tags_skip_hashes_blanks_and_ones_already_there() {
        let mut fields = fields(&["home"]);
        add_tags(&mut fields, "#errands, , Home,urgent");
        assert_eq!(fields.tags, ["home", "errands", "urgent"]);
    }

    #[test]
    fn reserved_tags_are_replaced_or_cleared() {
        let mut fields = fields(&["Deadline:2026-12-01", "home"]);
        set_reserved(&mut fields, DEADLINE_TAG, "2026-12-24");
        assert_eq!(deadline(&fields), "2026-12-24");
        assert_eq!(fields.tags, ["home", "deadline:2026-12-24"]);
        set_reserved(&mut fields, DEADLINE_TAG, "");
        assert_eq!(fields.tags, ["home"]);
    }
}

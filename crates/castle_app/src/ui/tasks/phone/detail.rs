//! The iPhone task screen's state: every field is edited in place and saved
//! on its own, with no Save button.

use castle_runtime::{Task, TaskFields};
use chrono::{Datelike, NaiveDate};
use gpui::{AppContext as _, Context, Entity, Focusable, Subscription, Window};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};

use super::super::{
    form::editable_description,
    presentation::{DEADLINE_TAG, GROUP_TAG, tag_value},
};
use crate::ui::{
    CastleApp,
    note_editor::{NoteEditor, NoteEvent},
};

/// A row on the task screen that opens an editor beneath it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::tasks) enum DetailRow {
    Due,
    Time,
    Deadline,
    Repeat,
    Reminder,
    Group,
    Tags,
    People,
    Estimate,
}

pub(in crate::ui) struct TaskDetail {
    pub(super) id: String,
    pub(super) title: Entity<TextareaState>,
    pub(super) notes: Entity<NoteEditor>,
    pub(super) new_tag: Entity<InputState>,
    /// The row whose editor shows, if any.
    pub(super) open: Option<DetailRow>,
    pub(super) expanded: bool,
    pub(super) status_open: bool,
    /// The first day of the month the date editor shows.
    pub(super) month: NaiveDate,
    // Track the actual text last observed in each input. A blur or Back
    // must never copy stale values over a newer library snapshot.
    last_title: String,
    last_notes: String,
    _subscriptions: Vec<Subscription>,
}

impl TaskDetail {
    pub(super) fn new(
        task: &Task,
        fields: TaskFields,
        brick: crate::ui::brick::Brick,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) -> Self {
        let title = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .placeholder("Title")
                .default_value(fields.title.clone())
        });
        let description = editable_description(&fields.description);
        let notes = NoteEditor::field(description, "Notes", &task.note_id, cx);
        notes.update(cx, |notes, _| notes.auto_grow(brick));
        let scope = notes.read(cx).scope().clone();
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
                    InputEvent::Change => this.capture_phone_task_text(true, cx),
                    InputEvent::Blur => this.save_phone_detail_text(cx),
                    _ => {}
                }
            }),
            cx.subscribe(&notes, |this, _, event, cx| {
                if matches!(event, NoteEvent::Edited | NoteEvent::Undo | NoteEvent::Redo) {
                    this.capture_phone_task_text(true, cx);
                }
            }),
            cx.on_focus_out(&scope, window, |this, _, _, cx| {
                this.save_phone_detail_text(cx)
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
            expanded: false,
            status_open: false,
            month: month_of(task),
            last_title: fields.title,
            last_notes: description.to_owned(),
            _subscriptions: subscriptions,
        }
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
        self.tasks.detail = self.find_task(&id).map(|task| {
            TaskDetail::new(
                &task,
                self.phone_task_fields(&task),
                self.brick.clone(),
                window,
                cx,
            )
        });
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
        let mut fields = self.phone_task_fields(&task);
        edit(&mut fields);
        self.queue_task_fields(&task, fields, false, cx);
    }

    fn capture_phone_task_text(&mut self, typing: bool, cx: &mut Context<Self>) {
        let Some(detail) = self.tasks.detail.as_mut() else {
            return;
        };
        let id = detail.id.clone();
        let title = detail.title.read(cx).value().to_string();
        let notes = detail.notes.read(cx).markdown().to_owned();
        let changed_title = title != detail.last_title && !title.trim().is_empty();
        let changed_notes = notes != detail.last_notes;
        detail.last_title = title.clone();
        detail.last_notes = notes.clone();
        if !(changed_title || changed_notes) {
            return;
        }
        let Some(task) = self.find_task(&id) else {
            return;
        };
        let mut fields = self.phone_task_fields(&task);
        if changed_title {
            fields.title = title.trim().to_owned();
        }
        if changed_notes {
            fields.description = notes.trim_end().to_owned();
        }
        self.queue_task_fields(&task, fields, typing, cx);
    }

    pub(in crate::ui::tasks) fn save_phone_detail_text(&mut self, cx: &mut Context<Self>) {
        self.capture_phone_task_text(false, cx);
        if let Some(id) = self.tasks.detail.as_ref().map(|d| d.id.clone()) {
            self.flush_task_draft(&id, cx);
        }
    }

    pub(in crate::ui) fn refresh_phone_task_text(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(detail) = self.tasks.detail.as_ref() else {
            return;
        };
        if self.tasks.drafts.contains_key(&detail.id) {
            return;
        }
        let Some(task) = self.find_task(&detail.id) else {
            return;
        };
        let detail = self.tasks.detail.as_mut().unwrap();
        if detail.last_title != task.title
            && detail.title.read(cx).value().as_ref() == detail.last_title.as_str()
            && !detail.title.focus_handle(cx).is_focused(window)
        {
            detail.last_title.clone_from(&task.title);
            detail
                .title
                .update(cx, |input, cx| input.set_value(task.title, window, cx));
        }
        let description = editable_description(&task.description);
        if detail.last_notes != description
            && detail.notes.read(cx).markdown() == detail.last_notes
            && !detail.notes.read(cx).scope().contains_focused(window, cx)
        {
            description.clone_into(&mut detail.last_notes);
            detail.notes.update(cx, |input, cx| {
                input.reset_field(description.to_owned(), cx)
            });
        }
    }

    pub(in crate::ui::tasks) fn close_phone_task_detail(&mut self, cx: &mut Context<Self>) {
        self.save_phone_detail_text(cx);
        self.tasks.detail = None;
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
            recurrence: None,
            reminder_minutes: None,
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

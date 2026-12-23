//! A save belongs to the project and task, independently of the visible screen.
//! Journal the most recent intent before dispatching it. Only an acknowledgement
//! for this task can advance the revision used by the next write.
use std::{collections::HashMap, path::Path, time::Duration};

use castle_runtime::{Task, TaskCommand, TaskFields, TaskMutationResult};
use gpui::Context;
use serde::{Deserialize, Serialize};

use super::super::{TaskEdit, form::fields_from_task, recovery};
use crate::ui::CastleApp;

#[derive(Serialize, Deserialize)]
pub(in crate::ui::tasks) struct TaskDraft {
    revision: String,
    base: TaskFields,
    pub(super) fields: TaskFields,
    sent: Option<TaskFields>,
    #[serde(default)]
    undo: bool,
    #[serde(skip)]
    pub(super) error: Option<String>,
    #[serde(skip)]
    change: u64,
}

impl TaskDraft {
    // Preserve normalization, changes to other fields and automatic rescheduling
    // from the acknowledged save. Undo explicitly restores the previous schedule.
    fn rebase(&mut self, current: TaskFields, revision: String) {
        let previous = self.sent.take().unwrap_or_else(|| self.base.clone());
        macro_rules! carry {
            ($($name:ident),*) => {
                $(if self.fields.$name == previous.$name {
                    self.fields.$name = current.$name.clone();
                })*
            }
        }
        carry!(title, description, estimate_minutes, people_ids);
        if !self.undo {
            carry!(
                status,
                target_date,
                target_time,
                tags,
                recurrence,
                reminder_minutes
            );
        }
        self.base = current;
        self.revision = revision;
        self.error = None;
    }
}

impl CastleApp {
    fn journal_task_drafts(&mut self) {
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let path = recovery::path(self.launcher.cache_root(), &library.project_path, "edits");
        let value = (!self.tasks.drafts.is_empty()).then_some(&self.tasks.drafts);
        if let Err(error) = recovery::save(&path, value) {
            self.tasks.notice = Some(format!("Could not store task recovery data. {error}"));
        }
    }

    pub(in crate::ui) fn recover_task_drafts(&mut self, project: &Path, cx: &mut Context<Self>) {
        if !self.on_phone() {
            return;
        }
        let path = recovery::path(self.launcher.cache_root(), project, "edits");
        let drafts: HashMap<String, TaskDraft> = match recovery::load(&path) {
            Ok(drafts) => drafts,
            Err(e) => {
                self.tasks.notice = Some(format!("Could not read task drafts. {e}"));
                return;
            }
        };
        if drafts.is_empty() {
            return;
        }
        for (id, mut draft) in drafts {
            if let Some(task) = self.find_task(&id)
                && let Some(revision) = self.task_revision(&task)
            {
                let current = fields_from_task(&task);
                if current == draft.fields {
                    continue;
                }
                // A crash between commit and acknowledgement may leave the
                // preceding edit already applied. Replay only the remaining edit.
                if draft.sent.as_ref() == Some(&current) || current == draft.base {
                    draft.sent = None;
                    draft.revision = revision;
                    draft.base = current;
                } else {
                    draft.error = Some("The task changed while Castle was closed.".into());
                }
            } else {
                draft.error = Some("This task is missing. Restore it to retry.".into());
            }
            self.tasks.drafts.insert(id, draft);
        }
        self.journal_task_drafts();
        for id in self.tasks.drafts.keys().cloned().collect::<Vec<_>>() {
            self.flush_task_draft(&id, cx);
        }
    }

    pub(super) fn task_revision(&self, task: &Task) -> Option<String> {
        if let Some(saved) = self.tasks.acknowledged.get(&task.id) {
            return Some(saved.source.revision.clone());
        }
        self.library_state
            .snapshot()?
            .task_source_revision(&task.note_id)
            .map(str::to_owned)
    }

    pub(super) fn phone_task_fields(&self, task: &Task) -> TaskFields {
        self.tasks
            .drafts
            .get(&task.id)
            .map(|d| d.fields.clone())
            .unwrap_or_else(|| {
                fields_from_task(
                    self.tasks
                        .acknowledged
                        .get(&task.id)
                        .map_or(task, |saved| &saved.task),
                )
            })
    }

    pub(super) fn queue_task_fields(
        &mut self,
        task: &Task,
        fields: TaskFields,
        typing: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(revision) = self.task_revision(task) else {
            return;
        };
        if self.phone_task_fields(task) == fields {
            return;
        }
        self.invalidate_task_undo(&task.id);
        let draft = self
            .tasks
            .drafts
            .entry(task.id.clone())
            .or_insert_with(|| TaskDraft {
                revision,
                base: fields_from_task(task),
                fields: TaskFields::default(),
                sent: None,
                error: None,
                undo: false,
                change: 0,
            });
        draft.fields = fields;
        draft.change += 1;
        if typing {
            let change = draft.change;
            let id = task.id.clone();
            let epoch = self.library_state.active_epoch();
            self.journal_task_drafts();
            let timer = cx.background_executor().timer(Duration::from_millis(350));
            cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |this, cx| {
                    if this.library_state.active_epoch() == epoch
                        && this
                            .tasks
                            .drafts
                            .get(&id)
                            .is_some_and(|d| d.change == change)
                    {
                        this.flush_task_draft(&id, cx);
                    }
                });
            })
            .detach();
        } else {
            self.flush_task_draft(&task.id, cx);
        }
        cx.notify();
    }

    pub(super) fn undo_task_fields(
        &mut self,
        id: String,
        fields: TaskFields,
        revision: String,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = self.find_task(&id) else {
            return;
        };
        self.tasks.lingering.remove(&id);
        let draft = self
            .tasks
            .drafts
            .entry(id.clone())
            .or_insert_with(|| TaskDraft {
                revision,
                base: fields_from_task(&task),
                fields: TaskFields::default(),
                sent: None,
                error: None,
                undo: true,
                change: 0,
            });
        draft.fields = fields;
        draft.undo = true;
        self.flush_task_draft(&id, cx);
    }

    pub(super) fn flush_task_draft(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(draft) = self.tasks.drafts.get_mut(id) else {
            return;
        };
        if self.tasks.busy.contains(id) || draft.error.is_some() {
            self.journal_task_drafts();
            return;
        }
        if draft.base == draft.fields && !draft.undo {
            self.tasks.drafts.remove(id);
            self.journal_task_drafts();
            return;
        }
        let fields = draft.fields.clone();
        let revision = draft.revision.clone();
        draft.sent = Some(fields.clone());
        let only_status = draft.base.status != fields.status && {
            let mut other = fields.clone();
            other.status = draft.base.status;
            other == draft.base
        };
        let command = if only_status {
            TaskCommand::ChangeStatus {
                status: fields.status,
            }
        } else {
            TaskCommand::Update { fields }
        };
        self.journal_task_drafts();
        self.run_task_edit_at(
            id.to_owned(),
            TaskEdit::Command(command),
            Some(revision),
            cx,
        );
    }

    pub(in crate::ui::tasks) fn finish_task_draft(
        &mut self,
        id: &str,
        saved: Option<&TaskMutationResult>,
        error: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.tasks.drafts.get_mut(id) else {
            return;
        };
        if let Some(error) = error {
            draft.error = Some(error.into());
            self.tasks.lingering.remove(id);
            self.invalidate_task_undo(id);
            self.journal_task_drafts();
            return;
        }
        // A child or blocking relation can write only the other task's
        // source. Its revision cannot be used for a queued edit to this one.
        if let Some(saved) = saved.filter(|s| s.source.note_id == s.task.note_id) {
            // The session publishes before replying, but GPUI may handle the
            // reply first. Base subsequent edits on the acknowledged source.
            if let Some(visible) = self
                .library_state
                .snapshot()
                .and_then(|library| library.task_source_revision(&saved.task.note_id))
                && visible != saved.source.revision
                && (visible == draft.revision || self.tasks.acknowledged.contains_key(id))
            {
                self.tasks.acknowledged.insert(id.to_owned(), saved.clone());
            }
            let complete = draft.sent.as_ref() == Some(&draft.fields);
            let revision = saved.source.revision.clone();
            if complete {
                self.tasks.drafts.remove(id);
                self.confirm_task_undo(id, revision);
                self.journal_task_drafts();
                return;
            }
            draft.rebase(fields_from_task(&saved.task), revision);
        }
        self.flush_task_draft(id, cx);
    }

    pub(super) fn retry_task_draft(&mut self, id: &str, use_mine: bool, cx: &mut Context<Self>) {
        let Some(task) = self.find_task(id) else {
            return;
        };
        let Some(revision) = self.task_revision(&task) else {
            return;
        };
        let Some(draft) = self.tasks.drafts.get_mut(id) else {
            return;
        };
        draft.sent = None;
        if use_mine {
            draft.rebase(fields_from_task(&task), revision);
        }
        draft.error = None;
        self.flush_task_draft(id, cx);
        cx.notify();
    }

    pub(super) fn discard_task_draft(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.tasks.busy.contains(id) {
            self.tasks.drafts.remove(id);
            self.journal_task_drafts();
            cx.notify();
        }
    }

    pub(super) fn draft_conflicts(&self, id: &str) -> bool {
        self.find_task(id)
            .and_then(|task| self.task_revision(&task))
            .is_some_and(|revision| {
                self.tasks
                    .drafts
                    .get(id)
                    .is_some_and(|d| d.revision != revision)
            })
    }
}

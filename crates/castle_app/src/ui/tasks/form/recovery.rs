//! Explicit Save forms (including quick capture) resume for review. Never
//! automatically replay a create whose reply may have been lost at shutdown.
use super::super::recovery;
use super::*;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Default)]
pub(in crate::ui::tasks) struct FormRecovery {
    active: Option<Draft>,
    offered: Vec<Draft>,
}

type InputValues = [String; FIELDS.len()];

#[derive(Serialize, Deserialize, PartialEq)]
struct Draft {
    original: TaskFields,
    editing: Option<(String, String)>,
    // Raw inputs preserve partially entered dates and other invalid values.
    inputs: InputValues,
    status: TaskStatus,
    recurrence: Option<TaskRecurrence>,
    reminder: Option<u32>,
    people: Vec<String>,
    mode: FormMode,
    submitting: bool,
}

impl Draft {
    fn capture(form: &TaskForm, cx: &App) -> Option<Self> {
        if !form.dirty(cx) || (form.is_quick() && form.inputs[0].text(cx).trim().is_empty()) {
            return None;
        }
        Some(Self {
            original: form.original_fields.clone(),
            editing: form.editing.clone(),
            inputs: form
                .inputs
                .each_ref()
                .map(|input| input.text(cx).to_owned()),
            status: form.status,
            recurrence: form.recurrence,
            reminder: form.reminder_minutes,
            people: form.people.clone(),
            mode: form.mode,
            submitting: form.busy,
        })
    }

    fn resume(
        self,
        library: Option<&AppSnapshot>,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) -> TaskForm {
        // Restore inline edits in a full form even when that task is no
        // longer selected. Retain the original revision for conflict checks.
        let mode = if matches!(self.mode, FormMode::Inline(_)) {
            FormMode::Full
        } else {
            self.mode
        };
        let mut initial = self.original.clone();
        initial.status = self.status;
        let mut form = TaskForm::new(initial, self.editing, mode, library, window, cx);
        form.original_fields = self.original;
        form.recurrence = self.recurrence;
        form.reminder_minutes = self.reminder;
        form.people = self.people;
        for (input, text) in form.inputs.iter().zip(self.inputs) {
            input.set_text(text, cx);
        }
        if self.submitting {
            form.error = Some(
                "The previous save was interrupted. Check the task list before saving again."
                    .into(),
            );
        }
        form
    }
}

impl CastleApp {
    pub(in crate::ui) fn load_task_forms(&mut self, project: &Path) {
        let path = recovery::path(self.launcher.cache_root(), project, "forms");
        match recovery::load(&path) {
            Ok(forms) => self.tasks.forms.offered = forms,
            Err(error) => {
                self.tasks.notice = Some(format!("Could not read unfinished task forms. {error}"))
            }
        }
    }

    pub(in crate::ui) fn journal_task_form(&mut self, cx: &App) {
        let forms = &mut self.tasks.forms;
        if forms.active.is_none() && self.tasks.form.is_none() {
            return;
        }
        let current = self
            .tasks
            .form
            .as_ref()
            .and_then(|form| Draft::capture(form, cx));
        if current == forms.active {
            return;
        }
        forms.active = current;
        self.write_task_forms();
    }

    fn write_task_forms(&mut self) {
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let path = recovery::path(self.launcher.cache_root(), &library.project_path, "forms");
        let forms = &self.tasks.forms;
        let drafts = forms
            .offered
            .iter()
            .chain(forms.active.iter())
            .collect::<Vec<_>>();
        if let Err(error) = recovery::save(&path, (!drafts.is_empty()).then_some(&drafts)) {
            self.tasks.notice = Some(format!("Could not store the task draft. {error}"));
        }
    }

    pub(in crate::ui::tasks) fn has_task_form_to_resume(&self) -> bool {
        !self.tasks.forms.offered.is_empty() && self.tasks.form.is_none()
    }

    pub(in crate::ui::tasks) fn task_form_recovery(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !self.has_task_form_to_resume() {
            return None;
        }
        let draft = self.tasks.forms.offered.last()?;
        let title = draft.inputs[0].trim();
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .p_2()
                .gap_1()
                .bg(rgb(PANEL))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_sm()
                        .child(if title.is_empty() {
                            "Unfinished task".into()
                        } else {
                            format!("Draft · {title}")
                        }),
                )
                .child(
                    Button::new("resume-task-form")
                        .small()
                        .ghost()
                        .label("Resume")
                        .on_click(
                            cx.listener(|this, _, window, cx| this.resume_task_form(window, cx)),
                        ),
                )
                .child(
                    Button::new("discard-task-form")
                        .small()
                        .ghost()
                        .label("Discard")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.tasks.forms.offered.pop();
                            this.write_task_forms();
                            cx.notify();
                        })),
                ),
        )
    }

    pub(super) fn resume_task_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tasks.form.is_some() {
            return;
        }
        let Some(draft) = self.tasks.forms.offered.pop() else {
            return;
        };
        let form = draft.resume(self.library_state.snapshot().map(AsRef::as_ref), window, cx);
        window.focus(&form.inputs[0].focus_handle(cx), cx);
        self.tasks.form = Some(form);
        self.journal_task_form(cx);
        cx.notify();
    }
}

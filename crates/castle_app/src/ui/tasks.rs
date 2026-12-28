mod board;
mod browser;
mod card_drag;
mod context_menu;
pub(super) mod fields;
mod form;
mod ordering;
mod phone;
mod presentation;
mod recovery;
mod reminders;
mod transitions;
pub(crate) use reminders::install_task_notifications;
pub(super) mod relations;
mod sidebar;
pub(super) mod stone;
mod swipe;
mod toolbar;

use std::collections::{HashMap, HashSet};

use castle_runtime::{
    DeleteTaskInput, DeleteTaskResult, MutateTaskInput, RestoreTaskInput, TaskCommand,
    TaskMoveTarget, TaskRelationKind, TaskStatus, TaskViewMode,
};
use chrono::Local;
use gpui::{
    AnyElement, Context, Entity, FontWeight, ScrollHandle, WeakEntity, Window, div, prelude::*, px,
    rgb,
};

use gpui_kit::component::input::InputState;

use super::{CastleApp, brick, form_factor::Policy, icons::icon, motion};
use crate::theme::*;
pub(super) use form::quick::date_choices;
use presentation::TaskGroup;
pub(super) use presentation::{deadline_date, task_date};

const INSPECTOR_WIDTH: f32 = 339.;

/// Keep the keyboard target mounted when it scrolls out of view. Rows
/// outside the viewport otherwise need only a height estimate.
struct TaskViewport {
    state: gpui::ListState,
    focused: std::cell::Cell<Option<usize>>,
}

impl Default for TaskViewport {
    fn default() -> Self {
        Self {
            state: gpui::ListState::new(0, gpui::ListAlignment::Top, px(180.)),
            focused: Default::default(),
        }
    }
}

impl TaskViewport {
    fn prepare(
        &self,
        count: usize,
        height: f32,
        selected: Option<usize>,
        focus: &gpui::FocusHandle,
        reveal: bool,
    ) {
        let state = &self.state;
        if state.item_count() != count {
            let top = state.logical_scroll_top();
            state.reset_with_uniform_height(count, px(height));
            state.scroll_to(top);
            self.focused.set(None);
        }
        if reveal && let Some(ix) = selected {
            if state.bounds_for_item(ix).is_some() {
                state.scroll_to_reveal_item(ix);
            } else {
                // Home/End and column changes can target a row never laid out.
                state.scroll_to(gpui::ListOffset {
                    item_ix: ix,
                    offset_in_item: px(0.),
                });
            }
        }
        let previous = self.focused.replace(selected);
        if previous != selected {
            // Splicing the first visible item also resets its pixel offset.
            let anchor = state.logical_scroll_top();
            if let Some(ix) = previous {
                state.splice(ix..ix + 1, 1);
            }
            if let Some(ix) = selected {
                state.splice_focusable(ix..ix + 1, [Some(focus.clone())]);
            }
            state.scroll_to(anchor);
        }
    }
}

#[derive(Default)]
pub(super) struct TasksState {
    filter: Option<TaskStatus>,
    /// Tasks just completed on the phone, kept crossed out in the section
    /// they were in until they settle into Completed.
    lingering: HashMap<String, presentation::DateGroup>,
    completing: HashMap<String, transitions::Completion>,
    keyboard_landing: Option<(String, std::time::Instant)>,
    card_drag: Option<card_drag::CardDrag>,
    board_horizontal_scroll: ScrollHandle,
    board_scroll: [TaskViewport; TASK_STATUSES.len()],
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
    drafts: HashMap<String, phone::TaskDraft>,
    /// A mutation reply can arrive before its ContentChanged event.
    acknowledged: HashMap<String, castle_runtime::TaskMutationResult>,
    /// The task row being swiped, or the last one, while it settles.
    swipe: Option<swipe::RowSwipe>,
    swipe_serial: u64,
    form: Option<form::TaskForm>,
    forms: form::FormRecovery,
    selected: Option<form::SelectedTask>,
    /// Scroll to a keyboard selection once its row or card has been laid out.
    reveal_selection: std::cell::Cell<bool>,
    inspector_dismissed: bool,
    notice: Option<String>,
    reminders: reminders::ReminderState,
    pending_delete: Option<String>,
    last_deleted: Option<DeleteTaskResult>,
    busy: HashSet<String>,
    group: TaskGroup,
    group_draft: Option<Entity<InputState>>,
    hide_completed: bool,
    list_scroll: ScrollHandle,
    /// The preview of the task being dragged, gone once the drag ends.
    drag: Option<WeakEntity<ordering::TaskDragPreview>>,
    drop_line: ordering::DropLine,
    phone_list: phone::PhoneList,
    /// The picker adding a relation to a task, while it is open.
    relation_picker: Option<relations::RelationPicker>,
}

impl TasksState {
    /// Navigation has already checked for unsaved edits. Close transient
    /// controls, leaving the selected row and scroll position intact.
    pub(super) fn leave(&mut self) {
        self.completing.clear();
        self.swipe = None;
        self.reveal_selection.set(false);
        self.keyboard_landing = None;
        self.card_drag = None;
        self.relation_picker = None;
        self.form = None;
        self.pending_delete = None;
        self.group_draft = None;
    }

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
    Closing,
    FullScreen,
}

enum TaskEdit {
    Command(TaskCommand),
    Move {
        target: TaskMoveTarget,
        revision: String,
    },
    Relation {
        target_task_id: String,
        from: TaskRelationKind,
        to: TaskRelationKind,
    },
}

impl CastleApp {
    pub(super) fn render_tasks(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(library) = self.library_state.snapshot() else {
            return div().p_8().child("Tasks are loading…").into_any_element();
        };
        let today = Local::now().date_naive();
        let visible = self.visible_tasks(library, today, cx);
        let mode = self.library_state.preferences().task_view_mode;
        let content_width = self.task_content_width(window);
        let compact = content_width < 680.;
        let reveal = self.tasks.reveal_selection.take();
        // On a narrow page the details lie over the list.
        let automatic = self.tasks.selected.as_ref().is_none_or(|s| s.automatic);
        let draft = self.tasks.form.as_ref().filter(|form| form.is_entry());
        let covered = draft.is_none() && compact && (self.tasks.form.is_some() || !automatic);
        let browser = match mode {
            TaskViewMode::List => self.render_task_list(
                visible,
                today,
                reveal,
                covered || draft.is_some(),
                window,
                cx,
            ),
            TaskViewMode::Kanban => {
                // The inspector changes column visibility horizontally. Repeatedly
                // revealing the selected row here would fight vertical wheel input.
                let narrowing = !compact
                    && self.task_list_focus.is_focused(window)
                    && self.tasks.board_horizontal_scroll.bounds().size.width
                        > px(content_width - INSPECTOR_WIDTH);
                self.render_task_board(&visible, today, reveal, narrowing, cx)
            }
        };
        let panel = if draft.is_some() || (compact && !covered) {
            None
        } else {
            self.render_task_panel(library, cx)
        };
        let selection = self
            .tasks
            .selected
            .as_ref()
            .filter(|_| panel.is_some() && self.tasks.form.is_none())
            .cloned();
        let swap = motion::change(selection.clone(), motion::FADE, window, cx);
        let width = if compact {
            content_width
        } else {
            INSPECTOR_WIDTH
        };
        let inside = width - brick::GAP;
        let exit = if self.tasks.inspector_dismissed
            && panel.is_none()
            && self.tasks.selected.is_none()
            && let Some((Some(old), t)) = &swap
            && let Some(task) = library.tasks.iter().find(|task| task.id == old.id)
        {
            Some(
                div()
                    .debug_selector(|| "task-inspector-exit".into())
                    .relative()
                    .flex()
                    .flex_none()
                    .w(px(inside))
                    .opacity(1. - gpui::ease_in_out(*t))
                    .child(
                        self.render_task_inspector(task, old, PanelLayout::Closing, cx)
                            .w_full(),
                    )
                    .child(div().absolute().inset_0().occlude()),
            )
        } else {
            None
        };
        let panel = panel.map(|panel| {
            let mut layers = div()
                .relative()
                .flex()
                .w(px(inside))
                .bg(rgb(brick::GROUND))
                .occlude();
            let mut opacity = 1.;
            if selection.is_some()
                && let Some((Some(old), t)) = swap
                && let Some(task) = library.tasks.iter().find(|task| task.id == old.id)
            {
                opacity = gpui::ease_in_out(t);
                layers = layers.child(
                    div()
                        .id("prior-task")
                        .absolute()
                        .inset_0()
                        .flex()
                        .opacity(1. - opacity)
                        .child(
                            self.render_task_inspector(task, &old, PanelLayout::Sidebar, cx)
                                .w_full(),
                        ),
                );
            }
            layers.child(panel.w_full().occlude().opacity(opacity))
        });
        div()
            .id("tasks-page")
            .min_h_0()
            .min_w_0()
            .flex_1()
            .flex()
            .flex_col()
            .bg(rgb(CANVAS))
            .when_some(self.tasks.group_draft.as_ref(), |page, input| {
                page.child(self.task_group_entry(input, cx))
            })
            .children(self.task_form_recovery(cx))
            .children(self.task_reminder_notice(cx))
            .when_some(self.tasks.notice.clone(), |page, notice| {
                page.child(
                    div()
                        .flex_none()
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
                    .min_w_0()
                    .relative()
                    .child(
                        div()
                            .min_h_0()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .when_some(draft, |column, form| {
                                column.child(self.task_entry_row(form, cx))
                            })
                            .child(browser),
                    )
                    .map(|row| {
                        if compact {
                            row.child(div().absolute().inset_0().flex().justify_end().child(
                                motion::inspector_with_exit(
                                    "compact-task-panel",
                                    width,
                                    brick::GROUND,
                                    panel,
                                    exit,
                                ),
                            ))
                        } else {
                            row.child(motion::inspector_with_exit(
                                "task-panel",
                                width,
                                brick::GROUND,
                                panel,
                                exit,
                            ))
                        }
                    }),
            )
            .into_any_element()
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
        let revision = self.library_state.snapshot().and_then(|library| {
            let task = library.tasks.iter().find(|task| task.id == task_id)?;
            library
                .task_source_revision(&task.note_id)
                .map(str::to_owned)
        });
        self.run_task_edit_at(task_id, edit, revision, cx);
    }

    fn run_task_edit_at(
        &mut self,
        task_id: String,
        edit: TaskEdit,
        revision: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.task_form_edits(&task_id) {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        if !self.tasks.busy.insert(task_id.clone()) {
            return;
        }
        let moving = matches!(edit, TaskEdit::Move { .. });
        let card_drop = moving
            && self
                .tasks
                .card_drag
                .as_ref()
                .is_some_and(|drag| drag.task.id == task_id);
        if let TaskEdit::Command(TaskCommand::ChangeStatus { status }) = &edit {
            self.prepare_completion(&task_id, *status, cx);
        }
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
                            .map(Some),
                        TaskEdit::Move { target, revision } => {
                            client.move_task(edited_task, target, revision)
                        }
                        TaskEdit::Relation {
                            target_task_id,
                            from,
                            to,
                        } => client
                            .change_task_relation(edited_task, target_task_id, from, to)
                            .map(Some),
                    }
                })
                .await;
            let _ = this.update(&mut *cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                this.tasks.busy.remove(&task_id);
                if result.is_err() {
                    this.tasks.completing.remove(&task_id);
                }
                if card_drop {
                    if !matches!(result, Ok(Some(_))) {
                        this.return_card(&task_id, cx);
                    }
                } else if moving
                    && result.is_ok()
                    && this.route.is_tasks()
                    && !cx.reduce_motion()
                    && this.library_state.preferences().task_view_mode == TaskViewMode::Kanban
                {
                    this.tasks.keyboard_landing =
                        Some((task_id.clone(), cx.background_executor().now()));
                }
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
                let error = result
                    .as_ref()
                    .err()
                    .map(|reason| format!("Task update failed: {reason:#}"));
                if this.tasks.drafts.contains_key(&task_id) {
                    this.finish_task_draft(
                        &task_id,
                        result.ok().flatten().as_ref(),
                        error.as_deref(),
                        cx,
                    );
                } else {
                    this.report_task_result(error);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Shows why a task edit failed where it was made. The Tasks page's
    /// notice is out of sight from a canvas.
    fn report_task_result(&mut self, error: Option<String>) {
        if self.route == crate::route::Route::Canvas {
            self.canvas.report_task_error(error.clone());
        }
        self.tasks.notice = error;
    }

    fn request_delete_task(&mut self, task_id: String, cx: &mut Context<Self>) {
        if self.tasks.drafts.contains_key(&task_id) {
            self.tasks.notice =
                Some("Finish saving or discard your edits before deleting this task.".into());
            cx.notify();
            return;
        }
        if self.task_form_edits(&task_id) {
            return;
        }
        if !self.policy().confirms_task_delete
            || self.tasks.pending_delete.as_deref() == Some(&task_id)
        {
            self.delete_task(task_id, cx);
        } else {
            // The revealed Trash button changes to Confirm in place. Adding
            // a banner above the list would move it away from the finger.
            if !self.swipe_open_for(&task_id) {
                self.tasks.notice =
                    Some("Choose Confirm move to Trash to remove this task.".into());
            }
            self.tasks.pending_delete = Some(task_id);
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
            if self.tasks.selected.take().is_some() && !self.on_phone() {
                self.tasks.inspector_dismissed = true;
            }
        }
        self.tasks.pending_delete = None;
        cx.notify();
    }
}

pub(super) const TASK_STATUSES: [TaskStatus; 7] = [
    TaskStatus::Todo,
    TaskStatus::InProgress,
    TaskStatus::InReview,
    TaskStatus::Blocked,
    TaskStatus::Done,
    TaskStatus::Failed,
    TaskStatus::Cancelled,
];

pub(super) fn readable_status(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Todo => "To do",
        TaskStatus::InProgress => "In progress",
        TaskStatus::InReview => "In review",
        TaskStatus::Blocked => "Blocked",
        TaskStatus::Done => "Done",
        TaskStatus::Failed => "Failed",
        TaskStatus::Cancelled => "Cancelled",
    }
}

pub(super) fn status_icon(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Done => "tick-circle",
        TaskStatus::Failed => "error",
        TaskStatus::Cancelled => "delete",
        _ => "circle",
    }
}

pub(super) fn status_color(status: TaskStatus) -> u32 {
    match status {
        TaskStatus::Todo => TEXT_SECONDARY,
        TaskStatus::InProgress => ACCENT_HOVER,
        TaskStatus::InReview => 0xb69aee,
        TaskStatus::Blocked => 0xd28c55,
        TaskStatus::Done => 0x6faa87,
        TaskStatus::Failed => DANGER,
        TaskStatus::Cancelled => MUTED,
    }
}

impl CastleApp {
    pub(super) fn clear_restored_task(&mut self, id: &str) {
        if self
            .tasks
            .last_deleted
            .as_ref()
            .is_some_and(|item| item.source.trash_id == id)
        {
            self.tasks.last_deleted = None;
            self.tasks.notice = None;
            self.tasks.toast = None;
        }
    }
}

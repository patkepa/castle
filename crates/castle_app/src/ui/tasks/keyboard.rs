//! Task shortcuts also work from the shell, before a row has taken focus.

use castle_runtime::{Task, TaskStatus, TaskViewMode};
use chrono::Local;
use gpui::{Context, Div, Window, prelude::*};

use super::CastleApp;
use crate::ui::actions::{
    BrowseTask, CreateTask, EditTask, NextTask, OpenTask, PreviousTask, SetTaskStatus,
    ToggleTaskDone,
};

impl CastleApp {
    pub(in crate::ui) fn task_browse_keys(&self, shell: Div, cx: &mut Context<Self>) -> Div {
        if !self.route.is_tasks()
            || self.on_phone()
            || !self.can_navigate_from_shell()
            || self.tasks.form.is_some()
            || self.tasks.group_draft.is_some()
            || self.tasks.relation_picker.is_some()
            || self.tasks.status_menu.is_some()
            || self.tasks.card_drag.is_some()
            || cx.has_active_drag()
        {
            return shell;
        }
        self.task_order_keys(shell, cx)
            .key_context("Castle CastleTasks")
            .on_action(cx.listener(Self::move_task_selection))
            .on_action(cx.listener(|this, _: &PreviousTask, window, cx| {
                this.move_task_selection(&BrowseTask::Previous, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextTask, window, cx| {
                this.move_task_selection(&BrowseTask::Next, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &CreateTask, window, cx| {
                    this.open_task_form(None, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &OpenTask, window, cx| {
                if this.task_list_focus.is_focused(window)
                    && let Some(id) = this.tasks.selected.as_ref().map(|s| s.id.clone())
                {
                    this.select_task(&id, window, cx);
                    this.task_list_focus.focus(window, cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &EditTask, window, cx| {
                if let Some(id) = this.tasks.selected.as_ref().map(|s| s.id.clone()) {
                    this.open_task_form(Some(&id), window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SetTaskStatus, window, cx| {
                this.open_task_status_menu(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleTaskDone, window, cx| {
                if let Some(task) = this.selected_task()
                    && this.task_editable(&task.id)
                {
                    let status = if task.status == TaskStatus::Done {
                        TaskStatus::Todo
                    } else {
                        TaskStatus::Done
                    };
                    this.task_list_focus.focus(window, cx);
                    this.change_task_status(task.id.clone(), status, cx);
                }
            }))
    }

    pub(super) fn selected_task(&self) -> Option<&Task> {
        let selection = self.tasks.selected.as_ref()?;
        let library = self.library_state.snapshot()?;
        library.tasks.get(library.task_index_by_id(&selection.id)?)
    }

    fn move_task_selection(
        &mut self,
        movement: &BrowseTask,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let today = Local::now().date_naive();
        let visible = self.visible_tasks(library, today, cx);
        let columns = match self.library_state.preferences().task_view_mode {
            TaskViewMode::List => vec![self.task_rows(visible, today)],
            TaskViewMode::Kanban => self
                .task_board_columns(&visible)
                .map(|(_, _, cards)| cards)
                .filter(|cards| !cards.is_empty())
                .collect(),
        };
        let selected = self.tasks.selected.as_ref().map(|s| s.id.as_str());
        let Some(id) = destination(&columns, selected, *movement).map(|task| task.id.clone())
        else {
            return;
        };
        // On a narrow page the inspector would hide the very card being browsed.
        // Return opens it explicitly. The looping shortcuts always open details.
        let browse_only = self.task_content_width(window) < super::COMPACT_WIDTH
            && !matches!(movement, BrowseTask::Previous | BrowseTask::Next)
            && self.tasks.selected.as_ref().is_none_or(|s| s.automatic);
        if self.select_task(&id, window, cx) {
            if browse_only && let Some(selected) = &mut self.tasks.selected {
                selected.automatic = true;
            }
            self.task_list_focus.focus(window, cx);
            self.tasks.reveal_selection.set(true);
        }
    }
}

/// Empty columns have no browsing target. They remain valid destinations for a move.
fn destination<'a>(
    columns: &[Vec<&'a Task>],
    selected: Option<&str>,
    movement: BrowseTask,
) -> Option<&'a Task> {
    let first = *columns.first()?.first()?;
    let current = selected.and_then(|id| {
        columns.iter().enumerate().find_map(|(column, cards)| {
            cards
                .iter()
                .position(|task| task.id == id)
                .map(|row| (column, row))
        })
    });
    let Some((column, row)) = current else {
        return match movement {
            BrowseTask::Previous => columns.last()?.last().copied(),
            BrowseTask::Last => columns.first()?.last().copied(),
            _ => Some(first),
        };
    };
    let cards = &columns[column];
    let last = cards.len() - 1;
    Some(match movement {
        BrowseTask::First => cards[0],
        BrowseTask::Last => cards[last],
        BrowseTask::Row(step) => cards[row.saturating_add_signed(step).min(last)],
        BrowseTask::Column(step) => {
            let next = &columns[column.saturating_add_signed(step).min(columns.len() - 1)];
            next[row.min(next.len() - 1)]
        }
        BrowseTask::Previous if row == 0 => {
            let previous = column.checked_sub(1).unwrap_or(columns.len() - 1);
            *columns[previous].last()?
        }
        BrowseTask::Previous => cards[row - 1],
        BrowseTask::Next if row == last => columns[(column + 1) % columns.len()][0],
        BrowseTask::Next => cards[row + 1],
    })
}

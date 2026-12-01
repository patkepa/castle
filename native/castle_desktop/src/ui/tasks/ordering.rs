use castle_runtime::{SessionEpoch, Task, TaskDropEdge, TaskMoveTarget};
use chrono::Local;
use gpui::{Context, Div, Render, Stateful, Window, div, prelude::*, px, rgb};

use super::{CastleApp, TASK_STATUSES, TaskEdit};
use crate::{
    theme::*,
    ui::actions::{ReorderTaskDown, ReorderTaskLeft, ReorderTaskRight, ReorderTaskUp},
};

struct DraggedTask {
    epoch: SessionEpoch,
    id: String,
    title: String,
    revision: String,
}

struct TaskDragPreview(String);

impl Render for TaskDragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(260.))
            .truncate()
            .px_3()
            .py_2()
            .rounded_sm()
            .border_1()
            .border_color(rgb(ACCENT))
            .bg(rgb(PANEL))
            .text_sm()
            .text_color(rgb(TEXT))
            .child(self.0.clone())
    }
}

impl CastleApp {
    fn task_drag(&self, task: &Task) -> Option<DraggedTask> {
        if self.client.is_none()
            || self.tasks.busy.contains(&task.id)
            || self.task_form_edits(&task.id)
        {
            return None;
        }
        let library = self.library_state.snapshot()?;
        Some(DraggedTask {
            epoch: library.epoch(),
            id: task.id.clone(),
            title: task.title.clone(),
            revision: library.task_source_revision(&task.note_id)?.to_owned(),
        })
    }

    pub(super) fn task_reorderable(
        &self,
        mut element: Stateful<Div>,
        task: &Task,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if let Some(task) = self.task_drag(task) {
            element = element.on_drag(task, |task: &DraggedTask, _, _, cx| {
                cx.new(|_| TaskDragPreview(task.title.clone()))
            });
        }

        element
            .relative()
            .children([TaskDropEdge::Before, TaskDropEdge::After].map(|edge| {
                let id = task.id.clone();
                let upper = edge == TaskDropEdge::Before;
                div()
                    .id(if upper { "drop-before" } else { "drop-after" })
                    .absolute()
                    .left_0()
                    .right_0()
                    .h(gpui::relative(0.5))
                    .when(upper, |zone| zone.top_0())
                    .when(!upper, |zone| zone.bottom_0())
                    .drag_over(move |style, dragged: &DraggedTask, _, _| {
                        if dragged.id == id {
                            style
                        } else if upper {
                            style.border_color(rgb(ACCENT)).border_t_2()
                        } else {
                            style.border_color(rgb(ACCENT)).border_b_2()
                        }
                    })
                    .on_drop(cx.listener({
                        let id = task.id.clone();
                        move |this, dragged: &DraggedTask, _, cx| {
                            this.drop_task(
                                dragged,
                                TaskMoveTarget::Relative {
                                    task_id: id.clone(),
                                    edge,
                                },
                                cx,
                            );
                        }
                    }))
            }))
    }

    pub(super) fn task_drop_target(
        &self,
        element: Stateful<Div>,
        target: TaskMoveTarget,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        element
            .drag_over(|style, _: &DraggedTask, _, _| style.bg(rgb(RAISED)))
            .on_drop(cx.listener(move |this, dragged: &DraggedTask, _, cx| {
                this.drop_task(dragged, target.clone(), cx);
            }))
    }

    fn drop_task(&mut self, dragged: &DraggedTask, target: TaskMoveTarget, cx: &mut Context<Self>) {
        if self.library_state.active_epoch() != Some(dragged.epoch) {
            return;
        }
        self.run_task_edit(
            dragged.id.clone(),
            TaskEdit::Move {
                target,
                revision: dragged.revision.clone(),
            },
            cx,
        );
    }

    pub(super) fn task_order_keys(
        &self,
        body: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        body.on_action(cx.listener(|this, _: &ReorderTaskUp, _, cx| {
            this.keyboard_reorder(KeyboardMove::Task(-1), cx)
        }))
        .on_action(cx.listener(|this, _: &ReorderTaskDown, _, cx| {
            this.keyboard_reorder(KeyboardMove::Task(1), cx)
        }))
        .on_action(cx.listener(|this, _: &ReorderTaskLeft, _, cx| {
            this.keyboard_reorder(KeyboardMove::Status(-1), cx)
        }))
        .on_action(cx.listener(|this, _: &ReorderTaskRight, _, cx| {
            this.keyboard_reorder(KeyboardMove::Status(1), cx)
        }))
    }

    fn keyboard_reorder(&mut self, movement: KeyboardMove, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let (Some(selection), Some(library)) =
            (&self.tasks.selected, self.library_state.snapshot())
        else {
            return;
        };
        let tasks = self.visible_tasks(library, Local::now().date_naive(), cx);
        let Some(moved) = tasks.iter().find(|task| task.id == selection.id).copied() else {
            return;
        };
        let target = match movement {
            KeyboardMove::Status(step) => TASK_STATUSES
                .iter()
                .position(|status| *status == moved.status)
                .and_then(|index| index.checked_add_signed(step))
                .and_then(|index| TASK_STATUSES.get(index).copied())
                .map(TaskMoveTarget::Start),
            KeyboardMove::Task(step) => {
                let column = tasks
                    .into_iter()
                    .filter(|task| task.status == moved.status)
                    .collect::<Vec<_>>();
                column
                    .iter()
                    .position(|task| task.id == moved.id)
                    .and_then(|index| index.checked_add_signed(step))
                    .and_then(|index| column.get(index))
                    .map(|task| TaskMoveTarget::Relative {
                        task_id: task.id.clone(),
                        edge: if step < 0 {
                            TaskDropEdge::Before
                        } else {
                            TaskDropEdge::After
                        },
                    })
            }
        };
        if let (Some(target), Some(dragged)) = (target, self.task_drag(moved)) {
            self.drop_task(&dragged, target, cx);
        }
    }
}

enum KeyboardMove {
    Status(isize),
    Task(isize),
}

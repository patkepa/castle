use std::{cell::Cell, rc::Rc};

use castle_runtime::{SessionEpoch, Task, TaskDropEdge, TaskMoveTarget, TaskStatus, TaskViewMode};
use chrono::Local;
use gpui::{
    App, Bounds, Context, Div, Entity, Pixels, Point, Render, ScrollHandle, Stateful, Window,
    canvas, div, point, prelude::*, px, rgb, size,
};

use super::{CastleApp, TASK_STATUSES, TaskEdit, browser::ROW_GAP, card_drag::CardDrag};
use crate::ui::tablet::hold::{self, Target};
use crate::{
    theme::*,
    ui::actions::{ReorderTaskDown, ReorderTaskLeft, ReorderTaskRight, ReorderTaskUp},
};

pub(super) struct DraggedTask {
    epoch: SessionEpoch,
    pub id: String,
    revision: String,
}

/// How a task is drawn where its drag starts, and so under the pointer.
#[derive(Clone, Copy)]
pub(super) enum TaskFace {
    Row,
    Card(usize),
}

/// The hovered list row records a line for the preview to draw above itself.
pub(super) type DropLine = Rc<Cell<Option<Bounds<Pixels>>>>;

pub(super) struct TaskDragPreview {
    app: Entity<CastleApp>,
    task: Rc<Task>,
    face: TaskFace,
    width: Pixels,
    /// Where the pointer holds the task, from its top left corner.
    grab: Point<Pixels>,
}

impl Render for TaskDragPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let origin = window.mouse_position() - self.grab;
        let app = self.app.read(cx);
        let line = app.tasks.drop_line.take();
        let today = Local::now().date_naive();
        let face = match self.face {
            TaskFace::Row => app.task_row_preview(&self.task, today).shadow_lg(),
            TaskFace::Card(_) => app.lifted_card(&self.task, today, 1.),
        };
        // The preview is drawn outside the shell, so it repeats its text style.
        div()
            .relative()
            .w(self.width)
            .font_family(UI_FONT)
            .text_size(px(UI_SIZE))
            .line_height(px(UI_LINE))
            .text_color(rgb(TEXT))
            .child(face.debug_selector(|| "task-drag-preview".into()).w_full())
            .when_some(line, |preview, line| {
                preview.child(
                    div()
                        .debug_selector(|| "task-drop-line".into())
                        .absolute()
                        .left(line.origin.x - origin.x)
                        .top(line.origin.y - origin.y)
                        .w(line.size.width)
                        .h(line.size.height)
                        .bg(rgb(ACCENT)),
                )
            })
    }
}

/// Records the drop line for one half of a task while the pointer is over it.
fn drop_line_probe(line: DropLine, edge: TaskDropEdge) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let visible = bounds.intersect(&window.content_mask().bounds);
            if !visible.contains(&window.mouse_position()) {
                return;
            }
            let thickness = px(2.);
            // In the middle of the gap, with which every slot ends.
            let end = match edge {
                TaskDropEdge::Before => bounds.top(),
                TaskDropEdge::After => bounds.bottom(),
            };
            line.set(Some(Bounds::new(
                point(bounds.left(), end - (px(ROW_GAP) + thickness) / 2.),
                size(bounds.size.width, thickness),
            )));
        },
        |_, _, _, _| {},
    )
    .size_full()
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
            revision: library.task_source_revision(&task.note_id)?.to_owned(),
        })
    }

    /// The task being dragged, for as long as its preview lives.
    fn dragged_task<'a>(&self, cx: &'a App) -> Option<&'a str> {
        let preview = self.tasks.drag.as_ref()?.upgrade()?;
        cx.has_active_drag()
            .then(|| preview.read(cx).task.id.as_str())
    }

    pub(super) fn task_reorderable(
        &self,
        mut element: Stateful<Div>,
        task: &Task,
        face: TaskFace,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if let Some(dragged) = self.task_drag(task) {
            if self.on_tablet() {
                element = element.child(hold::target(cx, Target::Task));
            }
            let app = cx.entity();
            let task = task.clone();
            // Measure the actual face, including wrapped titles and metadata.
            let measured = ScrollHandle::new();
            element = element.track_scroll(&measured).on_drag(
                dragged,
                move |dragged: &DraggedTask, grab, _, cx| {
                    let bounds = measured.bounds();
                    let task = Rc::new(task.clone());
                    let preview = cx.new(|_| TaskDragPreview {
                        app: app.clone(),
                        task: task.clone(),
                        face,
                        width: bounds.size.width,
                        grab,
                    });
                    app.update(cx, |app, cx| {
                        app.tasks.pending_keyboard_move = None;
                        app.tasks.keyboard_landing = None;
                        if let TaskFace::Card(index) = face {
                            app.tasks.card_drag = Some(CardDrag::new(
                                task,
                                index,
                                bounds,
                                grab,
                                dragged.revision.clone(),
                            ));
                        }
                        app.tasks.drag = Some(preview.downgrade());
                        cx.notify();
                    });
                    preview
                },
            );
        }

        // The entire column accepts board drops, including the space between cards.
        if matches!(face, TaskFace::Card(_)) {
            return element;
        }
        let lifted = self.dragged_task(cx) == Some(task.id.as_str());
        element.when(lifted, |element| element.opacity(0.4))
    }

    /// Takes drops before and after a list row. Its slot includes the gap below
    /// it, so there is always a place to drop.
    pub(super) fn task_drop_zones(
        &self,
        slot: Stateful<Div>,
        task: &Task,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let accepts = self
            .dragged_task(cx)
            .is_some_and(|dragged| dragged != task.id);
        slot.relative()
            .children([TaskDropEdge::Before, TaskDropEdge::After].map(|edge| {
                let upper = edge == TaskDropEdge::Before;
                div()
                    .id(if upper { "drop-before" } else { "drop-after" })
                    .absolute()
                    .left_0()
                    .right_0()
                    .when(upper, |zone| zone.top_0().bottom(gpui::relative(0.5)))
                    .when(!upper, |zone| zone.bottom_0().top(gpui::relative(0.5)))
                    .when(accepts, |zone| {
                        zone.child(drop_line_probe(self.tasks.drop_line.clone(), edge))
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

    pub(super) fn task_filter_drop_target(
        &self,
        element: Stateful<Div>,
        status: TaskStatus,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        element
            .drag_over(|style, _: &DraggedTask, _, _| style.bg(rgb(RAISED)))
            .on_drop(cx.listener(move |this, dragged: &DraggedTask, window, cx| {
                if this.tasks.card_drag.is_some() {
                    this.drop_card(dragged, status, None, window, cx);
                } else {
                    this.drop_task(dragged, TaskMoveTarget::End(status), cx);
                }
            }))
    }

    pub(super) fn drop_task(
        &mut self,
        dragged: &DraggedTask,
        target: TaskMoveTarget,
        cx: &mut Context<Self>,
    ) {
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

    pub(super) fn task_order_keys(&self, body: Div, cx: &mut Context<Self>) -> Div {
        body.on_action(cx.listener(|this, _: &ReorderTaskUp, _, cx| {
            this.keyboard_reorder(KeyboardMove::Task(-1), cx)
        }))
        .on_action(cx.listener(|this, _: &ReorderTaskDown, _, cx| {
            this.keyboard_reorder(KeyboardMove::Task(1), cx)
        }))
        .on_action(cx.listener(|this, _: &ReorderTaskLeft, window, cx| {
            this.move_between_statuses(-1, window, cx)
        }))
        .on_action(cx.listener(|this, _: &ReorderTaskRight, window, cx| {
            this.move_between_statuses(1, window, cx)
        }))
    }

    fn move_between_statuses(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_regions.sidebar.contains_focused(window, cx) {
            if step > 0 {
                self.focus_main_region(window, cx);
            }
            return;
        }
        if self.tasks.selected.is_some() {
            self.task_list_focus.focus(window, cx);
            self.keyboard_reorder(KeyboardMove::Status(step), cx);
        }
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
            KeyboardMove::Status(step) => {
                // Follow adjacent columns when the board hides empty statuses.
                // A list or single-status filter still allows all destinations.
                let statuses = if self.library_state.preferences().task_view_mode
                    == TaskViewMode::Kanban
                    && self.tasks.filter.is_none()
                {
                    self.task_board_columns(&tasks)
                        .map(|(status, _, _)| status)
                        .collect()
                } else {
                    TASK_STATUSES.to_vec()
                };
                statuses
                    .iter()
                    .position(|status| *status == moved.status)
                    .and_then(|index| index.checked_add_signed(step))
                    .and_then(|index| statuses.get(index).copied())
                    .map(TaskMoveTarget::Start)
            }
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
            if self.library_state.preferences().task_view_mode == TaskViewMode::Kanban
                && !cx.reduce_motion()
            {
                self.tasks.pending_keyboard_move = Some(dragged.id.clone());
            }
            self.drop_task(&dragged, target, cx);
        }
    }
}

enum KeyboardMove {
    Status(isize),
    Task(isize),
}

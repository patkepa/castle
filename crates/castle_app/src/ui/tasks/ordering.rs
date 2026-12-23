use std::{cell::Cell, rc::Rc};

use castle_runtime::{SessionEpoch, Task, TaskDropEdge, TaskMoveTarget};
use chrono::Local;
use gpui::{
    App, Bounds, Context, Div, Entity, Pixels, Point, Render, ScrollHandle, Stateful, Window,
    canvas, div, point, prelude::*, px, rgb, size,
};

use super::{CastleApp, TASK_STATUSES, TaskEdit};
use crate::{
    theme::*,
    ui::actions::{ReorderTaskDown, ReorderTaskLeft, ReorderTaskRight, ReorderTaskUp},
};

struct DraggedTask {
    epoch: SessionEpoch,
    id: String,
    revision: String,
}

/// How a task is drawn where its drag starts, and so under the pointer.
#[derive(Clone, Copy)]
pub(super) enum TaskFace {
    Row,
    Card,
}

pub(super) const CARD_GAP: f32 = 12.;

/// Where a dragged task would land. The hovered task records it while it is
/// laid out, and the preview takes it to draw above itself: the framework
/// paints the preview over everything else.
pub(super) type DropLine = Rc<Cell<Option<DropIndicator>>>;

pub(super) struct DropIndicator {
    line: Bounds<Pixels>,
    card: Option<(String, TaskDropEdge)>,
}

pub(super) struct TaskDragPreview {
    app: Entity<CastleApp>,
    task: Task,
    face: TaskFace,
    width: Pixels,
    /// Where the pointer holds the task, from its top left corner.
    grab: Point<Pixels>,
    gap: Option<(String, TaskDropEdge)>,
}

impl Render for TaskDragPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let origin = window.mouse_position() - self.grab;
        let app = self.app.read(cx);
        let indicator = app.tasks.drop_line.take();
        let line = indicator.as_ref().map(|indicator| indicator.line);
        let gap = indicator.and_then(|indicator| indicator.card);
        if self.gap != gap {
            self.gap = gap;
            let id = self.app.entity_id();
            window.on_next_frame(move |_, cx| cx.notify(id));
        }
        let today = Local::now().date_naive();
        let face = match self.face {
            TaskFace::Row => app.task_row_preview(&self.task, today),
            TaskFace::Card => app.task_card_face(&self.task, today),
        };
        // The preview is drawn outside the shell, so it repeats its text style.
        div()
            .relative()
            .w(self.width)
            .font_family(".SystemUIFont")
            .text_size(px(14.))
            .text_color(rgb(TEXT))
            .child(
                face.debug_selector(|| "task-drag-preview".into())
                    .w_full()
                    .shadow_lg(),
            )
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
fn drop_line_probe(line: DropLine, edge: TaskDropEdge, card: Option<String>) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let visible = bounds.intersect(&window.content_mask().bounds);
            if !visible.contains(&window.mouse_position()) {
                return;
            }
            let thickness = px(2.);
            let top = match edge {
                TaskDropEdge::Before => bounds.top(),
                TaskDropEdge::After => bounds.bottom() - thickness,
            };
            line.set(Some(DropIndicator {
                card: card.map(|id| (id, edge)),
                line: Bounds::new(
                    point(bounds.left(), top),
                    size(bounds.size.width, thickness),
                ),
            }));
        },
        |_, _, _, _| {},
    )
    .size_full()
}

impl CastleApp {
    pub(super) fn card_gap(&self, id: &str, cx: &App) -> Option<TaskDropEdge> {
        if !cx.has_active_drag() || cx.reduce_motion() {
            return None;
        }
        let preview = self.tasks.drag.as_ref()?.upgrade()?;
        let (target, edge) = preview.read(cx).gap.as_ref()?;
        (id == target).then_some(*edge)
    }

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
            let app = cx.entity();
            let task = task.clone();
            // Only measures the element, so the preview can match its width.
            let measured = ScrollHandle::new();
            element = element.track_scroll(&measured).on_drag(
                dragged,
                move |_: &DraggedTask, grab, _, cx| {
                    let preview = cx.new(|_| TaskDragPreview {
                        app: app.clone(),
                        task: task.clone(),
                        face,
                        width: measured.bounds().size.width,
                        grab,
                        gap: None,
                    });
                    app.update(cx, |app, cx| {
                        app.tasks.landing = None;
                        app.tasks.drag = Some(preview.downgrade());
                        cx.notify();
                    });
                    preview
                },
            );
        }

        let dragged = self.dragged_task(cx);
        let lifted = dragged == Some(task.id.as_str());
        let accepts = dragged.is_some() && !lifted;
        // A gap below a card increases the slot's height. Keep the dividing
        // line from moving past a pointer just below the original midpoint.
        let shift = if matches!(face, TaskFace::Card)
            && self.card_gap(&task.id, cx) == Some(TaskDropEdge::After)
        {
            px(CARD_GAP / 2.)
        } else {
            px(0.)
        };
        element
            .when(lifted, |element| element.opacity(0.4))
            .relative()
            .children([TaskDropEdge::Before, TaskDropEdge::After].map(|edge| {
                let upper = edge == TaskDropEdge::Before;
                div()
                    .id(if upper { "drop-before" } else { "drop-after" })
                    .absolute()
                    .left_0()
                    .right_0()
                    .when(upper, |zone| {
                        zone.top_0().bottom(gpui::relative(0.5)).mb(shift)
                    })
                    .when(!upper, |zone| {
                        zone.bottom_0().top(gpui::relative(0.5)).mt(-shift)
                    })
                    .when(accepts, |zone| {
                        let card = matches!(face, TaskFace::Card).then(|| task.id.clone());
                        zone.child(drop_line_probe(self.tasks.drop_line.clone(), edge, card))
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

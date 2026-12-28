use std::{cell::Cell, rc::Rc, time::Instant};

use castle_runtime::{Task, TaskDropEdge, TaskMoveTarget, TaskStatus, TaskViewMode};
use chrono::{Local, NaiveDate};
use gpui::{
    AnimationExt, App, AvailableSpace, Bounds, BoxShadow, Context, Div, DragMoveEvent, ListState,
    Pixels, Point, Rems, SpringAnimation, Stateful, Window, canvas, div, hsla, prelude::*, px,
    rems, rgb,
};

use super::{CastleApp, ordering::DraggedTask};
use crate::{
    theme::ACCENT,
    ui::motion::{POPOVER, TRAVEL},
};

pub(super) const CARD_GAP: Rems = rems(0.5);

/// An insertion index among the other cards in a column.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Slot {
    status: TaskStatus,
    index: usize,
}

struct Landing {
    from: Point<Pixels>,
    started: Instant,
}

impl Landing {
    fn remaining(&self, cx: &App) -> f32 {
        if cx.reduce_motion() {
            return 0.;
        }
        let elapsed = cx.background_executor().now().duration_since(self.started);
        (1. - elapsed.as_secs_f32() / TRAVEL.as_secs_f32())
            .max(0.)
            .powi(3)
    }
}

pub(super) struct CardDrag {
    pub task: Rc<Task>,
    revision: String,
    source: Slot,
    slot: Slot,
    grab: Point<Pixels>,
    height: Pixels,
    stride: Pixels,
    landing: Option<Landing>,
    /// Also used to turn a failed move around mid-flight.
    position: Rc<Cell<Point<Pixels>>>,
}

impl CardDrag {
    pub fn new(
        task: Rc<Task>,
        index: usize,
        bounds: Bounds<Pixels>,
        grab: Point<Pixels>,
        revision: String,
        window: &Window,
    ) -> Self {
        let source = Slot {
            status: task.status,
            index,
        };
        Self {
            task,
            revision,
            source,
            slot: source,
            grab,
            height: bounds.size.height,
            stride: bounds.size.height + CARD_GAP.to_pixels(window.rem_size()),
            landing: None,
            position: Rc::new(Cell::new(bounds.origin)),
        }
    }

    /// Keep a single slot in the layout through release and publication of the edit.
    pub fn project<'a>(&'a self, status: TaskStatus, column: &mut Vec<&'a Task>) {
        column.retain(|task| task.id != self.task.id);
        if self.slot.status == status {
            column.insert(self.slot.index.min(column.len()), &self.task);
        }
    }

    /// Animate inside the slot. The column measures the stationary outer slots,
    /// so a card sliding under a still pointer can't reverse the move.
    pub fn shift_neighbor(&self, face: Div, status: TaskStatus, index: usize) -> impl IntoElement {
        let below = self.slot.status == status && index > self.slot.index;
        let rank = index - usize::from(below);
        let source_below = self.source.status == status && rank >= self.source.index;
        let extent = f32::from(self.stride);
        let target = if below { extent } else { 0. };
        face.with_spring(
            "card-shift",
            SpringAnimation::new(POPOVER)
                .to(target)
                .from(if source_below { extent } else { 0. })
                .with_epsilon(0.1),
            move |face, y| face.relative().top(px(y - target)),
        )
    }

    fn release(&mut self, slot: Slot, from: Point<Pixels>, cx: &App) {
        self.slot = slot;
        self.position.set(from);
        self.landing = Some(Landing {
            from,
            started: cx.background_executor().now(),
        });
    }
}

/// The layout that produced the current frame's hitboxes. Include the space
/// between cards and the blank area at the end, even in an empty column.
#[derive(Clone)]
struct Column {
    scroll: ListState,
    status: TaskStatus,
    len: usize,
    shown: Option<Slot>,
}

impl Column {
    fn slot_at(&self, y: Pixels, drag: &CardDrag) -> Slot {
        // The first movement can arrive before the first drag frame.
        let shown = self.shown.unwrap_or(drag.source);
        // ListState reports window coordinates for mounted slots only.
        // Count unmounted cards above the viewport without measuring them.
        // The measured list row includes the gap below the card.
        let y = y + (drag.stride - drag.height) * 0.5;
        let first = self.scroll.logical_scroll_top().item_ix.min(self.len);
        let before = first - usize::from(self.status == shown.status && shown.index < first);
        let index = before
            + (first..self.len)
                .filter(|&i| self.status != shown.status || i != shown.index)
                .take_while(|&i| {
                    self.scroll
                        .bounds_for_item(i)
                        .is_some_and(|b| b.center().y <= y)
                })
                .count();
        Slot {
            status: self.status,
            index,
        }
    }
}

impl CastleApp {
    pub(super) fn card_drop_target(
        &self,
        list: Stateful<Div>,
        status: TaskStatus,
        scroll: &ListState,
        len: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let column = Column {
            scroll: scroll.clone(),
            status,
            len,
            shown: self.tasks.card_drag.as_ref().map(|drag| drag.slot),
        };
        let hover = column.clone();
        list.on_drag_move(
            cx.listener(move |this, event: &DragMoveEvent<DraggedTask>, _, cx| {
                let pointer = event.event.position;
                if event.bounds.contains(&pointer)
                    && let Some(drag) = &mut this.tasks.card_drag
                {
                    let slot = hover.slot_at(pointer.y, drag);
                    if slot != drag.slot {
                        drag.slot = slot;
                        cx.notify();
                    }
                }
            }),
        )
        .on_drop(cx.listener(move |this, dragged: &DraggedTask, window, cx| {
            if let Some(drag) = &this.tasks.card_drag {
                let slot = column.slot_at(window.mouse_position().y, drag);
                this.drop_card(dragged, status, Some(slot.index), window, cx);
            }
        }))
    }

    pub(super) fn drop_card(
        &mut self,
        dragged: &DraggedTask,
        status: TaskStatus,
        index: Option<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        if self.client.is_none()
            || self.tasks_busy(&dragged.id)
            || self.task_form_edits(&dragged.id)
        {
            return;
        }
        let tasks = self.visible_tasks(library, Local::now().date_naive(), cx);
        let column = tasks
            .into_iter()
            .filter(|task| task.status == status && task.id != dragged.id)
            .collect::<Vec<_>>();
        let slot = Slot {
            status,
            index: index.unwrap_or(column.len()).min(column.len()),
        };
        let Some(drag) = &mut self.tasks.card_drag else {
            return;
        };
        drag.release(slot, window.mouse_position() - drag.grab, cx);
        if slot == drag.source {
            cx.notify();
            return;
        }
        let target = column
            .get(slot.index)
            .map_or(TaskMoveTarget::End(status), |next| {
                TaskMoveTarget::Relative {
                    task_id: next.id.clone(),
                    edge: TaskDropEdge::Before,
                }
            });
        self.drop_task(dragged, target, cx);
    }

    pub(super) fn return_card(&mut self, id: &str, cx: &App) {
        if let Some(drag) = &mut self.tasks.card_drag
            && drag.task.id == id
        {
            drag.release(drag.source, drag.position.get(), cx);
        }
    }

    pub(super) fn animate_card_drag(&mut self, window: &Window, cx: &Context<Self>) {
        let Some(drag) = &mut self.tasks.card_drag else {
            return;
        };
        if !self.route.is_tasks()
            || self.library_state.preferences().task_view_mode != TaskViewMode::Kanban
        {
            self.tasks.card_drag = None;
            return;
        }
        if drag.landing.is_none() && !cx.has_active_drag() {
            // GPUI ended the drag without finding a drop target.
            drag.release(drag.source, window.mouse_position() - drag.grab, cx);
        }
        let Some(landing) = &drag.landing else { return };
        if landing.remaining(cx) > 0. {
            window.request_animation_frame();
            return;
        }
        // The reply and the new snapshot can arrive in either order. Never
        // flash the old order between the animation and the published move.
        if drag.source == drag.slot
            || self
                .library_state
                .snapshot()
                .and_then(|library| library.task_source_revision(&drag.task.note_id))
                != Some(drag.revision.as_str())
        {
            self.tasks.card_drag = None;
        }
    }

    pub(super) fn lifted_card(&self, task: &Task, today: NaiveDate, lift: f32) -> Div {
        self.task_card_face(task, today).shadow(vec![
            BoxShadow::new(px(0.), px(8.) * lift, hsla(0., 0., 0., 0.36 * lift))
                .blur_radius(px(16.))
                .spread_radius(px(-3.)),
        ])
    }

    pub(super) fn card_destination(&self, drag: &CardDrag, today: NaiveDate, cx: &App) -> Div {
        let slot = div()
            .debug_selector(|| "task-card-destination".into())
            .h(drag.height)
            .rounded_md()
            .bg(rgb(ACCENT).opacity(0.15));
        let Some(landing) = &drag.landing else {
            return slot;
        };
        let remaining = landing.remaining(cx);
        let from = landing.from;
        let position = drag.position.clone();
        let face = self
            .lifted_card(&drag.task, today, remaining)
            .debug_selector(|| "task-card-landing".into());
        // Defer the face above the column clips. Resolve its destination after
        // layout so scrolling and a quick release use the actual slot bounds.
        slot.child(
            canvas(
                move |bounds, window, cx| {
                    let origin = bounds.origin + (from - bounds.origin) * remaining;
                    position.set(origin);
                    let mut face = face.w(bounds.size.width).into_any_element();
                    face.layout_as_root(AvailableSpace::min_size(), window, cx);
                    window.defer_draw(face, origin, 1, None);
                },
                |_, _, _, _| {},
            )
            .size_full(),
        )
    }
}

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use super::{CastleApp, TASK_STATUSES, TaskStatus, TaskViewMode, presentation::DateGroup};
use crate::ui::motion::{FADE, travel_remaining};
use chrono::Local;
use gpui::{Context, Pixels, Point, ScrollHandle, Window};

// Keep the row in its original section while the checkmark is being drawn.
const CHECK: Duration = Duration::from_millis(220);

pub(super) struct Completion {
    pub group: DateGroup,
    started: Option<Instant>,
    pub remaining: f32,
}

pub(super) struct CardLanding {
    id: String,
    started: Instant,
    from: Point<Pixels>,
    board_x: Pixels,
    pan_to: Cell<Option<usize>>,
    pub position: Rc<Cell<Point<Pixels>>>,
    pub remaining: f32,
    source: TaskStatus,
    index: usize,
    stride: Pixels,
}

impl CardLanding {
    /// Pan just enough to reveal the destination. The scroll handle reports
    /// column bounds before the horizontal offset is applied.
    pub fn reveal_column(&self, board: &ScrollHandle, column: usize) {
        let Some(target) = board.bounds_for_item(column) else {
            board.scroll_to_item(column);
            return;
        };
        let view = board.bounds();
        let left = view.left() - target.left();
        let right = view.right() - target.right();
        let goal = self.board_x.clamp(left, right.max(left));
        if goal != self.board_x {
            self.pan_to.set(Some(column));
            let mut offset = board.offset();
            offset.x = goal + (self.board_x - goal) * self.remaining;
            board.set_offset(offset);
        }
    }

    /// Keep the start anchored to its column as the viewport pans.
    pub fn origin(&self, board: &ScrollHandle) -> Point<Pixels> {
        let mut origin = self.from;
        origin.x += board.offset().x - self.board_x;
        origin
    }

    /// Only the cards below the old and new slots have to make room.
    pub fn neighbor_offset(
        &self,
        status: TaskStatus,
        index: usize,
        selected: Option<usize>,
    ) -> Pixels {
        let below = selected.is_some_and(|slot| index > slot);
        let rank = index - usize::from(below);
        let was_below = status == self.source && rank >= self.index;
        match (was_below, below) {
            (true, false) => self.stride * self.remaining,
            (false, true) => -self.stride * self.remaining,
            _ => Pixels::ZERO,
        }
    }
}

impl CastleApp {
    /// Read the old list geometry before the board lays out the new snapshot.
    /// A second keystroke can arrive while the first move is still on screen.
    fn card_landing(&self, id: String, now: Instant) -> Option<CardLanding> {
        let (source, _) = self.tasks.selected_position.get()?;
        let column = TASK_STATUSES.iter().position(|&status| status == source)?;
        let viewport = &self.tasks.board_scroll[column];
        let index = viewport.focused.get()?;
        let bounds = viewport.state.bounds_for_item(index)?;
        let from = self
            .tasks
            .keyboard_landing
            .as_ref()
            .filter(|landing| landing.id == id)
            .map_or(bounds.origin, |landing| landing.position.get());
        Some(CardLanding {
            id,
            started: now,
            from,
            position: Rc::new(Cell::new(from)),
            remaining: 1.,
            board_x: self.tasks.board_horizontal_scroll.offset().x,
            pan_to: Cell::new(None),
            source,
            index,
            stride: bounds.size.height,
        })
    }

    fn animate_keyboard_move(&mut self, window: &Window, cx: &Context<Self>) {
        if self.tasks.pending_keyboard_move.is_none() && self.tasks.keyboard_landing.is_none() {
            return;
        }
        if !self.route.is_tasks()
            || self.library_state.preferences().task_view_mode != TaskViewMode::Kanban
        {
            self.tasks.pending_keyboard_move = None;
            self.tasks.keyboard_landing = None;
            return;
        }
        // The reply can precede or follow the snapshot. Start only when the
        // selected card actually moves, and don't spin while waiting for it.
        if let Some(id) = self.tasks.pending_keyboard_move.take()
            && let Some(task) = self.selected_task().filter(|task| task.id == id)
        {
            if self.tasks.selected_position.get() == Some((task.status, task.sort_order)) {
                self.tasks.pending_keyboard_move = Some(id);
            } else {
                self.tasks.keyboard_landing = self.card_landing(id, cx.background_executor().now());
            }
        }
        let Some(mut landing) = self.tasks.keyboard_landing.take() else {
            return;
        };
        if !self.task_selected(&landing.id) {
            return;
        }
        landing.remaining = travel_remaining(landing.started, cx);
        if landing.remaining == 0. {
            if let Some(column) = landing.pan_to.get() {
                self.tasks.board_horizontal_scroll.scroll_to_item(column);
            }
            return;
        }
        self.tasks.keyboard_landing = Some(landing);
        window.request_animation_frame();
    }

    pub(super) fn prepare_completion(&mut self, id: &str, status: TaskStatus, cx: &Context<Self>) {
        self.tasks.completing.remove(id);
        if status == TaskStatus::Done
            && !cx.reduce_motion()
            && self.route.is_tasks()
            && self.library_state.preferences().task_view_mode == TaskViewMode::List
            && let Some(library) = self.library_state.snapshot()
            && let Some(task) = library.tasks.iter().find(|task| task.id == id)
            && task.status != TaskStatus::Done
        {
            self.tasks.completing.insert(
                id.to_owned(),
                Completion {
                    group: DateGroup::for_task(task, Local::now().date_naive()),
                    started: None,
                    remaining: 1.,
                },
            );
        }
    }

    pub(in crate::ui) fn animate_tasks(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.animate_card_drag(window, cx);
        self.animate_keyboard_move(window, cx);
        if self.tasks.completing.is_empty() {
            return;
        }
        let now = cx.background_executor().now();
        let mode = self.library_state.preferences().task_view_mode;
        let snap = !self.route.is_tasks() || cx.reduce_motion();
        let library = self.library_state.snapshot();
        let before = self.tasks.completing.len();
        self.tasks.completing.retain(|id, completion| {
            if snap || mode != TaskViewMode::List {
                return false;
            }
            let Some(task) =
                library.and_then(|library| library.tasks.iter().find(|task| task.id == *id))
            else {
                return false;
            };
            // The mutation reply and the updated snapshot may arrive in either order.
            if task.status != TaskStatus::Done {
                return completion.started.is_none();
            }
            let elapsed = now.duration_since(*completion.started.get_or_insert(now));
            if elapsed >= CHECK + FADE {
                return false;
            }
            let t = elapsed.saturating_sub(CHECK).as_secs_f32() / FADE.as_secs_f32();
            completion.remaining = 1. - gpui::ease_in_out(t);
            window.request_animation_frame();
            true
        });
        if self.tasks.completing.len() != before {
            self.reconcile_task_selection(cx);
            if self.task_list_focus.is_focused(window) {
                self.tasks.reveal_selection.set(true);
            }
        }
    }
}

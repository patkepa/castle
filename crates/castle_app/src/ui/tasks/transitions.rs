use std::time::{Duration, Instant};

use super::{CastleApp, TaskStatus, TaskViewMode, presentation::DateGroup};
use crate::ui::motion::FADE;
use chrono::Local;
use gpui::{Context, Window};

// Keep the row in its original section while the checkmark is being drawn.
const CHECK: Duration = Duration::from_millis(220);

pub(super) struct Completion {
    pub group: DateGroup,
    started: Option<Instant>,
    pub remaining: f32,
}

impl CastleApp {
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
        if self.tasks.completing.is_empty() && self.tasks.keyboard_landing.is_none() {
            return;
        }
        let now = cx.background_executor().now();
        let mode = self.library_state.preferences().task_view_mode;
        let snap = !self.route.is_tasks() || cx.reduce_motion();
        if let Some((_, start)) = self.tasks.keyboard_landing {
            if snap || mode != TaskViewMode::Kanban || now.duration_since(start) >= FADE {
                self.tasks.keyboard_landing = None;
            } else {
                window.request_animation_frame();
            }
        }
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

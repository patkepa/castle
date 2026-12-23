use crate::ui::motion::{FADE, POPOVER};
use castle_runtime::{Task, TaskDropEdge, TaskMoveTarget, TaskStatus};
use chrono::NaiveDate;
use gpui::{AnimationExt, SpringAnimation};
use gpui::{Context, Div, FontWeight, Role, SharedString, Stateful, div, prelude::*, px, rgb};

use super::{
    CastleApp, TASK_STATUSES,
    browser::{due_color, progress},
    form::readable_status,
    ordering::{CARD_GAP, TaskFace},
    presentation::{due_label, task_date},
    relations::{parent_title, waiting_label},
    status_color,
};
use crate::{theme::*, ui::icons::icon};

impl CastleApp {
    pub(super) fn render_task_board(
        &self,
        tasks: &[&Task],
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let has_selected = self
            .tasks
            .selected
            .as_ref()
            .is_some_and(|selection| tasks.iter().any(|task| task.id == selection.id));
        let board = div()
            .id("task-board")
            .key_context("CastleTaskBrowser")
            .when(!has_selected, |board| {
                board.track_focus(&self.task_list_focus)
            })
            .tab_index(0)
            .min_h_0()
            .min_w_0()
            .flex_1()
            .flex()
            .gap_3()
            .px_4()
            .py_3()
            .overflow_x_scroll();
        self.task_order_keys(board, cx).children(
            TASK_STATUSES
                .into_iter()
                .filter(|status| self.tasks.filter.is_none_or(|filter| filter == *status))
                .map(|status| {
                    let column = tasks
                        .iter()
                        .copied()
                        .filter(|task| task.status == status)
                        .collect::<Vec<_>>();
                    self.task_column(status, &column, today, cx)
                }),
        )
    }

    fn task_column(
        &self,
        status: TaskStatus,
        tasks: &[&Task],
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> Div {
        let list = div()
            .id(SharedString::from(format!(
                "task-column-{}",
                status.as_str()
            )))
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .pb_3()
            .children(
                tasks
                    .iter()
                    .map(|task| self.task_card(task, today, cx).into_any_element()),
            );
        div()
            .min_w(px(216.))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(36.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_1()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(icon(
                        if status == TaskStatus::Done {
                            "tick-circle"
                        } else {
                            "circle"
                        },
                        12,
                        status_color(status),
                    ))
                    .child(readable_status(status))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(tasks.len().to_string()),
                    ),
            )
            .child(self.task_drop_target(list, TaskMoveTarget::End(status), cx))
    }

    fn task_card(&self, task: &Task, today: NaiveDate, cx: &mut Context<Self>) -> impl IntoElement {
        let id = task.id.clone();
        let card_id = SharedString::from(format!("task-card-{id}"));
        let gap = match self.card_gap(&id, cx) {
            Some(TaskDropEdge::Before) => CARD_GAP,
            Some(TaskDropEdge::After) => -CARD_GAP,
            None => 0.,
        };
        let landing = self
            .tasks
            .landing
            .as_ref()
            .filter(|(moved, _)| moved == &id)
            .map(|(_, start)| {
                let t = cx
                    .background_executor()
                    .now()
                    .duration_since(*start)
                    .as_secs_f32()
                    / FADE.as_secs_f32();
                gpui::ease_out_quint()(t.min(1.))
            });
        let card = self
            .task_card_face(task, today)
            .id(card_id.clone())
            .debug_selector(move || card_id.to_string())
            .when(self.task_selected(&id), |card| {
                card.track_focus(&self.task_list_focus)
            })
            .cursor_pointer()
            .hover(|card| card.bg(rgb(HOVER)))
            .focus(|card| card.border_color(rgb(ACCENT_HOVER)))
            .tab_index(0)
            .role(Role::Button)
            .aria_label(format!("{}, {}", task.title, readable_status(task.status)))
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.select_task(&id, window, cx) {
                    this.task_list_focus.focus(window, cx);
                }
            }));
        // Keep both drop zones on the slot, so the gap also accepts a drop.
        let slot = div()
            .id(SharedString::from(format!("task-slot-{}", task.id)))
            .mb_2()
            .when_some(landing, |slot, t| {
                slot.relative()
                    .top(px(-8. * (1. - t)))
                    .opacity(0.65 + 0.35 * t)
            })
            .child(
                div()
                    .child(self.task_context_menu(card, task, cx))
                    .with_spring(
                        "gap",
                        SpringAnimation::new(POPOVER).to(gap).with_epsilon(0.1),
                        |slot, gap| slot.pt(px(gap.max(0.))).pb(px((-gap).max(0.))),
                    ),
            );
        self.task_reorderable(slot, task, TaskFace::Card, cx)
    }

    /// What a card looks like, on the board and while it is dragged.
    pub(super) fn task_card_face(&self, task: &Task, today: NaiveDate) -> Div {
        let all = self
            .library_state
            .snapshot()
            .map_or(&[][..], |library| library.tasks.as_slice());
        let selected = self.task_selected(&task.id);
        div()
            .p_3()
            .border_1()
            .rounded_md()
            .border_color(rgb(if selected || self.tasks_busy(&task.id) {
                ACCENT
            } else {
                LINE
            }))
            .bg(rgb(if selected { ACTIVE } else { PANEL }))
            .child(
                div()
                    .text_sm()
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(task.status == TaskStatus::Done, |title| {
                        title.line_through().text_color(rgb(MUTED))
                    })
                    .child(task.title.clone()),
            )
            .when_some(parent_title(all, task), |card, parent| {
                card.child(
                    div()
                        .mt_1()
                        .truncate()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child(parent.to_owned()),
                )
            })
            .when_some(waiting_label(all, task), |card, waiting| {
                card.child(
                    div()
                        .mt_1()
                        .text_xs()
                        .text_color(rgb(WAITING))
                        .child(waiting),
                )
            })
            .when(
                task_date(task).is_some() || !task.subtasks.is_empty(),
                |card| {
                    card.child(
                        div()
                            .mt_3()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .when(task_date(task).is_some(), |meta| {
                                let color = due_color(task, today);
                                meta.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .text_color(rgb(color))
                                        .child(icon("calendar", 12, color))
                                        .child(due_label(task, today)),
                                )
                            })
                            .when_some(progress(task), |meta, count| {
                                meta.child(
                                    div()
                                        .ml_auto()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(icon("small-tick", 14, MUTED))
                                        .child(count),
                                )
                            }),
                    )
                },
            )
    }
}

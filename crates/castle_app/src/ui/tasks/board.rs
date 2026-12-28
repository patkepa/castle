use crate::ui::motion::FADE;
use castle_runtime::{Task, TaskStatus};
use chrono::NaiveDate;
use gpui::{Context, Div, FontWeight, Role, SharedString, Stateful, div, prelude::*, px, rgb};

use super::{
    CastleApp, TASK_STATUSES, TaskViewport,
    browser::{due_color, progress},
    card_drag::CARD_GAP,
    ordering::TaskFace,
    presentation::{due_label, task_date},
    readable_status,
    relations::{parent_title, waiting_label},
    status_color, status_icon,
};
use crate::{theme::*, ui::icons::icon};

impl CastleApp {
    pub(super) fn render_task_board(
        &self,
        tasks: &[&Task],
        today: NaiveDate,
        reveal: bool,
        narrowing: bool,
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
            .track_scroll(&self.tasks.board_horizontal_scroll)
            // A vertical wheel gesture belongs to the column under the
            // pointer. GPUI otherwise maps it to horizontal travel as well.
            .restrict_scroll_to_axis()
            .overflow_x_scroll();
        let board = self.task_order_keys(board, cx);
        let mut columns = self.task_board_columns(tasks).peekable();
        if columns.peek().is_none() {
            return board.child(self.empty_tasks(cx).w_full());
        }
        let library = self
            .library_state
            .snapshot()
            .expect("task board has a library");
        board.children(
            columns
                .enumerate()
                .map(|(index, (status, scroll, column))| {
                    let selected = column.iter().position(|task| self.task_selected(&task.id));
                    if (reveal || narrowing) && selected.is_some() {
                        self.tasks.board_horizontal_scroll.scroll_to_item(index);
                    }
                    scroll.prepare(column.len(), 96., selected, &self.task_list_focus, reveal);
                    let cards = column
                        .iter()
                        .map(|task| {
                            if self
                                .tasks
                                .card_drag
                                .as_ref()
                                .is_some_and(|drag| drag.task.id == task.id)
                            {
                                None
                            } else {
                                Some(
                                    library
                                        .task_index_by_id(&task.id)
                                        .expect("task belongs to this snapshot"),
                                )
                            }
                        })
                        .collect();
                    self.task_column(status, &scroll.state, cards, today, cx)
                }),
        )
    }

    /// Rendering and keyboard browsing need the same column order and scroll handles.
    pub(super) fn task_board_columns<'a>(
        &'a self,
        tasks: &'a [&'a Task],
    ) -> impl Iterator<Item = (TaskStatus, &'a TaskViewport, Vec<&'a Task>)> {
        // Keep every status available as a drop target while moving a card.
        let show_empty = self.library_state.preferences().show_empty_task_columns
            || self.tasks.card_drag.is_some();
        TASK_STATUSES
            .into_iter()
            .zip(&self.tasks.board_scroll)
            .filter(|(status, _)| self.tasks.filter.is_none_or(|filter| filter == *status))
            .filter_map(move |(status, scroll)| {
                let mut column = tasks
                    .iter()
                    .copied()
                    .filter(|task| task.status == status)
                    .collect::<Vec<_>>();
                if let Some(drag) = &self.tasks.card_drag {
                    drag.project(status, &mut column);
                }
                (show_empty || !column.is_empty()).then_some((status, scroll, column))
            })
    }

    fn task_column(
        &self,
        status: TaskStatus,
        scroll: &gpui::ListState,
        cards: Vec<Option<usize>>,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> Div {
        let library = self
            .library_state
            .snapshot()
            .expect("task board has a library")
            .clone();
        let count = cards.len();
        let items = gpui::list(
            scroll.clone(),
            cx.processor(move |this, index: usize, _, cx| {
                let card = if let Some(task) = cards[index] {
                    this.task_card(&library.tasks[task], index, today, cx)
                        .into_any_element()
                } else if let Some(drag) = &this.tasks.card_drag {
                    this.card_destination(drag, today, cx).into_any_element()
                } else {
                    return div().into_any_element();
                };
                div().pb(CARD_GAP).child(card).into_any_element()
            }),
        );
        let list = div()
            .debug_selector(|| format!("task-column-{}", status.as_str()))
            .id(SharedString::from(format!(
                "task-column-{}",
                status.as_str()
            )))
            .min_h_0()
            .flex_1()
            .child(items.size_full().pb_3());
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
                    .child(icon(status_icon(status), 12, status_color(status)))
                    .child(readable_status(status))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(count.to_string()),
                    ),
            )
            .child(self.card_drop_target(list, status, scroll, count, cx))
    }

    fn task_card(
        &self,
        task: &Task,
        index: usize,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = task.id.clone();
        let card_id = SharedString::from(format!("task-card-{id}"));
        let landing = self
            .tasks
            .keyboard_landing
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
            .when(self.tasks_busy(&id), |card| card.border_color(rgb(ACCENT)))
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
        let face = div().child(self.task_context_menu(card, task, cx));
        let face = match &self.tasks.card_drag {
            Some(drag) => drag
                .shift_neighbor(face, task.status, index)
                .into_any_element(),
            None => face.into_any_element(),
        };
        let slot = div()
            .id(SharedString::from(format!("task-slot-{}", task.id)))
            .when_some(landing, |slot, t| {
                slot.relative()
                    .top(px(-8. * (1. - t)))
                    .opacity(0.65 + 0.35 * t)
            })
            .child(face);
        self.task_reorderable(slot, task, TaskFace::Card(index), cx)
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
            .border_color(rgb(if selected { ACCENT } else { LINE }))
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

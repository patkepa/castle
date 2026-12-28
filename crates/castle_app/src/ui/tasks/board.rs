use crate::ui::motion::FADE;
use castle_runtime::{Task, TaskStatus};
use chrono::NaiveDate;
use gpui::{
    Context, Div, FontWeight, Role, SharedString, Stateful, div, prelude::*, px, rgb, rgba,
};

use super::{
    CastleApp, TASK_STATUSES, TaskViewport,
    ordering::TaskFace,
    presentation::task_date,
    readable_status,
    relations::{parent_title, waiting_label},
    stone::{self, task_mark},
};
use crate::{
    theme::*,
    ui::{
        brick::{CORNER, FADED_INK, GAP, GROUND, HELD, INK, POINTED, Place, Stone},
        controls::focus_ring,
    },
};

/// How much brighter a card is than the stones around it.
const CARD: f32 = 6.;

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
            .gap(px(GAP))
            .bg(rgb(GROUND))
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
                div().pb(px(GAP)).child(card).into_any_element()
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
                    // Each status mark owns its check animation, including empty columns.
                    .id(SharedString::from(format!(
                        "task-column-heading-{}",
                        status.as_str()
                    )))
                    .h(px(44.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .px(px(13.))
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(QUIET))
                    .child(task_mark(
                        &Task {
                            status,
                            ..Default::default()
                        },
                        false,
                    ))
                    .child(readable_status(status))
                    .child(
                        div()
                            .figures()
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
        let place = Place::Task(id.clone().into());
        let on_white = self.brick.is_on(&place);
        let selected = self.task_selected(&id);
        let composing = self.tasks.form.as_ref().is_some_and(|form| form.is_entry());
        let stone = self
            .brick
            .stone((selected && !composing).then_some(place))
            .base(CARD);
        let card = self
            .task_card_face(task, today, Some(stone), on_white)
            .id(card_id.clone())
            .debug_selector(move || card_id.to_string())
            .when(selected, |card| card.track_focus(&self.task_list_focus))
            .cursor_pointer()
            .focus_visible(|card| card.shadow(focus_ring()))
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

    /// What a card looks like. It is on a stone of the board, or without one
    /// while it is dragged.
    pub(super) fn task_card_face(
        &self,
        task: &Task,
        today: NaiveDate,
        stone: Option<Stone>,
        on_white: bool,
    ) -> Div {
        let all = self
            .library_state
            .snapshot()
            .map_or(&[][..], |library| library.tasks.as_slice());
        let quiet = if on_white { FADED_INK } else { MUTED };
        let title = match (on_white, task.status.is_closed()) {
            (true, _) => INK,
            (_, true) => MUTED,
            _ => TEXT,
        };
        let waiting = waiting_label(all, task);
        let below = waiting
            .clone()
            .or_else(|| parent_title(all, task).map(str::to_owned));
        div()
            .relative()
            .pt(px(11.))
            .px(px(14.))
            .pb(px(12.))
            .rounded(CORNER)
            .text_size(px(UI_SIZE))
            .line_height(px(19.))
            .map(|card| match stone {
                Some(stone) => card.group("task-card").child(stone).child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(CORNER)
                        .group_hover("task-card", |stone| stone.bg(rgba(POINTED))),
                ),
                None => card.bg(rgb(HELD)),
            })
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(title))
                    .line_clamp(3)
                    .child(task.title.clone()),
            )
            .when_some(below, |card, below| {
                card.child(
                    div()
                        .mt(px(3.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(12.5))
                        .line_height(px(18.))
                        .text_color(rgb(quiet))
                        .when(waiting.is_some(), |line| {
                            line.child(task_mark(task, on_white))
                        })
                        .child(div().min_w_0().truncate().child(below)),
                )
            })
            .when(
                task_date(task).is_some() || !task.subtasks.is_empty(),
                |card| {
                    card.child(
                        div()
                            .mt(px(10.))
                            .h(px(20.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(stone::steps(task, on_white))
                            .child(stone::due_tag(task, today, on_white)),
                    )
                },
            )
    }
}

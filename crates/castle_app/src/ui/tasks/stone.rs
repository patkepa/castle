//! The marks on a task's stone: how far it is, whether it is stuck, and when
//! it is due.

use castle_runtime::{Task, TaskStatus};
use chrono::{Datelike, NaiveDate};
use gpui::{
    App, Bounds, Div, FontWeight, IntoElement, PathBuilder, Pixels, SharedString, Window, canvas,
    div, fill, point, prelude::*, px, rgb,
};
use gpui_kit::{base::CheckboxIndicator, component::menu::PopupMenuItem};

use super::{presentation::DateGroup, readable_status, task_date};
use crate::{
    theme::*,
    ui::{
        brick::{CORNER, GROUND, Glitch, INK, SOFT_INK, WHITE},
        icons::{motion, shape},
    },
};

/// The space between the parts of a task's stone.
pub(super) const GAP: f32 = 13.;
/// The end of the stone that says when the task is due, and the cut before it.
const DUE_WIDTH: f32 = 100.;
const CUT: f32 = 2.;
/// How wide a crack is, and how far it leans.
const CRACK: f32 = 7.;
const LEAN: f32 = 10.;
const STEP: f32 = 9.;
const STEP_GAP: f32 = 2.;
/// More steps than this are counted instead of drawn.
pub(in crate::ui) const MOST_STEPS: usize = 9;
const COUNT_WIDTH: f32 = 54.;
const MARK: f32 = 14.;
/// The date of a late card.
pub(in crate::ui) const LOOSE_CARD: u32 = 0x363636;

pub(in crate::ui) fn status_tone(status: TaskStatus) -> StatusTone {
    match status {
        TaskStatus::Todo => StatusTone::Neutral,
        TaskStatus::InProgress => StatusTone::Progress,
        TaskStatus::InReview => StatusTone::Review,
        TaskStatus::Blocked => StatusTone::Waiting,
        TaskStatus::Done => StatusTone::Success,
        TaskStatus::Failed => StatusTone::Danger,
        TaskStatus::Cancelled => StatusTone::Inactive,
    }
}

/// A task's status beside a link to it in a details panel.
pub(in crate::ui) fn status_label(status: TaskStatus) -> Div {
    div()
        .text_color(rgb(status_tone(status).ink(false)))
        .child(readable_status(status))
}

/// A choice in a status menu uses the same mark as a task in that state.
pub(in crate::ui) fn status_choice(status: TaskStatus) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(task_mark(
            &Task {
                status,
                ..Default::default()
            },
            false,
        ))
        .child(readable_status(status))
}

pub(super) fn status_item(
    status: TaskStatus,
    dropdown: crate::ui::controls::Dropdown,
) -> PopupMenuItem {
    PopupMenuItem::element(move |_, _| dropdown.row().child(status_choice(status)))
        .accessibility_label(readable_status(status))
}

/// Whether a task can't go on until something else happens.
pub(super) fn stuck(task: &Task) -> bool {
    task.status == TaskStatus::Blocked || (task.waiting && !task.status.is_closed())
}

/// A dependency can block a task without changing its saved status.
pub(super) fn mark_status(task: &Task) -> TaskStatus {
    if stuck(task) {
        TaskStatus::Blocked
    } else {
        task.status
    }
}

pub(in crate::ui) fn is_late(task: &Task, today: NaiveDate) -> bool {
    DateGroup::for_task(task, today) == DateGroup::Overdue
}

/// How many of a task's steps are done, from 0 to 1.
fn share_done(task: &Task) -> f32 {
    let done = task.subtasks.iter().filter(|step| step.completed).count();
    done as f32 / task.subtasks.len().max(1) as f32
}

/// The small block that shows how a task is doing: empty, filling up, cracked
/// or whole.
pub(in crate::ui) fn task_mark(task: &Task, on_white: bool) -> CheckboxIndicator {
    scaled_task_mark(task, on_white, 1.)
}

/// The same block on a canvas, which is seen at any `zoom`.
pub(in crate::ui) fn scaled_task_mark(task: &Task, on_white: bool, zoom: f32) -> CheckboxIndicator {
    let scale = |size: f32| px(size * zoom);
    let status = mark_status(task);
    let done = status == TaskStatus::Done;
    let color = status_tone(status).ink(on_white);
    let whole = match status {
        TaskStatus::Failed => Some("failed"),
        TaskStatus::Cancelled => Some("cancelled"),
        TaskStatus::Blocked => Some("cracked"),
        _ => None,
    };
    let filled = match status {
        // A review is the last step before a task is whole.
        TaskStatus::InReview => 0.85,
        TaskStatus::InProgress if task.subtasks.is_empty() => 0.5,
        TaskStatus::InProgress => share_done(task).max(0.2),
        _ => share_done(task),
    };
    let mark = CheckboxIndicator::new()
        .checked(done)
        .relative()
        .flex_none()
        .size(scale(MARK))
        .rounded(scale(4.));
    let mark = match whole {
        Some(name) => mark.child(shape(name, MARK * zoom, color)),
        None => mark
            .border(scale(1.5))
            .border_color(rgb(color))
            .when(done, |mark| mark.bg(rgb(color)))
            .when(!done && filled > 0., |mark| {
                mark.child(
                    div()
                        .absolute()
                        .left(scale(1.5))
                        .right(scale(1.5))
                        .bottom(scale(1.5))
                        .h(scale((8. * filled).max(1.5)))
                        .rounded(scale(1.))
                        .bg(rgb(color)),
                )
            }),
    };
    let tick = if on_white { WHITE } else { RAISED };
    mark.child(motion::check(done, scale(MARK), tick))
}

/// How much room the steps take.
fn steps_width(task: &Task) -> f32 {
    match task.subtasks.len() {
        0 => 0.,
        count if count > MOST_STEPS => COUNT_WIDTH,
        count => count as f32 * (STEP + STEP_GAP) - STEP_GAP,
    }
}

/// A small square for every step, lit once it is done.
pub(super) fn steps(task: &Task, on_white: bool) -> Div {
    let count = task.subtasks.len();
    let row = div()
        .flex_none()
        .w(px(steps_width(task)))
        .flex()
        .justify_end()
        .items_center();
    if count > MOST_STEPS {
        let done = task.subtasks.iter().filter(|step| step.completed).count();
        let color = if done == count {
            StatusTone::Success.ink(on_white)
        } else if on_white {
            SOFT_INK
        } else {
            MUTED
        };
        return row
            .figures()
            .text_size(px(12.5))
            .text_color(rgb(color))
            .child(format!("{done} of {count}"));
    }
    let done = task.subtasks.iter().map(|step| step.completed);
    row.child(squares(done, on_white, 1.))
}

/// A small square for each of the steps `done` tells about.
pub(in crate::ui) fn squares(
    done: impl IntoIterator<Item = bool>,
    on_white: bool,
    zoom: f32,
) -> Div {
    div().flex().gap(px(STEP_GAP * zoom)).children(
        done.into_iter()
            .map(|done| step_square(done, on_white, zoom)),
    )
}

pub(in crate::ui) fn step_square(done: bool, on_white: bool, zoom: f32) -> Div {
    let color = match (on_white, done) {
        (_, true) => StatusTone::Success.ink(on_white),
        (true, false) => 0xb5b5b5,
        (false, false) => 0x3e3e3e,
    };
    div()
        .flex_none()
        .size(px(STEP * zoom))
        .rounded(px(1.5 * zoom))
        .bg(rgb(color))
}

/// When a task is due, as short as it can be said.
pub(in crate::ui) fn due_word(task: &Task, today: NaiveDate) -> Option<String> {
    let date = task_date(task)?;
    Some(match (date - today).num_days() {
        0 if !task.target_time.is_empty() && task.target_date == date.to_string() => {
            task.target_time.clone()
        }
        0 => "Today".into(),
        -1 => "Yesterday".into(),
        1 => "Tomorrow".into(),
        2..=6 => date.format("%A").to_string(),
        _ if date.year() != today.year() => date.format("%b %Y").to_string(),
        _ => date.format("%-d %b").to_string(),
    })
}

/// When a card's task is due. A date that has passed is a stone of its own.
pub(super) fn due_tag(task: &Task, today: NaiveDate, on_white: bool) -> Div {
    let late = is_late(task, today);
    let color = match (on_white, late) {
        (true, false) => SOFT_INK,
        // A late tag has its own dark background even on a white card.
        (_, true) => DANGER,
        _ => QUIET,
    };
    div()
        .flex_none()
        .figures()
        .text_size(px(12.5))
        .line_height(px(17.))
        .text_color(rgb(color))
        .when(late, |tag| {
            // It sits a little crooked, further out and lower than it should.
            tag.relative()
                .top(px(3.))
                .left(px(5.))
                .px(px(9.))
                .py(px(3.))
                .rounded(CORNER)
                .bg(rgb(if on_white { INK } else { LOOSE_CARD }))
                .font_weight(FontWeight::SEMIBOLD)
        })
        .children(due_word(task, today))
}

/// The end of a task's stone. A date that has passed hangs loose.
pub(super) fn due_column(task: &Task, today: NaiveDate, on_white: bool) -> Div {
    let word = due_word(task, today);
    let words = |color: u32| {
        div()
            .figures()
            .text_size(px(13.))
            .line_height(px(17.))
            .text_color(rgb(color))
            .children(word.clone())
    };
    let column = div()
        .relative()
        .flex_none()
        .w(px(DUE_WIDTH))
        .h_full()
        .flex()
        .items_center()
        .justify_end();
    if !is_late(task, today) {
        let color = match (on_white, task.status.is_closed()) {
            (true, _) => SOFT_INK,
            (_, true) => STILL,
            _ => QUIET,
        };
        return column.pr(px(16.)).child(words(color));
    }
    // The stone of the row ends before it, and this one has slipped.
    let (stone, edge) = if on_white {
        (WHITE, WHITE)
    } else {
        (LOOSE, LOOSE_EDGE)
    };
    column.bg(rgb(GROUND)).child(
        div()
            .debug_selector(|| format!("late-{}", task.id))
            .absolute()
            .left(px(7.))
            .right(px(3.))
            .top(px(6.))
            .bottom_0()
            .rounded(px(4.))
            .bg(rgb(stone))
            .border_t_1()
            .border_color(rgb(edge))
            .flex()
            .items_center()
            .justify_center()
            .child(words(StatusTone::Danger.ink(on_white)).font_weight(FontWeight::SEMIBOLD)),
    )
}

/// The space before the steps, the tilt and the opening shrink together
/// so the task title never sits under a closing crack.
#[derive(Clone, Copy, Default)]
pub(super) struct Crack {
    pub(super) room: f32,
    lean: f32,
    width: f32,
}

impl Crack {
    pub(super) fn for_task(task: &Task) -> Self {
        Self::at(task, if stuck(task) { 1. } else { 0. })
    }

    fn at(task: &Task, fraction: f32) -> Self {
        if fraction == 0. {
            return Self::default();
        }
        let odd = task
            .id
            .bytes()
            .fold(0_u32, |sum, byte| sum + u32::from(byte))
            % 2
            == 1;
        let (room, lean) = if odd { (86., -LEAN) } else { (44., LEAN) };
        Self {
            room: room * fraction,
            lean: lean * fraction,
            width: CRACK * fraction,
        }
    }

    pub(super) fn animated(task: &Task, window: &mut Window, cx: &mut App) -> Self {
        if !window.is_window_active() || Glitch::effects(cx) == Glitch::Off {
            return Self::for_task(task);
        }
        let blocked = stuck(task);
        let change = window.with_id(
            SharedString::from(format!("task-crack-{}", task.id)),
            |window| crate::ui::motion::change(blocked, crate::ui::motion::TRAVEL, window, cx),
        );
        if let Some((_, t)) = change {
            let open = gpui::ease_in_out(t);
            return Self::at(task, if blocked { open } else { 1. - open });
        }
        Self::for_task(task)
    }
}

/// What is cut out of a task's stone: the joint before its date, and a crack
/// while it is stuck.
pub(super) fn cuts(task: &Task, crack: Crack) -> impl IntoElement {
    row_cuts(crack, GAP + steps_width(task))
}

/// The phone puts checklist progress under the task, leaving room for
/// a short cut next to the date without crossing the title.
pub(super) fn phone_cuts(mut crack: Crack) -> impl IntoElement {
    crack.room = 14.;
    row_cuts(crack, 0.)
}

fn row_cuts(crack: Crack, from_date: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            let joint = bounds.right() - px(DUE_WIDTH + CUT);
            window.paint_quad(fill(
                Bounds::from_corners(
                    point(joint, bounds.top()),
                    point(joint + px(CUT), bounds.bottom()),
                ),
                rgb(GROUND),
            ));
            if crack.width <= 0. {
                return;
            }
            let lean = crack.lean;
            let x = joint - px(from_date + crack.room);
            if x < bounds.center().x {
                return;
            }
            let (top, bottom) = (x + px(lean / 2.), x - px(lean / 2.));
            let mut path = PathBuilder::fill();
            path.move_to(point(top, bounds.top()));
            path.line_to(point(top + px(crack.width), bounds.top()));
            path.line_to(point(bottom + px(crack.width), bounds.bottom()));
            path.line_to(point(bottom, bounds.bottom()));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, rgb(GROUND));
            }
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_status_has_a_distinct_mark_color_even_when_selected() {
        for on_white in [false, true] {
            let colors =
                super::super::TASK_STATUSES.map(|status| status_tone(status).ink(on_white));
            for (index, color) in colors.iter().enumerate() {
                assert!(!colors[..index].contains(color));
            }
        }
    }

    #[test]
    fn closing_a_crack_releases_title_space_and_straightens_the_cut() {
        let task = Task {
            status: TaskStatus::Blocked,
            ..Default::default()
        };
        let open = Crack::for_task(&task);
        let half = Crack::at(&task, 0.5);
        let shut = Crack::at(&task, 0.);
        assert_eq!(open.width, CRACK);
        assert_eq!(half.width, open.width / 2.);
        assert_eq!(half.lean, open.lean / 2.);
        assert_eq!(half.room, open.room / 2.);
        assert_eq!((shut.width, shut.lean, shut.room), (0., 0., 0.));
    }

    fn due(date: &str, time: &str) -> String {
        let today = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        let task = Task {
            target_date: date.into(),
            target_time: time.into(),
            ..Default::default()
        };
        due_word(&task, today).unwrap()
    }

    #[test]
    fn dates_are_said_the_short_way() {
        assert_eq!(due("2026-12-28", "17:00"), "17:00");
        assert_eq!(due("2026-12-28", ""), "Today");
        assert_eq!(due("2026-12-27", "17:00"), "Yesterday");
        assert_eq!(due("2026-12-29", ""), "Tomorrow");
        assert_eq!(due("2027-01-02", ""), "Saturday");
        assert_eq!(due("2026-09-02", "17:00"), "2 Sep");
        assert_eq!(due("2027-03-02", ""), "Mar 2027");
    }

    #[test]
    fn a_finished_task_is_never_stuck() {
        let mut task = Task {
            status: TaskStatus::InProgress,
            waiting: true,
            ..Default::default()
        };
        assert!(stuck(&task));
        assert_eq!(mark_status(&task), TaskStatus::Blocked);
        task.status = TaskStatus::Done;
        assert!(!stuck(&task));
        assert_eq!(mark_status(&task), TaskStatus::Done);
        task.waiting = false;
        task.status = TaskStatus::Blocked;
        assert!(stuck(&task));
    }
}

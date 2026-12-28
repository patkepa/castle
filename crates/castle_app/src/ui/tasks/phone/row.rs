//! One task in the iPhone list: a checkbox that shows the task's
//! status, a title of up to two lines, and a line of details beneath it.
//!
//! Completing a task fills its checkbox with a tap of the Taptic Engine. The
//! task stays where it was, crossed out, for a moment before it moves to
//! Completed, so a mistaken tap is easy to see and undo.

use std::{cell::Cell, time::Duration};

use castle_runtime::{Task, TaskStatus};
use chrono::{Local, NaiveDate};
use gpui::{
    Animation, AnimationExt, AnyElement, Context, Role, SharedString, SpringAnimation,
    SpringConfig, div, ease_in_out, prelude::*, px, rgb, rgba,
};
use gpui_kit::component::{
    Disableable,
    button::{Button, ButtonVariants},
};

use super::super::{
    form::{fields_from_task, is_reserved},
    presentation::{DateGroup, GROUP_TAG, TaskGroup, due_label, tag_value, task_date},
    readable_status,
    relations::{parent_title, waiting_label},
    status_icon,
};
use crate::{
    theme::*,
    ui::{
        CastleApp,
        haptics::{self, Impact},
        icons::{icon, motion},
    },
};

/// How long a completed task stays in its section before it moves.
const LINGER: Duration = Duration::from_millis(1500);
const CHECK: f32 = 18.;
/// Apple's minimum comfortable touch target.
const TARGET: f32 = 44.;
const RING: u32 = MUTED;
/// Fills the checkbox with a little bounce.
const FILL: SpringConfig = SpringConfig::new(520.0, 20.0, 1.0);
/// How long a task just added stays lit.
const FRESH: Duration = Duration::from_millis(2400);
const FRESH_TINT: u32 = 0xffffff20;

/// A task just added from the quick entry sheet.
pub(in crate::ui::tasks) struct FreshTask {
    pub(super) id: String,
    serial: u64,
    /// Whether the list has scrolled to it yet. It may arrive in the library
    /// a moment after the save returns.
    pub(super) scrolled: Cell<bool>,
}

/// One fact in the line beneath a task's title.
#[derive(Debug, PartialEq)]
pub(super) struct Detail {
    pub(super) icon: Option<&'static str>,
    pub(super) text: String,
    pub(super) color: u32,
}

impl Detail {
    fn new(icon: Option<&'static str>, text: impl Into<String>, color: u32) -> Self {
        Self {
            icon,
            text: text.into(),
            color,
        }
    }
}

/// The details a row shows beneath `task`'s title in `list`: when it is due,
/// a status other than To do, its group unless the list is that group, its
/// checklist's progress, its people and its first tags.
pub(super) fn row_details(
    task: &Task,
    all: &[Task],
    today: NaiveDate,
    list: &TaskGroup,
) -> Vec<Detail> {
    let mut details = Vec::new();
    if let Some(waiting) = waiting_label(all, task) {
        details.push(Detail::new(Some("time"), waiting, WAITING));
    }
    if task_date(task).is_some() {
        let color = match DateGroup::for_task(task, today) {
            DateGroup::Overdue => DANGER,
            DateGroup::Today => ACCENT_HOVER,
            _ => MUTED,
        };
        details.push(Detail::new(None, due_label(task, today), color));
    }
    if !matches!(task.status, TaskStatus::Todo | TaskStatus::Done) {
        details.push(Detail::new(
            None,
            readable_status(task.status),
            if task.status == TaskStatus::Failed {
                DANGER
            } else {
                QUIET
            },
        ));
    }
    if let Some(parent) = parent_title(all, task) {
        details.push(Detail::new(Some("diagram-tree"), parent, MUTED));
    }
    let group = tag_value(&task.tags, GROUP_TAG);
    if !group.is_empty() && !list.same_filter(&TaskGroup::Custom(group.to_owned())) {
        details.push(Detail::new(Some("folder-close"), group, MUTED));
    }
    if !task.subtasks.is_empty() {
        let complete = task.subtasks.iter().filter(|item| item.completed).count();
        details.push(Detail::new(
            Some("small-tick"),
            format!("{complete}/{}", task.subtasks.len()),
            MUTED,
        ));
    }
    if let Some(first) = task.people.first() {
        let text = match task.people.len() {
            1 => first.name.clone(),
            count => format!("{} +{}", first.name, count - 1),
        };
        details.push(Detail::new(Some("person"), text, MUTED));
    }
    details.extend(
        task.tags
            .iter()
            .filter(|tag| !is_reserved(tag))
            .take(2)
            .map(|tag| Detail::new(None, format!("#{tag}"), MUTED)),
    );
    details
}

impl CastleApp {
    pub(super) fn phone_task_row(
        &self,
        task: &Task,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = task.id.clone();
        let done = task.status == TaskStatus::Done;
        let all = self
            .library_state
            .snapshot()
            .map_or(&[][..], |library| library.tasks.as_slice());
        let date = due_label(task, today);
        let details = row_details(task, all, today, &self.tasks.group)
            .into_iter()
            .filter(|detail| detail.text != date || detail.icon.is_some())
            .take(1)
            .collect::<Vec<_>>();
        let crack = super::super::stone::Crack::for_task(task);
        let label = match waiting_label(all, task) {
            Some(waiting) => format!("{}, {}", row_label(task, today), waiting.to_lowercase()),
            None => row_label(task, today),
        };
        let row = div()
            .id(SharedString::from(format!("phone-task-{id}")))
            .flex_none()
            .w_full()
            .flex()
            .items_stretch()
            .role(Role::Button)
            .aria_label(label)
            .relative()
            .child(self.brick.stone(None))
            .cursor_pointer()
            .active(|row| row.bg(rgb(HOVER)))
            .on_click(cx.listener(move |this, _, window, cx| {
                // A tap while a row shows its actions only puts them away.
                if !this.close_task_swipe(cx) {
                    this.select_task(&id, window, cx);
                }
            }))
            .when_some(
                self.tasks
                    .fresh
                    .as_ref()
                    .filter(|fresh| !cx.reduce_motion() && fresh.id == task.id),
                |row, fresh| {
                    // Lights the row, then lets the light fade.
                    row.child(
                        div()
                            .absolute()
                            .inset_0()
                            .bg(rgba(FRESH_TINT))
                            .with_animation(
                                SharedString::from(format!("phone-task-fresh-{}", fresh.serial)),
                                Animation::new(FRESH).with_easing(ease_in_out),
                                |light, shown| light.opacity(1. - shown),
                            ),
                    )
                },
            )
            .child(self.phone_task_check(task, cx))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .min_h(px(TARGET + 12.))
                    .pt(px(11.))
                    .pb(px(10.))
                    .pr(px(if crack.room > 0. { 26. } else { 8. }))
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .line_clamp(2)
                            .text_size(px(14.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .line_height(px(22.))
                            .text_color(rgb(if done { MUTED } else { TEXT }))
                            .when(done, |title| title.line_through())
                            .child(task.title.clone()),
                    )
                    .when(!details.is_empty(), |text| {
                        text.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_x_3()
                                .text_sm()
                                .children(details.into_iter().map(|detail| {
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .text_color(rgb(detail.color))
                                        .when_some(detail.icon, |item, name| {
                                            item.child(icon(name, 14, detail.color))
                                        })
                                        .child(detail.text)
                                })),
                        )
                    }),
            )
            .child(super::super::stone::due_column(task, today, false).h_auto())
            .child(super::super::stone::phone_cuts(crack));
        let track = self.swipeable_task(task, row, cx);
        div()
            .pb(px(crate::ui::brick::GAP))
            .child(self.task_context_menu(track, task, cx))
            .into_any_element()
    }

    /// The checkbox shows the task's current status and toggles completion.
    fn phone_task_check(&self, task: &Task, cx: &mut Context<Self>) -> Button {
        let id = task.id.clone();
        let done = task.status == TaskStatus::Done;
        let just_done = !cx.reduce_motion() && done && self.tasks.lingering.contains_key(&task.id);
        let mark = status_mark(task.status, just_done.then_some(id.as_str()), CHECK);
        let busy = self.tasks.busy.contains(&task.id) || self.task_form_edits(&task.id);
        Button::new(SharedString::from(format!("phone-task-check-{id}")))
            .ghost()
            .rounded(crate::ui::brick::CORNER)
            .w(px(TARGET))
            .h(px(TARGET))
            .mt(px(6.))
            .flex_none()
            .toggled(done)
            .disabled(self.client.is_none() || busy)
            .accessibility_label(if done {
                format!("Mark {} as not done", task.title)
            } else {
                format!("Complete {}", task.title)
            })
            .child(mark)
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.toggle_phone_task_done(id.clone(), cx);
            }))
    }

    /// Completes a task, or reopens a completed one.
    pub(in crate::ui::tasks) fn toggle_phone_task_done(
        &mut self,
        task_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = self.find_task(&task_id) else {
            return;
        };
        if self.tasks.busy.contains(&task_id) || self.tasks.drafts.contains_key(&task_id) {
            return;
        }
        let mut fields = fields_from_task(&task);
        let status = task.status;
        if status == TaskStatus::Done {
            haptics::impact(Impact::Light, 0.6);
            self.tasks.lingering.remove(&task_id);
            fields.status = TaskStatus::Todo;
            self.queue_task_fields(&task, fields, false, cx);
            return;
        }
        let section = DateGroup::for_task(&task, Local::now().date_naive());
        let title = task.title.clone();
        haptics::impact(Impact::Medium, 0.8);
        let linger = !cx.reduce_motion();
        if linger {
            self.tasks.lingering.insert(task_id.clone(), section);
        }
        fields.status = TaskStatus::Done;
        self.quick_update_task(&task, fields, format!("Completed ‘{title}’"), cx);
        if !linger {
            return;
        }
        let timer = cx.background_executor().timer(LINGER);
        cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(&mut *cx, |this, cx| {
                if this.tasks.lingering.remove(&task_id).is_some() {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Lights a task just added and has the list scroll to it.
    pub(in crate::ui::tasks) fn show_fresh_phone_task(
        &mut self,
        id: String,
        cx: &mut Context<Self>,
    ) {
        self.tasks.fresh_serial += 1;
        let serial = self.tasks.fresh_serial;
        self.tasks.fresh = Some(FreshTask {
            id,
            serial,
            scrolled: Cell::new(false),
        });
        let timer = cx.background_executor().timer(FRESH);
        cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(&mut *cx, |this, cx| {
                if this
                    .tasks
                    .fresh
                    .as_ref()
                    .is_some_and(|fresh| fresh.serial == serial)
                {
                    this.tasks.fresh = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}

/// What VoiceOver reads for a row, such as "Buy milk, due today at 09:00,
/// 2 of 5 checklist items".
pub(super) fn row_label(task: &Task, today: NaiveDate) -> String {
    let mut parts = vec![task.title.clone()];
    match task.status {
        TaskStatus::Done => parts.push("completed".into()),
        TaskStatus::Todo => {}
        status => parts.push(readable_status(status).to_lowercase()),
    }
    if task_date(task).is_some() {
        let label = due_label(task, today);
        let deadline = label.strip_prefix("Deadline · ");
        let due = deadline.unwrap_or(&label).replace(" · ", " at ");
        let due = match due.as_str() {
            "Today" | "Tomorrow" => due.to_lowercase(),
            _ if due.starts_with("Today ") || due.starts_with("Tomorrow ") => {
                let (day, rest) = due.split_once(' ').unwrap_or((&due, ""));
                format!("{} {rest}", day.to_lowercase())
            }
            _ => due,
        };
        let kind = if deadline.is_some() {
            "deadline"
        } else {
            "due"
        };
        if DateGroup::for_task(task, today) == DateGroup::Overdue {
            parts.push(format!("overdue, was {kind} {due}"));
        } else {
            parts.push(format!("{kind} {due}"));
        }
    }
    if !task.subtasks.is_empty() {
        let done = task.subtasks.iter().filter(|item| item.completed).count();
        parts.push(format!("{done} of {} checklist items", task.subtasks.len()));
    }
    parts.join(", ")
}

/// The status mark shared by the list and details. A new completion springs in.
pub(super) fn status_mark(status: TaskStatus, animate: Option<&str>, size: f32) -> AnyElement {
    let ring = match status {
        TaskStatus::Todo | TaskStatus::Done => RING,
        TaskStatus::Failed => DANGER,
        _ => QUIET,
    };
    let mark = div()
        .relative()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded(crate::ui::brick::CORNER);
    let mark = match status {
        TaskStatus::Done => {
            let fill = div()
                .size(px(size))
                .rounded(crate::ui::brick::CORNER)
                .bg(rgb(BUTTON));
            if let Some(id) = animate {
                mark.child(
                    fill.with_spring(
                        SharedString::from(format!("phone-task-fill-{id}")),
                        SpringAnimation::new(FILL)
                            .to(1.0_f32)
                            .from(0.4)
                            .with_epsilon(0.001),
                        move |fill, scale: f32| fill.size(px(size * scale)),
                    ),
                )
            } else {
                mark.child(fill)
            }
        }
        TaskStatus::InProgress => mark.border_2().border_color(rgb(ring)).child(
            div()
                .size(px(10.))
                .rounded(crate::ui::brick::CORNER)
                .bg(rgb(ring)),
        ),
        TaskStatus::InReview => mark.border_2().border_color(rgb(ring)).child(
            div()
                .size(px(10.))
                .rounded(crate::ui::brick::CORNER)
                .border_2()
                .border_color(rgb(ring)),
        ),
        TaskStatus::Blocked => mark.border_2().border_color(rgb(ring)).child(
            div()
                .w(px(10.))
                .h(px(2.))
                .rounded(crate::ui::brick::CORNER)
                .bg(rgb(ring)),
        ),
        TaskStatus::Todo => mark.border_2().border_color(rgb(ring)),
        TaskStatus::Failed | TaskStatus::Cancelled => {
            mark.child(icon(status_icon(status), 20, ring).size(px(size)))
        }
    };
    mark.child(motion::check(status == TaskStatus::Done, px(18.), TEXT))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use castle_runtime::{TaskPerson, TaskSubtask};

    fn task() -> Task {
        Task {
            id: "task".into(),
            note_id: "tasks/task".into(),
            route: "/note/tasks/task".into(),
            title: "Call the landlord".into(),
            description: String::new(),
            status: TaskStatus::Blocked,
            target_date: "2026-12-04".into(),
            target_time: "14:00".into(),
            estimate_minutes: 0,
            created_at: String::new(),
            completed_at: String::new(),
            sort_order: 0.,
            modified_at: String::new(),
            tags: vec![
                "group:Home".into(),
                "deadline:2026-12-10".into(),
                "urgent".into(),
            ],
            people: ["Anna", "Ben"]
                .map(|name| TaskPerson {
                    note_id: String::new(),
                    name: name.into(),
                    route: String::new(),
                    avatar_url: String::new(),
                })
                .into(),
            subtasks: [true, false]
                .map(|completed| TaskSubtask {
                    id: String::new(),
                    title: String::new(),
                    completed,
                })
                .into(),
            ..Default::default()
        }
    }

    #[test]
    fn voiceover_reads_status_due_date_and_checklist() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        assert_eq!(
            row_label(&task(), today),
            "Call the landlord, blocked, overdue, was due 4 Dec at 14:00, 1 of 2 checklist items"
        );
        let mut task = task();
        task.status = TaskStatus::Todo;
        task.target_date = "2026-12-05".into();
        task.target_time = "09:00".into();
        task.subtasks.clear();
        assert_eq!(
            row_label(&task, today),
            "Call the landlord, due today at 09:00"
        );
        task.target_date.clear();
        assert_eq!(
            row_label(&task, today),
            "Call the landlord, deadline 10 Dec"
        );
        task.tags.clear();
        assert_eq!(row_label(&task, today), "Call the landlord");
    }

    #[test]
    fn details_flag_late_tasks_and_skip_reserved_tags() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let details = row_details(&task(), &[], today, &TaskGroup::Today);
        let texts = details
            .iter()
            .map(|detail| detail.text.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            texts,
            [
                "4 Dec · 14:00",
                "Blocked",
                "Home",
                "1/2",
                "Anna +1",
                "#urgent"
            ]
        );
        assert_eq!(details[0].color, DANGER);
    }

    #[test]
    fn details_leave_out_the_group_the_list_already_names() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let details = row_details(&task(), &[], today, &TaskGroup::Custom("home".into()));
        assert!(details.iter().all(|detail| detail.text != "Home"));
    }

    #[test]
    fn completed_tasks_show_their_date_quietly() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let mut done = task();
        done.status = TaskStatus::Done;
        let details = row_details(&done, &[], today, &TaskGroup::All);
        assert_eq!(details[0].color, MUTED);
        assert!(details.iter().all(|detail| detail.text != "Blocked"));
    }
}

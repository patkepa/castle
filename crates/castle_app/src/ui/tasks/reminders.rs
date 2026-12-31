//! Notifications are local to a device. Reconcile from committed snapshots,
//! including changes received from another replica, never from a form draft.
use std::{collections::BTreeMap, path::Path};

use castle_runtime::{Task, source_revision};
use chrono::{Local, NaiveDate, NaiveTime, TimeDelta, TimeZone};
use gpui::{Context, Div, Subscription, Window, div, prelude::*, rgb};
use gpui_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
};
use serde::Serialize;

use crate::{theme::*, ui::CastleApp};

#[derive(Default)]
pub(super) struct ReminderState {
    last: Option<Plan>,
    pub(super) notice: Option<&'static str>,
    activation: Option<Subscription>,
    #[cfg(not(target_os = "ios"))]
    clock: Option<gpui::Task<()>>,
    update: Option<gpui::Task<()>>,
}

#[derive(Serialize, PartialEq)]
struct Plan {
    prefix: String,
    items: BTreeMap<String, Reminder>,
}

#[derive(Serialize, PartialEq)]
struct Reminder {
    title: String,
    at: i64,
}

fn fire_time(task: &Task, zone: &impl TimeZone) -> Option<i64> {
    if task.status.is_closed() {
        return None;
    }
    let offset = task.reminder_minutes?;
    let date = task.target_date.parse::<NaiveDate>().ok()?;
    let time = if task.target_time.is_empty() {
        NaiveTime::from_hms_opt(9, 0, 0)?
    } else {
        NaiveTime::parse_from_str(&task.target_time, "%H:%M").ok()?
    };
    let local = date
        .and_time(time)
        .checked_sub_signed(TimeDelta::minutes(i64::from(offset)))?;
    // Use the first occurrence of an ambiguous time, or the first available
    // minute after a spring-forward gap.
    (0..=180).find_map(|minutes| {
        let shifted = local.checked_add_signed(TimeDelta::minutes(minutes))?;
        zone.from_local_datetime(&shifted)
            .earliest()
            .map(|d| d.timestamp())
    })
}

fn reminder_plan(project: &Path, tasks: &[Task]) -> Plan {
    let identity = source_revision(&format!("{:?}", project.as_os_str()));
    let prefix = format!("castle.task.{identity}.");
    let items = tasks
        .iter()
        .filter_map(|task| {
            let at = fire_time(task, &Local)?;
            let key = format!("{prefix}{}", source_revision(&task.id));
            Some((
                key,
                Reminder {
                    title: task.title.clone(),
                    at,
                },
            ))
        })
        .collect();
    Plan { prefix, items }
}

impl CastleApp {
    pub(in crate::ui) fn observe_task_activation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tasks.reminders.activation.get_or_insert_with(|| {
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.sync_task_reminders(true, cx);
                    cx.notify();
                } else {
                    this.journal_task_form(cx);
                    this.save_phone_detail_text(cx);
                }
            })
        });
    }

    pub(in crate::ui) fn sync_task_reminders(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let plan = reminder_plan(&library.project_path, &library.tasks);
        let state = &mut self.tasks.reminders;
        // UIKit reports significant time changes, including midnight.
        #[cfg(not(target_os = "ios"))]
        if state.clock.is_none() {
            let background = cx.background_executor().clone();
            state.clock = Some(cx.spawn(async move |this, cx| {
                let mut day = Local::now().date_naive();
                loop {
                    background.timer(std::time::Duration::from_secs(60)).await;
                    let today = Local::now().date_naive();
                    if today == day {
                        continue;
                    }
                    day = today;
                    if this
                        .update(cx, |this, cx| {
                            this.sync_task_reminders(true, cx);
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }));
        }
        if !force && state.last.as_ref() == Some(&plan) {
            return;
        }
        let result = native::update(&plan);
        state.last = Some(plan);
        state.update = Some(cx.spawn(async move |this, cx| {
            let status = result.recv().await.unwrap_or(3);
            let _ = this.update(cx, |this, cx| {
                this.tasks.reminders.notice = match status {
                    0 => None,
                    1 => Some("Allow Castle notifications in Settings to receive task reminders."),
                    2 => Some("Open the Castle app bundle to receive task reminders."),
                    4 => Some("Only the nearest reminders fit. Reopen Castle to schedule more."),
                    _ => Some("Castle couldn’t schedule all task reminders."),
                };
                cx.notify();
            });
        }));
    }

    pub(super) fn task_reminder_notice(&self, cx: &mut Context<Self>) -> Option<Div> {
        let text = self.tasks.reminders.notice?;
        Some(
            div()
                .flex_none()
                .flex()
                .gap_2()
                .items_center()
                .p_2()
                .text_xs()
                .text_color(rgb(TEXT_SECONDARY))
                .child(div().flex_1().min_w_0().child(text))
                .child(
                    Button::new("retry-task-reminders")
                        .ghost()
                        .small()
                        .label("Retry")
                        .on_click(cx.listener(|this, _, _, cx| this.sync_task_reminders(true, cx))),
                ),
        )
    }
}

pub(crate) use native::install as install_task_notifications;

#[cfg(all(target_vendor = "apple", not(test)))]
mod native {
    use std::ffi::c_void;

    unsafe extern "C" {
        fn castle_install_task_notifications();
        fn castle_update_task_notifications(
            bytes: *const u8,
            len: usize,
            context: *mut c_void,
            callback: extern "C" fn(*mut c_void, i32),
        );
    }

    pub(crate) fn install() {
        // Called once during application launch, on the main thread.
        unsafe { castle_install_task_notifications() }
    }

    extern "C" fn finish(context: *mut c_void, status: i32) {
        // The platform calls back exactly once, including on cancellation.
        let sender = unsafe { Box::from_raw(context.cast::<async_channel::Sender<i32>>()) };
        let _ = sender.try_send(status);
    }

    pub(super) fn update(plan: &super::Plan) -> async_channel::Receiver<i32> {
        let (sender, receiver) = async_channel::bounded(1);
        let bytes = serde_json::to_vec(plan).expect("serializable task reminder plan");
        let context = Box::into_raw(Box::new(sender));
        // The native side copies the buffer and takes ownership of context.
        unsafe {
            castle_update_task_notifications(bytes.as_ptr(), bytes.len(), context.cast(), finish)
        }
        receiver
    }
}

#[cfg(any(not(target_vendor = "apple"), test))]
mod native {
    pub(crate) fn install() {}
    pub(super) fn update(plan: &super::Plan) -> async_channel::Receiver<i32> {
        let (sender, receiver) = async_channel::bounded(1);
        let _ = sender.try_send(if cfg!(test) || plan.items.is_empty() {
            0
        } else {
            2
        });
        receiver
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use castle_runtime::TaskStatus;
    use chrono::Utc;

    #[test]
    fn task_reminders_use_local_time_midnight_offsets_and_cancel_on_completion() {
        let mut task = Task {
            id: "id".into(),
            target_date: "2026-12-24".into(),
            ..Default::default()
        };
        assert_eq!(fire_time(&task, &Utc), None);
        task.reminder_minutes = Some(0);
        let at = |day, h, m| {
            Utc.with_ymd_and_hms(2026, 12, day, h, m, 0)
                .unwrap()
                .timestamp()
        };
        assert_eq!(fire_time(&task, &Utc), Some(at(24, 9, 0)));
        task.target_time = "00:05".into();
        task.reminder_minutes = Some(15);
        assert_eq!(fire_time(&task, &Utc), Some(at(23, 23, 50)));
        let plan =
            |path: &str, task: &Task| reminder_plan(Path::new(path), std::slice::from_ref(task));
        assert_eq!(plan("one", &task).items.len(), 1);
        assert_ne!(plan("one", &task).prefix, plan("two", &task).prefix);
        task.status = TaskStatus::InReview;
        assert_eq!(plan("one", &task).items.len(), 1);
        for status in [TaskStatus::Done, TaskStatus::Failed, TaskStatus::Cancelled] {
            task.status = status;
            assert!(plan("one", &task).items.is_empty());
        }
    }
}

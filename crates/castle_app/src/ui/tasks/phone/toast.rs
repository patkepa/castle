//! A short-lived message above the iPhone's tab bar, such as "Completed
//! ‘Call Anna’", with an Undo button while the change can still be taken
//! back. It leaves by itself after a few seconds.

use std::time::Duration;

use castle_runtime::TaskFields;
use gpui::{
    AnimationExt, AnyElement, Context, SharedString, SpringAnimation, SpringConfig, div,
    prelude::*, px, rgb,
};
use gpui_kit::component::button::{Button, ButtonVariants};

use crate::{
    theme::*,
    ui::{
        CastleApp,
        haptics::{self, Impact},
    },
};

const SHOWN: Duration = Duration::from_secs(4);
/// Long enough to read the message and reach for Undo.
const SHOWN_WITH_UNDO: Duration = Duration::from_secs(6);

/// Rises into place quickly, without overshooting.
const RISE: SpringConfig = SpringConfig::new(500.0, 44.7, 1.0);

pub(in crate::ui) struct TaskToast {
    text: SharedString,
    undo: Option<TaskUndo>,
    serial: u64,
}

/// What a toast's Undo button takes back.
#[derive(Clone)]
pub(in crate::ui) enum TaskUndo {
    /// Puts back a task's fields from before a one-step change.
    Fields {
        task_id: String,
        fields: Box<TaskFields>,
        revision: String,
    },
    /// Restores the task last moved to the Trash.
    Restore,
}

impl CastleApp {
    /// Shows `text` in place of any toast already showing.
    pub(in crate::ui) fn show_task_toast(
        &mut self,
        text: impl Into<SharedString>,
        undo: Option<TaskUndo>,
        cx: &mut Context<Self>,
    ) {
        self.tasks.toast_serial += 1;
        let serial = self.tasks.toast_serial;
        let shown = if undo.is_some() {
            SHOWN_WITH_UNDO
        } else {
            SHOWN
        };
        self.tasks.toast = Some(TaskToast {
            text: text.into(),
            undo,
            serial,
        });
        let timer = cx.background_executor().timer(shown);
        cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(&mut *cx, |this, cx| {
                if this
                    .tasks
                    .toast
                    .as_ref()
                    .is_some_and(|toast| toast.serial == serial)
                {
                    this.tasks.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn invalidate_task_undo(&mut self, id: &str) {
        if matches!(self.tasks.toast.as_ref().and_then(|t| t.undo.as_ref()), Some(TaskUndo::Fields {task_id,..}) if task_id == id)
        {
            self.tasks.toast = None;
        }
    }

    pub(super) fn confirm_task_undo(&mut self, id: &str, saved: String) {
        if let Some(TaskUndo::Fields {
            task_id, revision, ..
        }) = self.tasks.toast.as_mut().and_then(|t| t.undo.as_mut())
            && task_id == id
        {
            *revision = saved;
        }
    }

    fn undo_task_toast(&mut self, cx: &mut Context<Self>) {
        let Some(undo) = self.tasks.toast.take().and_then(|toast| toast.undo) else {
            return;
        };
        haptics::impact(Impact::Light, 0.6);
        match undo {
            TaskUndo::Fields {
                task_id,
                fields,
                revision,
            } => {
                self.undo_task_fields(task_id, *fields, revision, cx);
            }
            TaskUndo::Restore => self.restore_last_task(cx),
        }
        cx.notify();
    }

    /// The toast showing now, if any, for the phone shell to place.
    pub(in crate::ui) fn render_phone_task_toast(
        &self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let current = self
            .tasks
            .toast
            .as_ref()
            .map(|toast| (toast.serial, toast.text.clone()));
        let transition =
            crate::ui::motion::change(current.clone(), crate::ui::motion::FADE, window, cx);
        let (serial, text) = current.or_else(|| transition?.0)?;
        let closing = self.tasks.toast.is_none();
        let undo = self
            .tasks
            .toast
            .as_ref()
            .is_some_and(|toast| toast.undo.is_some());
        let card = div()
            .w_full()
            .h(px(52.))
            .pl_4()
            .pr_1()
            .flex()
            .items_center()
            .gap_2()
            .relative()
            .child(self.brick.stone(None).base(24.))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_sm()
                    .text_color(rgb(TEXT))
                    .child(text),
            )
            .when(undo, |card| {
                card.child(
                    Button::new("phone-task-undo")
                        .ghost()
                        .label("Undo")
                        .h(px(44.))
                        .px_3()
                        .rounded(crate::ui::brick::CORNER)
                        .text_color(rgb(ACCENT_HOVER))
                        .on_click(cx.listener(|this, _, _, cx| this.undo_task_toast(cx))),
                )
            })
            .when(!undo, |card| card.pr_4());
        if cx.reduce_motion() {
            return Some(card.into_any_element());
        }
        Some(
            card.with_spring(
                ("phone-task-toast", serial as usize),
                SpringAnimation::new(if closing {
                    crate::ui::motion::POPOVER
                } else {
                    RISE
                })
                .to(if closing { 1.0_f32 } else { 0. })
                .from(1.0)
                .with_epsilon(0.001),
                |card, offset: f32| card.mt(px(16. * offset)).opacity(1. - offset),
            )
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod saving_tests;

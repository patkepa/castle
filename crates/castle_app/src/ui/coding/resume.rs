//! A continuation belongs to one open chat and never goes through its composer.
use super::*;
use chrono::{DateTime, Local};
use std::time::Duration;

pub(super) struct Pending {
    options: Options,
    reset: Option<i64>,
    refresh_at: i64,
    refreshed: bool,
}

impl Pending {
    pub(super) fn label(&self) -> String {
        match self.reset.and_then(|t| DateTime::from_timestamp(t, 0)) {
            Some(date) => date
                .with_timezone(&Local)
                .format("Usage limit reached. Resuming %b %-d at %H:%M.")
                .to_string(),
            None => "Usage limit reached. Waiting for a reset time.".into(),
        }
    }
}

fn reset_time(usage: Option<&AccountUsage>, now: i64) -> Option<i64> {
    let groups = &usage?.groups;
    let exhausted = |group: &castle_runtime::coding::UsageLimit| {
        group
            .windows()
            .filter(|w| w.remaining_percent == 0)
            .filter_map(|w| w.resets_at)
            .filter(|&t| t > now && DateTime::from_timestamp(t, 0).is_some())
            .max()
    };
    // Prefer the account windows over independent model-specific quotas.
    groups.iter().find_map(exhausted)
}

impl Thread {
    pub(super) fn check_limit(&mut self, update: &Update, usage: Option<&AccountUsage>) -> bool {
        let Update::Finished(error) = update else {
            return false;
        };
        let Some(options) = self.local_turn.take() else {
            return false;
        };
        let Some(error) = error else { return false };
        if self.activity != Activity::Working || self.id.is_none() {
            return false;
        }
        let error = error.to_ascii_lowercase();
        if ![
            "usage limit",
            "hit your limit",
            "rate limit",
            "rate_limit",
            "usage_limit",
        ]
        .iter()
        .any(|phrase| error.contains(phrase))
        {
            return false;
        }
        let now = Local::now().timestamp();
        let reset = reset_time(usage, now);
        self.resume = Some(Pending {
            options,
            reset,
            refresh_at: now + 65,
            refreshed: false,
        });
        reset.is_none()
    }
}

impl CastleApp {
    pub(super) fn resume_limited_chats(
        &mut self,
        now: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut next = None;
        for index in 0..self.coding.threads.len() {
            let thread = &self.coding.threads[index];
            let Some(pending) = &thread.resume else {
                continue;
            };
            let agent = thread.agent;
            let backend = self.coding.backend(agent);
            if !backend.ready() {
                continue;
            }
            let reset = pending
                .reset
                .or_else(|| reset_time(backend.account_usage.as_ref(), now));
            let thread = &mut self.coding.threads[index];
            if thread.busy() || thread.archived || thread.id.is_none() || thread.dispatch {
                thread.resume = None;
                continue;
            }
            let pending = thread.resume.as_mut().unwrap();
            pending.reset = reset;
            let at = reset.unwrap_or(pending.refresh_at);
            if at > now {
                next = Some(at.min(next.unwrap_or(at)));
                continue;
            }
            if reset.is_none() {
                // Both CLIs throttle usage reads for a minute. Try once past that
                // interval, then stop waiting instead of acting on an unrelated future limit.
                if pending.refreshed {
                    thread.resume = None;
                    thread.notice = Some("No reset time available. Resume manually.".into());
                    continue;
                }
                pending.refreshed = true;
                pending.refresh_at = now + 65;
                next = Some(pending.refresh_at.min(next.unwrap_or(pending.refresh_at)));
                self.coding.send_to(agent, Action::Limits);
                continue;
            }
            if thread.repo.action || thread.waiting() {
                continue;
            }
            let pending = thread.resume.take().unwrap();
            let msg = Message {
                prompt: "Continue the interrupted task from where you left off. Check the current state before repeating any work.".into(),
                options: pending.options,
                command: None,
            };
            let key = thread.key();
            self.begin_code(key, msg, window, cx);
        }

        let Some(at) = next else {
            self.coding.resume_timer = None;
            return;
        };
        if self
            .coding
            .resume_timer
            .as_ref()
            .is_some_and(|(due, _)| *due <= at)
        {
            return;
        }
        // Recheck the wall clock after sleep even when another chat is selected.
        let timer = cx
            .background_executor()
            .timer(Duration::from_secs((at - now).min(60) as u64));
        let wake = cx.spawn_in(window, async move |this, cx| {
            timer.await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.coding.resume_timer = None;
                app.resume_limited_chats(Local::now().timestamp(), window, cx);
                cx.notify();
            });
        });
        self.coding.resume_timer = Some((at, wake));
    }
}

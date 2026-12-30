//! Project reminders and synced additions live on this device. Requests and
//! results come straight from the chat that owns them, never from a saved copy.
mod schedule;
#[cfg(test)]
mod tests;
mod view;

use std::{ops::Range, path::PathBuf, time::Duration};

use chrono::Local;
use gpui::{Context, Window};
use schedule::{Preferences, Target};
pub(super) use schedule::{Reminder, project_key};

use super::{CastleApp, route_history::Navigation};
use crate::route::Route;

#[derive(Default)]
pub(super) struct Inbox {
    pub(super) open: bool,
    return_focus: Option<gpui::FocusHandle>,
    prefs: Preferences,
    path: Option<PathBuf>,
    reminders: Vec<Reminder>,
    active: Range<usize>,
    now: i64,
    pub(super) error: Option<&'static str>,
    last: Option<Vec<NoticeId>>,
    schedule_changed: bool,
    banner: Option<NoticeId>,
    timer: Option<gpui::Task<()>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum NoticeId {
    Chat(ChatId),
    Reminder(String),
    Synced(Target),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum ChatId {
    Local { key: u64, request: Option<u64> },
    Remote { grant: String, thread: String },
}

impl ChatId {
    pub(super) fn pending(&self) -> bool {
        !matches!(self, Self::Local { request: None, .. })
    }
}

pub(super) struct Chat<'a> {
    pub id: ChatId,
    pub title: String,
    pub context: String,
    pub status: &'static str,
    pub detail: Option<&'a str>,
    pub can_decide: bool,
}

impl Inbox {
    fn persist(&mut self) {
        self.error = self
            .path
            .as_ref()
            .and_then(|path| self.prefs.save(path).err())
            .map(|_| "Couldn’t save inbox settings on this device.");
    }

    fn count(&self) -> usize {
        self.last.as_ref().map_or(0, Vec::len)
    }

    fn hide_banner(&mut self) {
        self.banner = None;
        self.timer = None;
    }
}

impl CastleApp {
    fn inbox_chats(&self) -> Vec<Chat<'_>> {
        if self.policy().remote_agents {
            self.remote_agents.inbox_chats()
        } else {
            self.coding.inbox_chats()
        }
    }

    /// The first snapshot populates the inbox quietly. Later arrivals get a
    /// short preview. No request text or decision buttons on the preview.
    pub(super) fn refresh_inbox(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.library_state.snapshot().is_none() || self.library_chooser_visible {
            self.inbox.open = false;
            self.inbox.hide_banner();
            return;
        }
        let remote = self.policy().remote_agents;
        let active = window.is_window_active() && self.can_navigate_from_shell();
        let inbox = &mut self.inbox;
        if inbox.open || !active {
            inbox.hide_banner();
        }
        // Avoid cloning reminder keys or synced record IDs on animation frames.
        if !remote
            && !inbox.schedule_changed
            && let Some(previous) = &inbox.last
            && self.coding.inbox_ids().map(NoticeId::Chat).eq(previous
                .iter()
                .take_while(|id| matches!(id, NoticeId::Chat(_)))
                .cloned())
        {
            return;
        }
        inbox.schedule_changed = false;
        let mut ids: Vec<_> = if remote {
            self.remote_agents.inbox_ids().map(NoticeId::Chat).collect()
        } else {
            self.coding.inbox_ids().map(NoticeId::Chat).collect()
        };
        ids.extend(
            inbox.reminders[inbox.active.clone()]
                .iter()
                .rev()
                .map(|r| NoticeId::Reminder(r.id())),
        );
        ids.extend(
            inbox
                .prefs
                .incoming
                .iter()
                .rev()
                .map(|a| NoticeId::Synced(a.target.clone())),
        );
        if inbox.last.as_ref() == Some(&ids) {
            return;
        }
        if inbox.banner.as_ref().is_some_and(|id| !ids.contains(id)) {
            inbox.hide_banner();
        }
        if !inbox.open
            && active
            && let Some(previous) = &inbox.last
            && let Some(id) = ids.iter().find(|id| !previous.contains(id))
        {
            inbox.banner = Some(id.clone());
            let timer = cx.background_executor().timer(Duration::from_secs(6));
            inbox.timer = Some(cx.spawn(async move |app, cx| {
                timer.await;
                let _ = app.update(cx, |app, cx| {
                    app.inbox.banner = None;
                    cx.notify();
                });
            }));
        }
        inbox.last = Some(ids);
    }

    fn toggle_inbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.inbox.open {
            self.close_inbox(window, cx);
            return;
        }
        if self.search_palette.is_some() {
            self.close_search_palette(window, cx);
        }
        if !self.can_navigate_from_shell() {
            return;
        }
        self.dismiss_sidebar(window, cx);
        self.inbox.open = true;
        self.inbox.return_focus = window.focused(cx);
        window.focus(&self.inbox_focus, cx);
        self.inbox.hide_banner();
        cx.notify();
    }

    fn close_inbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.inbox.open = false;
        if let Some(focus) = self.inbox.return_focus.take() {
            window.focus(&focus, cx);
        } else {
            self.focus_shell(window, cx);
        }
        cx.notify();
    }

    fn open_notification(&mut self, target: &Target, window: &mut Window, cx: &mut Context<Self>) {
        if !self
            .library_state
            .snapshot()
            .is_some_and(|s| s.note_by_id(target.note()).is_some())
        {
            return;
        }
        self.close_inbox(window, cx);
        match target {
            Target::Task(note) => self.show_task_in_tasks(note, window, cx),
            Target::Event(note, date) => self.follow_reader_route(
                Route::Calendar {
                    date: Some(*date),
                    event: Some(note.clone()),
                },
                None,
                window,
                cx,
            ),
        }
        cx.notify();
    }

    fn open_inbox_chat(&mut self, chat: &ChatId, window: &mut Window, cx: &mut Context<Self>) {
        self.close_inbox(window, cx);
        if !self.navigate_with_history(Navigation::push(Route::Code, None), cx) {
            cx.notify();
            return;
        }
        match chat {
            ChatId::Local { key, .. } => {
                if let Some(index) = self.coding.chat_index(*key) {
                    self.activate_thread(index, cx);
                    self.focus_thread_draft(window, cx);
                }
            }
            ChatId::Remote { grant, thread } => self.open_inbox_remote(grant, thread, cx),
        }
        cx.notify();
    }

    fn handle_reminder(&mut self, id: &str, snooze: bool, cx: &mut Context<Self>) {
        if !self.inbox.reminders[self.inbox.active.clone()]
            .iter()
            .any(|r| r.id() == id)
        {
            return;
        }
        let at = snooze.then(|| (Local::now().timestamp().div_euclid(60) + 10) * 60);
        self.inbox.prefs.actions.insert(id.to_owned(), at);
        self.inbox.persist();
        self.sync_task_reminders(false, cx);
        cx.notify();
    }

    fn dismiss_arrival(&mut self, target: &Target, cx: &mut Context<Self>) {
        self.inbox.prefs.incoming.retain(|a| &a.target != target);
        self.inbox.schedule_changed = true;
        self.inbox.persist();
        cx.notify();
    }
}

use chrono::{DateTime, Local};
use gpui::{
    AnyElement, Context, Corners, Div, FontWeight, Window, deferred, div, prelude::*, px, rgb,
};
use gpui_kit::component::button::Button;

use super::{CastleApp, Chat, ChatId, NoticeId, Reminder, Target};
use crate::{
    theme::*,
    ui::{
        brick::{self, GAP},
        coding::transcript,
        controls::{self, words},
        icons::icon,
        motion,
    },
};

const WIDTH: f32 = 382.;

impl CastleApp {
    pub(in crate::ui) fn inbox_button(&self, cx: &mut Context<Self>) -> Div {
        let count = self.inbox.count();
        let label = match count {
            0 => "Inbox".to_owned(),
            1 => "Inbox, 1 notification".to_owned(),
            _ => format!("Inbox, {count} notifications"),
        };
        let open = self.inbox.open;
        let side = self.metrics().course;
        let button = self
            .top_bar_icon("top-bar-inbox", "Inbox", open, cx)
            .size(side)
            .aria_expanded(open)
            .accessibility_label(label.clone())
            .tooltip(label)
            .child(icon(
                "inbox",
                16,
                if open || count > 0 { TEXT } else { QUIET },
            ))
            .on_click(cx.listener(|app, _, window, cx| app.toggle_inbox(window, cx)));
        self.brick
            .slab_of(
                self.brick
                    .stone(None)
                    .base(if open { 18. } else { 0. })
                    .corners(Corners {
                        top_right: brick::OUTER_CORNER,
                        ..Corners::all(brick::CORNER)
                    }),
            )
            .size(side)
            .flex_none()
            .child(self.lift("inbox-target", button))
            .when(count > 0, |tile| {
                tile.child(
                    div()
                        .absolute()
                        .top(px(6.))
                        .right(px(6.))
                        .size(px(7.))
                        .rounded(px(2.))
                        .bg(rgb(INBOX_PENDING))
                        .debug_selector(|| "inbox-badge".into()),
                )
            })
    }

    pub(in crate::ui) fn inbox_layer(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
        covered: bool,
    ) -> Option<AnyElement> {
        if covered || !self.can_navigate_from_shell() {
            return None;
        }
        let insets = window.insets().effective();
        let width =
            px(WIDTH).min(window.viewport_size().width - insets.left - insets.right - px(2. * GAP));
        let top = insets.top + px(self.top_bar_height());
        let right = insets.right + px(GAP);
        if !self.inbox.open {
            let id = self.inbox.banner.as_ref()?;
            let (glyph, status, title) = match id {
                NoticeId::Chat(id) => {
                    let chat = self.inbox_chats().into_iter().find(|c| &c.id == id)?;
                    ("chat", chat.status.to_owned(), chat.title)
                }
                NoticeId::Reminder(id) => {
                    let item = self.inbox.reminders[self.inbox.active.clone()]
                        .iter()
                        .find(|r| r.id() == *id)?;
                    (
                        item.target.icon(),
                        item.label(self.inbox.now),
                        item.title.clone(),
                    )
                }
                NoticeId::Synced(target) => {
                    let note = self.library_state.snapshot()?.note_by_id(target.note())?;
                    (target.icon(), target.added().into(), note.title.clone())
                }
            };
            let preview = self
                .brick
                .slab_of(self.brick.stone(None).base(18.))
                .id("inbox-preview")
                .debug_selector(|| "inbox-preview".into())
                .absolute()
                .top(top)
                .w(width)
                .occlude()
                .role(gpui::Role::Alert)
                .aria_label(format!("{status}. {title}"))
                .border(px(GAP))
                .border_color(rgb(CANVAS))
                .rounded(px(6.))
                .child(
                    controls::stone_button("inbox-preview-open", cx)
                        .accessibility_label("Open inbox")
                        .h(px(66.))
                        .w_full()
                        .px(px(14.))
                        .child(icon(glyph, 16, QUIET))
                        .child(
                            div()
                                .ml_2()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(words(status).text_color(rgb(QUIET)).truncate())
                                .child(words(title).text_color(rgb(TEXT)).truncate()),
                        )
                        .child(icon("chevron-right", 14, QUIET))
                        .on_click(cx.listener(|app, _, window, cx| app.toggle_inbox(window, cx))),
                );
            return Some(
                deferred(motion::floating_panel(
                    "inbox-preview-slide",
                    preview,
                    right,
                ))
                .into_any_element(),
            );
        }
        let panel = div()
            .id("inbox-panel")
            .debug_selector(|| "inbox-panel".into())
            .occlude()
            .absolute()
            .top(top)
            .bottom(insets.bottom + px(GAP))
            .w(width)
            .pl(px(GAP))
            .bg(rgb(CANVAS))
            .flex()
            .flex_col()
            .gap(px(GAP))
            .font_family(UI_FONT)
            .text_size(px(UI_SIZE))
            .line_height(px(UI_LINE))
            .text_color(rgb(TEXT))
            .child(self.inbox_header(cx))
            .child(self.inbox_list(cx))
            .child(self.inbox_settings(cx));
        let app = cx.weak_entity();
        Some(
            self.modal(
                "Inbox",
                motion::floating_panel("inbox-slide", panel, right),
                cx,
            )
            .focus_handle(self.inbox_focus.clone())
            .on_ok(|_, _, _| false)
            .close_on_backdrop_press(true)
            .on_open_change(move |open, _, window, cx| {
                if !open {
                    let _ = app.update(cx, |app, cx| app.close_inbox(window, cx));
                }
            })
            .into_any_element(),
        )
    }

    fn inbox_header(&self, cx: &mut Context<Self>) -> Div {
        let count = self.inbox.count();
        self.brick
            .slab()
            .flex_none()
            .h(self.metrics().course)
            .flex()
            .items_center()
            .pl(px(15.))
            .gap_2()
            .child(
                div()
                    .font_family(HEAD_FONT)
                    .text_size(px(16.))
                    .child("Inbox"),
            )
            .when(count > 0, |header| {
                header.child(words(count.to_string()).figures().text_color(rgb(QUIET)))
            })
            .child(div().flex_1())
            .child(
                controls::glyph_button("inbox-close", "cross", "Close inbox", false, cx)
                    .size(self.metrics().course)
                    .on_click(cx.listener(|app, _, window, cx| app.close_inbox(window, cx))),
            )
    }

    fn inbox_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let inbox = &self.inbox;
        let error = inbox.error.or(self.remote_agents.notice.as_deref());
        let mut list = div()
            .id("inbox-feed")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .when_some(error, |list, error| {
                list.child(
                    self.brick
                        .slab()
                        .id("inbox-error")
                        .role(gpui::Role::Alert)
                        .aria_label(error.to_owned())
                        .p_3()
                        .text_color(rgb(DANGER))
                        .child(error.to_owned()),
                )
            });
        for chat in self.inbox_chats() {
            list = list.child(self.chat_card(chat, cx));
        }
        for item in inbox.reminders[inbox.active.clone()].iter().rev() {
            list = list.child(self.reminder_card(item, cx));
        }
        for added in inbox.prefs.incoming.iter().rev() {
            let Some(note) = self
                .library_state
                .snapshot()
                .and_then(|s| s.note_by_id(added.target.note()))
            else {
                continue;
            };
            let target = added.target.clone();
            let id = format!("added-{}", target.note());
            let actions = buttons().child(self.open_record(&id, &target, cx)).child(
                self.inbox_action(&id, "dismiss", "Dismiss", false)
                    .on_click(cx.listener(move |app, _, _, cx| app.dismiss_arrival(&target, cx))),
            );
            list = list.child(
                self.card(&id, added.target.icon(), added.target.added(), QUIET)
                    .child(title(&note.title))
                    .child(actions),
            );
        }
        if inbox.count() == 0 && error.is_none() {
            list =
                list.child(
                    self.brick
                        .slab()
                        .flex_1()
                        .min_h(px(150.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .text_center()
                        .gap_2()
                        .p_4()
                        .debug_selector(|| "inbox-empty".into())
                        .child(icon("inbox", 22, MUTED))
                        .child(words("You’re all caught up"))
                        .child(div().max_w(px(258.)).text_color(rgb(QUIET)).child(
                            "Chat requests, task reminders and upcoming events appear here.",
                        )),
                );
        }
        list
    }

    fn inbox_settings(&self, cx: &mut Context<Self>) -> Div {
        self.brick
            .slab_of(self.brick.stone(None).corners(Corners {
                bottom_right: brick::OUTER_CORNER,
                ..Corners::all(brick::CORNER)
            }))
            .flex_none()
            .flex()
            .flex_col()
            .px(px(14.))
            .py_2()
            .child(
                div()
                    .min_h(self.metrics().sidebar_row)
                    .flex()
                    .items_center()
                    .child(
                        controls::switch(
                            "inbox-calendar-alerts",
                            "System alerts for events",
                            self.inbox.prefs.calendar_alerts,
                        )
                        .on_change(cx.listener(|app, enabled, _, cx| {
                            app.inbox.prefs.calendar_alerts = *enabled;
                            app.inbox.persist();
                            app.sync_task_reminders(true, cx);
                            cx.notify();
                        })),
                    ),
            )
            .child(
                div()
                    .text_color(rgb(MUTED))
                    .text_size(px(12.5))
                    .child("15 minutes before each event on this device."),
            )
            .children(self.task_reminder_notice(cx))
    }

    fn card(&self, id: &str, glyph: &'static str, status: &str, ink: u32) -> gpui::Stateful<Div> {
        let id = format!("inbox-{id}");
        self.brick
            .slab_of(self.brick.stone(None).base(5.))
            .id(gpui::SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(7.))
            .p(px(15.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon(glyph, 15, ink))
                    .child(words(status.to_owned()).text_color(rgb(ink)).figures()),
            )
    }

    fn inbox_action(&self, id: &str, action: &str, label: &'static str, primary: bool) -> Button {
        let id = format!("inbox-{action}-{id}");
        controls::compact_button(gpui::SharedString::from(id.clone()), label, primary)
            .h(self.metrics().canvas_action)
            .px(px(10.))
            .debug_selector(move || id.clone())
    }

    fn open_record(&self, id: &str, target: &Target, cx: &Context<Self>) -> Button {
        let label = match target {
            Target::Task(_) => "Open task",
            Target::Event(..) => "Open event",
        };
        let target = target.clone();
        self.inbox_action(id, "open", label, true)
            .on_click(cx.listener(move |app, _, window, cx| {
                app.open_notification(&target, window, cx);
            }))
    }

    fn reminder_card(&self, item: &Reminder, cx: &Context<Self>) -> impl IntoElement {
        let id = item.id();
        let snooze = id.clone();
        let dismiss = id.clone();
        let actions = buttons()
            .child(self.open_record(&id, &item.target, cx))
            .child(
                self.inbox_action(&id, "snooze", "Snooze 10 min", false)
                    .on_click(
                        cx.listener(move |app, _, _, cx| app.handle_reminder(&snooze, true, cx)),
                    ),
            )
            .child(
                self.inbox_action(&id, "dismiss", "Dismiss", false)
                    .on_click(
                        cx.listener(move |app, _, _, cx| app.handle_reminder(&dismiss, false, cx)),
                    ),
            );
        self.card(&id, item.target.icon(), &item.label(self.inbox.now), QUIET)
            .child(title(&item.title))
            .child(actions)
    }

    fn chat_card(&self, chat: Chat<'_>, cx: &mut Context<Self>) -> impl IntoElement {
        let id = match &chat.id {
            ChatId::Local { key, request } => format!("chat-{key}-{}", request.unwrap_or_default()),
            ChatId::Remote { thread, .. } => format!("remote-{thread}"),
        };
        let remote = match &chat.id {
            ChatId::Remote { thread, .. } => self.inbox_remote_request(thread, cx),
            _ => None,
        };
        let open = chat.id.clone();
        let mut actions = buttons().child(
            self.inbox_action(&id, "chat", "Open chat", !chat.can_decide)
                .on_click(
                    cx.listener(move |app, _, window, cx| app.open_inbox_chat(&open, window, cx)),
                ),
        );
        if chat.can_decide {
            for (action, label, allow) in
                [("decline", "Decline", false), ("allow", "Allow once", true)]
            {
                let key = chat.id.clone();
                actions = actions.child(self.inbox_action(&id, action, label, allow).on_click(
                    cx.listener(move |app, _, _, cx| app.decide_inbox_request(&key, allow, cx)),
                ));
            }
        } else if let ChatId::Local { key, request: None } = chat.id {
            actions = actions.child(
                self.inbox_action(&id, "dismiss", "Dismiss", false)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.coding.dismiss_result(key);
                        cx.notify();
                    })),
            );
        }
        let ink = if chat.id.pending() {
            INBOX_PENDING
        } else if chat.status == "Failed" {
            DANGER
        } else {
            QUIET
        };
        self.card(&id, "chat", chat.status, ink)
            .child(title(&chat.title))
            .child(div().text_color(rgb(QUIET)).child(chat.context))
            .when(chat.can_decide, |card| {
                card.child(
                    div()
                        .text_color(rgb(QUIET))
                        .child("This may allow access outside the workspace sandbox."),
                )
            })
            .when_some(chat.detail, |card, detail| {
                card.child(
                    div()
                        .id("request-detail")
                        .max_h(px(190.))
                        .overflow_scroll()
                        .child(transcript::code(detail)),
                )
            })
            .children(remote)
            .child(actions)
    }
}

fn title(text: &str) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(15.))
        .line_height(px(22.))
        .child(text.to_owned())
}

fn buttons() -> Div {
    div().flex().flex_wrap().gap(px(GAP)).mt(px(5.))
}

impl Target {
    fn icon(&self) -> &'static str {
        match self {
            Self::Event(..) => "calendar",
            Self::Task(_) => "tick-circle",
        }
    }
    fn added(&self) -> &'static str {
        match self {
            Self::Event(..) => "New event from sync",
            Self::Task(_) => "New task from sync",
        }
    }
}

impl Reminder {
    fn label(&self, now: i64) -> String {
        let Some(now) = DateTime::from_timestamp(now - now.rem_euclid(60), 0) else {
            return "Reminder".into();
        };
        let now = now.with_timezone(&Local).naive_local();
        let minutes = (self.due - now).num_minutes();
        let action = match (self.calendar, minutes) {
            (true, 0..=59) => {
                if minutes == 0 {
                    "Starting now".into()
                } else {
                    format!("Starts in {minutes} min")
                }
            }
            (true, _) => "Calendar".into(),
            (false, 0) => "Due now".into(),
            (false, 1..=59) => format!("Due in {minutes} min"),
            (false, _) => "Task due".into(),
        };
        let format = if now.date() == self.due.date() {
            "%H:%M"
        } else {
            "%a %-d %b, %H:%M"
        };
        format!("{action} · {}", self.due.format(format))
    }
}

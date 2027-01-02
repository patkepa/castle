use gpui::{Context, Div, SharedString, Window, div, prelude::*, px, relative, rgb};
use gpui_kit::component::{Icon, Selectable, Sizable, input, menu::PopupMenuItem};

use super::{Action, Activity, Agent, CastleApp, Connection, Panel, Thread, transcript::progress};
use crate::{
    theme::*,
    ui::{
        brick,
        controls::{button, icon_button, primary_action, toolbar_button, words},
        icons::glyph,
        motion,
        panel::{FLOAT_CORNER, afloat},
        sentence::count,
    },
};

/// How wide the words of a conversation get, and how far from its sides they stay.
pub(super) const TEXT_WIDTH: f32 = 690.;
const TEXT_INSET: f32 = 30.;
const NARROW_INSET: f32 = 16.;
/// The room between the words and the message box.
pub(super) const TEXT_END: f32 = 34.;
const PANEL_TOP: f32 = 20.;
/// The most room the castle gets above an empty conversation.
const CASTLE_HEIGHT: f32 = 380.;

/// Castle never signs in to Claude itself. The CLI does, in the user's shell.
const LOGIN: &str = "claude auth login";

/// Product marks from Lobe Icons. See assets/lobe-icons-LICENSE.
pub(in crate::ui) fn agent_icon(agent: Agent) -> Icon {
    let svg: &[u8] = match agent {
        Agent::Codex => include_bytes!("../../../assets/codex.svg"),
        Agent::Claude => include_bytes!("../../../assets/claude.svg"),
    };
    Icon::empty()
        .data(svg)
        .with_size(px(14.))
        .text_color(rgb(QUIET))
}

// Menus can outlive the thread or CLI login they were opened on.
pub(super) fn thread_item(
    app: &gpui::WeakEntity<CastleApp>,
    key: super::Key,
    label: impl Into<SharedString>,
    action: impl Fn(&mut CastleApp, &mut Window, &mut Context<CastleApp>) + 'static,
) -> PopupMenuItem {
    thread_menu_item(app, key, PopupMenuItem::new(label), action)
}

pub(super) fn thread_menu_item(
    app: &gpui::WeakEntity<CastleApp>,
    key: super::Key,
    item: PopupMenuItem,
    action: impl Fn(&mut CastleApp, &mut Window, &mut Context<CastleApp>) + 'static,
) -> PopupMenuItem {
    let app = app.clone();
    item.on_click(move |_, window, cx| {
        let _ = app.update(cx, |app, cx| {
            let coding = &app.coding;
            if app.route == crate::route::Route::Code
                && coding.open()
                && coding
                    .threads
                    .get(coding.selected)
                    .is_some_and(|t| t.key() == key)
            {
                action(app, window, cx);
            }
        });
    })
}

pub(super) const CHAT_LINE: f32 = 26.;

pub(in crate::ui) fn chat_text<T: Styled>(element: T) -> T {
    element.text_size(px(15.5)).line_height(px(CHAT_LINE))
}

pub(in crate::ui) fn caption(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .line_height(px(19.))
        .text_color(rgb(MUTED))
        .child(text.into())
}

/// Says that a chat works in a worktree. It never gives way to a long branch.
pub(super) fn worktree_mark(selector: String) -> Div {
    caption("worktree")
        .debug_selector(move || selector.clone())
        .flex_none()
}

pub(in crate::ui) fn row() -> Div {
    div().flex().min_w_0().items_center().gap_2()
}

pub(in crate::ui) fn column() -> Div {
    div().flex().flex_col().min_w_0().gap_2()
}

/// Keep the same reading measure, composer alignment and inspector breakpoints
/// for local and Mac-hosted conversations.
pub(in crate::ui) fn chat_body(width: f32, full_width: bool) -> (Div, f32) {
    let inset = if width < 580. {
        NARROW_INSET
    } else {
        TEXT_INSET
    };
    let body = div()
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .when(!full_width, |body| {
            body.max_w(px(TEXT_WIDTH + 2. * inset)).px(px(inset))
        });
    (body, inset)
}

pub(in crate::ui) fn chat_stage(
    body: Div,
    notice: Option<Div>,
    foot: Option<Div>,
    review: Option<(f32, Div)>,
) -> Div {
    let talk = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .gap(px(brick::GAP))
        .child(
            div()
                .w_full()
                .flex_1()
                .min_h_0()
                .flex()
                .justify_center()
                .child(body),
        )
        .children(notice)
        .children(foot);
    div()
        .w_full()
        .flex_1()
        .min_h_0()
        .flex()
        .child(talk)
        .child(motion::inspector(
            "code-review",
            review.as_ref().map_or(0., |r| r.0),
            brick::GROUND,
            review.map(|(width, panel)| panel.flex_none().h_full().w(px(width - brick::GAP))),
        ))
}

impl Thread {
    pub(super) fn status(&self, cx: &gpui::App) -> (&'static str, StatusTone) {
        if !self.questions.is_empty() {
            ("Answer", StatusTone::Waiting)
        } else if !self.approvals.is_empty() {
            ("Approve", StatusTone::Waiting)
        } else if self.busy() {
            ("Working", StatusTone::Progress)
        } else if !self.unread && self.has_draft(cx) {
            ("Draft", StatusTone::Neutral)
        } else {
            let result = self.last_result.unwrap_or("");
            (
                if self.unread { "Unread" } else { result },
                super::agent_tone(result),
            )
        }
    }

    /// What is going on in a chat, for the list beside the page.
    pub(super) fn going_on(&self, cx: &gpui::App) -> Option<String> {
        Some(if !self.questions.is_empty() {
            "Needs your answer".into()
        } else if !self.approvals.is_empty() {
            "Needs your approval".into()
        } else if self.busy() {
            let minutes = self
                .started
                .map_or(0, |start| start.elapsed().as_secs() / 60);
            let activity = self
                .turns
                .last()
                .filter(|_| self.activity == Activity::Working)
                .and_then(|turn| super::steps::current(&turn.items, self.checkout()));
            match (activity, minutes) {
                (Some(action), 0) => action,
                (Some(action), _) => format!("{action} · {minutes} min"),
                (None, 0) => "Working".into(),
                (None, _) => format!("Working for {}", count(minutes as i64, "minute", "minutes")),
            }
        } else if self.unread {
            match self.last_result {
                Some("Failed") => "Failed, not read yet",
                Some("Stopped") => "Stopped, not read yet",
                _ => "Finished, not read yet",
            }
            .into()
        } else if self.has_draft(cx) {
            "Draft".into()
        } else {
            match self.last_result? {
                "Done" => "Finished".into(),
                other => other.to_owned(),
            }
        })
    }

    pub(super) fn list_title(&self, cx: &gpui::App) -> String {
        if self.turns.is_empty()
            && self.title.is_none()
            && let Some(line) = self.draft.read(cx).value().trim().lines().next()
        {
            return line.chars().take(80).collect();
        }
        self.title()
    }
}

impl CastleApp {
    /// Changes and file previews share the right side. In a smaller window
    /// they take the conversation's place above the composer.
    pub(in crate::ui) fn code_review_width(&self, window: &Window) -> Option<f32> {
        match self.page_width(window) {
            ..860. => None,
            ..1100. => Some(440.),
            ..1400. => Some(560.),
            _ => Some(700.),
        }
    }

    pub(in crate::ui) fn render_code(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let coding = &self.coding;
        let thread = coding.current();
        let empty = thread.turns.is_empty();
        let first = thread.needs_folder(&coding.projects);
        let ready = coding.ready();
        let open = coding.open();
        let blocked = thread.blocked();
        let preview = coding.media.as_ref();
        let inspector = self.code_review_width(window).filter(|_| {
            open && thread.folder.is_some()
                && (thread.panel == Panel::Changes || preview.is_some())
                && !matches!(thread.activity, Activity::Resuming | Activity::Archiving)
        });
        let width = self.page_width(window) - inspector.unwrap_or_default();
        let inline_preview = preview.filter(|_| inspector.is_none());
        let (mut body, inset) = chat_body(width, inline_preview.is_some());
        let place = (inset, inspector.is_none() && !coding.terminal_open());
        let mut foot = None;
        let mut visible_question = None;
        if let Some(pending) = &thread.resume {
            let key = thread.key();
            body = body.child(
                row()
                    .gap_2()
                    .child(caption(pending.label()).text_color(rgb(WAITING)).flex_1())
                    .child(button("code-cancel-resume", "Cancel auto-resume").on_click(
                        cx.listener(move |app, _, window, cx| app.stop_code(key, window, cx)),
                    )),
            );
        }
        let mut visible_approval = None;
        if ready && thread.panel == Panel::Settings && !blocked {
            body = body.child(self.code_panel(thread, false, window, cx).pt(px(PANEL_TOP)));
        } else if !open {
            let castle = self.coding.current().unsent();
            body = body.child(self.code_sky(width, castle, self.code_setup(cx)));
        } else if matches!(thread.activity, Activity::Resuming | Activity::Archiving) {
            let text = if thread.activity == Activity::Archiving {
                "Archiving thread…"
            } else {
                "Opening thread…"
            };
            body = body.justify_end().pb(px(TEXT_END)).child(progress(text));
        } else {
            if let Some(preview) = inline_preview {
                body = body.child(self.chat_preview(preview, cx));
            } else if thread.panel != Panel::None && inspector.is_none() && !thread.waiting() {
                body = body.child(self.code_panel(thread, false, window, cx).pt(px(PANEL_TOP)));
            } else if let Some(message) = thread.recovered.as_ref().filter(|_| empty) {
                body = body.child(self.code_sending(thread, &message.prompt, cx));
            } else if empty {
                let words = column()
                    .gap_3()
                    .child(self.code_title(if first {
                        "Where are your projects?"
                    } else {
                        "What should we build?"
                    }))
                    .when(thread.unsent() && coding.occupied(thread), |words| {
                        words.child(
                            caption("Another chat is using the same files.")
                                .debug_selector(|| "code-shared-checkout".into()),
                        )
                    })
                    .when(thread.folder.is_none(), |words| {
                        words.child(self.code_first_folder(cx))
                    });
                body = body.child(self.code_sky(width, true, words));
            } else {
                body = body.child(self.code_transcript(thread, cx));
                if thread.transcript.distance_to_end() > px(100.) {
                    body = body.child(self.code_latest(cx));
                }
            }
            let stopping = thread.activity == Activity::Stopping;
            if let Some(approval) = thread.approvals.front().filter(|_| !stopping) {
                visible_approval = Some((thread.key(), approval.request));
                foot = Some(self.code_approval(thread, approval, place, cx));
            } else if !thread.questions.is_empty() && !stopping {
                let question = &thread.questions[0];
                visible_question = Some((thread.key(), question.request, question.answers.len()));
                foot = Some(self.code_questions(thread, place, window, cx));
            } else if !first {
                foot = Some(self.code_composer(thread, width, place, window, cx));
            }
        }
        let notice = coding.active().notice.as_ref().or(thread.notice.as_ref());
        let stage = chat_stage(
            body,
            notice.map(|notice| self.code_notice(notice.clone(), inset, cx)),
            foot,
            inspector.map(|width| {
                let panel = match preview {
                    Some(preview) => self.chat_preview(preview, cx),
                    None => self.code_panel(thread, true, window, cx).into_any_element(),
                };
                (width, div().flex().child(panel))
            }),
        );
        let conversation = column()
            .size_full()
            .gap_0()
            .debug_selector(|| "code-page".into())
            .track_focus(&thread.page_focus)
            .when(visible_approval.is_some(), |page| {
                page.key_context("CastleAgentApproval")
            })
            .capture_key_down(cx.listener(move |app, event, window, cx| {
                app.code_key(event, visible_approval, visible_question, window, cx);
            }))
            .capture_action(cx.listener(|app, _: &input::Search, window, cx| {
                cx.stop_propagation();
                app.search_code(window, cx);
            }))
            .capture_action(cx.listener(|app, _: &input::Escape, window, cx| {
                if app.escape_code(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(self.code_header(cx))
            .child(stage);
        #[cfg(not(target_os = "ios"))]
        let conversation = self.with_code_terminal(conversation, window, cx);
        conversation
    }

    /// What there is to say before a conversation, beside the castle. The
    /// castle stands on the message box until someone writes there.
    pub(in crate::ui) fn code_sky(&self, width: f32, castle: bool, words: Div) -> Div {
        let castle = castle && width >= 560.;
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .children(castle.then(|| {
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .h_full()
                    .max_h(px(CASTLE_HEIGHT))
                    .child(self.brick.keep(false))
            }))
            .child(words.absolute().left_0().bottom(px(TEXT_END)).when_else(
                castle,
                |words| words.w(relative(0.5)),
                |words| words.w_full(),
            ))
    }

    /// Something that went wrong or needs to be known, until it is dismissed.
    pub(in crate::ui) fn code_notice(
        &self,
        notice: String,
        inset: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        self.brick
            .slab_of(self.brick.stone(None).base(4.))
            .flex_none()
            .w_full()
            .flex()
            .justify_center()
            .child(
                row()
                    .w_full()
                    .max_w(px(TEXT_WIDTH + 2. * inset))
                    .min_h(px(40.))
                    .pl(px(inset))
                    .pr(px(inset - 8.))
                    .child(glyph("failed", 12., DANGER))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .py(px(10.))
                            .text_size(px(UI_SIZE))
                            .line_height(px(UI_LINE))
                            .line_clamp(3)
                            .text_ellipsis()
                            .text_color(rgb(QUIET))
                            .child(notice),
                    )
                    .child(
                        icon_button("code-dismiss", "small-cross", "Dismiss notice", false)
                            .on_click(cx.listener(|app, _, _, cx| {
                                if app.policy().remote_agents {
                                    app.remote_agents.notice = None;
                                } else {
                                    app.coding.active_mut().notice = None;
                                    app.coding.current_mut().notice = None;
                                }
                                cx.notify();
                            })),
                    ),
            )
    }

    /// Floats over the end of a conversation that goes on further down.
    pub(in crate::ui) fn code_latest(&self, cx: &mut Context<Self>) -> Div {
        div()
            .absolute()
            .bottom(px(12.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                afloat(div()).occlude().child(
                    toolbar_button("code-latest")
                        .debug_selector(|| "code-latest".into())
                        .h(px(32.))
                        .px(px(13.))
                        .rounded(FLOAT_CORNER)
                        .child(words("Go to the latest").text_color(rgb(QUIET)))
                        .on_click(cx.listener(|app, _, _, cx| {
                            if app.policy().remote_agents {
                                app.remote_agents.history.transcript.follow();
                            } else {
                                app.coding.current().transcript.follow();
                            }
                            cx.notify();
                        })),
                ),
            )
    }

    pub(in crate::ui) fn code_title(&self, title: impl Into<SharedString>) -> Div {
        div()
            .font_family(HEAD_FONT)
            .text_size(px(20.))
            .line_height(px(29.))
            .child(title.into())
    }

    /// Which agent to set up. Once one is ready, the model menu covers both.
    fn code_agent_choice(&self, cx: &Context<Self>) -> Div {
        let mut choice = row().gap_1();
        for (agent, id) in Agent::ALL
            .into_iter()
            .zip(["code-use-codex", "code-use-claude"])
        {
            let selected = self.coding.agent() == agent;
            choice = choice.child(
                toolbar_button(id)
                    .debug_selector(move || id.into())
                    .accessibility_label(agent.name())
                    .child(agent_icon(agent))
                    .child(agent.name())
                    .selected(selected)
                    .when(selected, |b| b.bg(rgb(ACTIVE)))
                    .on_click(
                        cx.listener(move |app, _, window, cx| app.choose_agent(agent, window, cx)),
                    ),
            );
        }
        choice
    }

    fn code_setup(&self, cx: &mut Context<Self>) -> Div {
        let agent = self.coding.agent();
        let name = agent.name();
        let setup = column().gap_3().when(
            self.coding.current().unsent() && !self.coding.ready(),
            |setup| setup.child(self.code_agent_choice(cx)),
        );
        let retry = |label| {
            button("code-retry", label)
                .on_click(cx.listener(move |this, _, _, cx| this.connect_code(agent, cx)))
        };
        match (&self.coding.active().connection, agent) {
            // The chat is already there.
            (Connection::Checking | Connection::Ready(_), _) => setup,
            (Connection::Missing, _) => {
                let url = match agent {
                    Agent::Codex => "https://developers.openai.com/codex/cli/",
                    Agent::Claude => "https://code.claude.com/docs/en/setup",
                };
                let guide = primary_action("code-install", "Installation guide", cx)
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(url)));
                setup
                    .child(self.code_title(format!("Install {name} CLI")))
                    .child(caption(format!(
                        "Castle uses the {name} CLI on this computer. Install it, then try again."
                    )))
                    .child(row().child(guide).child(retry("Try again")))
            }
            (Connection::Failed, _) => setup
                .child(self.code_title(format!("{name} disconnected")))
                .child(row().child(retry("Reconnect"))),
            (Connection::SignedOut, Agent::Claude) => {
                let copy = primary_action("code-copy-login", "Copy command", cx).on_click(
                    cx.listener(|_, _, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(LOGIN.into()));
                    }),
                );
                setup
                    .child(self.code_title("Sign in to Claude"))
                    .child(caption(format!(
                        "Run {LOGIN} in Terminal and use your Claude subscription. Then check again."
                    )))
                    .child(row().child(copy).child(retry("Check again")))
            }
            (Connection::SignedOut, Agent::Codex) => {
                let login = primary_action("code-sign-in", "Sign in with ChatGPT", cx).on_click(
                    cx.listener(|this, _, _, cx| {
                        if this.coding.send(Action::SignIn) {
                            let backend = this.coding.active_mut();
                            backend.notice = None;
                            backend.connection = Connection::SigningIn;
                            cx.notify();
                        }
                    }),
                );
                setup
                    .child(self.code_title("Code with Codex"))
                    .child(caption(
                        "Use your ChatGPT plan. This also signs you in to the Codex CLI.",
                    ))
                    .child(row().child(login).child(retry("Check again")))
            }
            (Connection::SigningIn, _) => setup
                .child(caption("Finish signing in in your browser."))
                .child(row().child(retry("Cancel"))),
        }
    }
}

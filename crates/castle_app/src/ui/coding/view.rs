use gpui::{Context, Div, Focusable, FontWeight, SharedString, Window, div, prelude::*, px, rgb};
use gpui_kit::component::{
    Disableable, Selectable,
    button::Button,
    input::{self, Enter, Textarea},
    menu::{DropdownMenu, PopupMenuItem},
};

use super::{
    Action, Activity, Agent, Approval, CastleApp, Connection, Panel, Thread, transcript::code,
};
use crate::{
    theme::*,
    ui::{
        controls::{button, icon_button, primary_action, toolbar_button},
        icons::icon,
        motion,
        sidebar::sidebar_label,
    },
};

/// Castle never signs in to Claude itself. The CLI does, in the user's shell.
const LOGIN: &str = "claude auth login";

// Menus can outlive the thread or CLI login they were opened on.
pub(super) fn thread_item(
    app: &gpui::WeakEntity<CastleApp>,
    key: super::Key,
    label: impl Into<SharedString>,
    action: impl Fn(&mut CastleApp, &mut Window, &mut Context<CastleApp>) + 'static,
) -> PopupMenuItem {
    let app = app.clone();
    PopupMenuItem::new(label).on_click(move |_, window, cx| {
        let _ = app.update(cx, |app, cx| {
            let coding = &app.coding;
            if app.route == crate::route::Route::Code
                && coding.ready()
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

pub(super) fn caption(text: impl Into<SharedString>) -> Div {
    div().text_xs().text_color(rgb(MUTED)).child(text.into())
}

pub(super) fn row() -> Div {
    div().flex().min_w_0().items_center().gap_2()
}

pub(super) fn column() -> Div {
    div().flex().flex_col().min_w_0().gap_2()
}

impl Thread {
    pub(super) fn status(&self, cx: &gpui::App) -> (&'static str, u32) {
        if !self.questions.is_empty() {
            ("Answer", WAITING)
        } else if !self.approvals.is_empty() {
            ("Approve", WAITING)
        } else if self.busy() {
            ("Working", ACCENT_HOVER)
        } else if self.unread {
            ("Unread", ACCENT_HOVER)
        } else if self.has_draft(cx) {
            ("Draft", MUTED)
        } else {
            (self.last_result.unwrap_or(""), MUTED)
        }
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
    pub(in crate::ui) fn code_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let coding = &self.coding;
        let mut list = column().gap_0();
        let mut threads: Vec<_> = coding.threads.iter().enumerate().rev().collect();
        let pinned = |t: &Thread| coding.pinned(t);
        // Name the agent only when there is something to tell apart.
        let mixed = Agent::ALL.map(|a| coding.threads.iter().any(|t| t.agent == a)) == [true; 2];
        threads.sort_by_key(|(_, t)| (!pinned(t), t.folder_name()));
        let mut group = None;
        for (index, thread) in threads {
            let category = if pinned(thread) {
                "Pinned".to_owned()
            } else {
                thread.folder_name().unwrap_or_else(|| "Threads".into())
            };
            if group.as_ref() != Some(&category) && !category.is_empty() {
                list = list.child(sidebar_label(category.clone()).truncate());
                group = Some(category);
            }
            let (status, color) = thread.status(cx);
            let label = thread.list_title(cx);
            let folder = thread
                .repo
                .status
                .as_ref()
                .map(|s| s.branch.clone())
                .or_else(|| pinned(thread).then(|| thread.folder_name()).flatten())
                .unwrap_or_default();
            let folder = match (mixed, folder.is_empty()) {
                (false, _) => folder,
                (true, true) => thread.agent.name().into(),
                (true, false) => format!("{} · {folder}", thread.agent.name()),
            };
            let selected = index == coding.selected;
            list = list.child(
                div()
                    .id(("code-thread", index))
                    .debug_selector(move || format!("code-thread-{index}"))
                    .role(gpui::Role::Button)
                    .aria_label(format!("{label} {folder} {status}"))
                    .tab_index(0)
                    .cursor_pointer()
                    .rounded_md()
                    .p_2()
                    .hover(|r| r.bg(rgb(HOVER)))
                    .focus(|r| r.bg(rgb(LINE)))
                    .when(selected, |r| {
                        r.bg(rgb(ACTIVE))
                            .track_focus(&self.focus_regions.sidebar_selected)
                            .anchor_scroll(Some(self.focus_regions.sidebar_selected_anchor.clone()))
                    })
                    .child(div().truncate().text_size(px(13.)).child(label))
                    .when(!folder.is_empty() || !status.is_empty(), |r| {
                        r.child(
                            row()
                                .mt_1()
                                .child(caption(folder).truncate().flex_1().min_w_0())
                                .child(caption(status).text_color(rgb(color))),
                        )
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_thread(index, window, cx)
                    })),
            );
        }
        if let Some(folder) = &coding.current().folder {
            let mut rows = coding.recent_threads(folder);
            if !rows.is_empty() {
                list = list.child(
                    sidebar_label(format!(
                        "Recent in {}",
                        coding.current().folder_name().unwrap_or_default()
                    ))
                    .truncate(),
                );
            }
            let pins = |agent| &coding.backend(agent).preferences.pins;
            rows.sort_by_key(|(agent, r)| !pins(*agent).contains(&r.id));
            let mixed = Agent::ALL.map(|a| rows.iter().any(|(agent, _)| *agent == a)) == [true; 2];
            for (index, (agent, thread)) in rows.into_iter().enumerate() {
                let id = thread.id.clone();
                let title = if mixed {
                    format!("{} · {}", agent.name(), thread.title)
                } else {
                    thread.title.clone()
                };
                list = list.child(
                    self.sidebar_row(("code-recent", index), None, title, false)
                        .debug_selector(move || format!("code-recent-{index}"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.resume_thread(agent, &id, window, cx)
                        })),
                );
            }
        }
        if let Some(folder) = coding.current().folder.clone()
            && let Some((agent, cursor)) = Agent::ALL.into_iter().find_map(|agent| {
                let cursor = coding.backend(agent).cursors.get(folder.path())?;
                Some((agent, cursor.clone()))
            })
        {
            list = list.child(button("code-recent-more", "Load older threads").on_click(
                cx.listener(move |app, _, _, cx| {
                    app.coding.backend_mut(agent).cursors.remove(folder.path());
                    let action = Action::More {
                        folder: folder.clone(),
                        cursor: cursor.clone(),
                    };
                    app.coding.send_to(agent, action);
                    cx.notify();
                }),
            ));
        }
        list
    }

    /// How wide Changes is when it fits beside the conversation. In a smaller
    /// window it takes the conversation's place.
    pub(super) fn code_review_width(&self, window: &Window) -> Option<f32> {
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
        let compact = self.page_width(window) < 580.;
        let empty = thread.turns.is_empty();
        let ready = coding.ready();
        let blocked =
            thread.waiting() || matches!(thread.activity, Activity::Resuming | Activity::Archiving);
        let review = self.code_review_width(window).filter(|_| {
            ready
                && thread.folder.is_some()
                && thread.panel == Panel::Changes
                && !matches!(thread.activity, Activity::Resuming | Activity::Archiving)
        });
        let width = self.page_width(window) - review.unwrap_or_default();
        let mut header = row()
            .w_full()
            .h(px(46.))
            .px_3()
            .flex_none()
            .border_b_1()
            .border_color(rgb(LINE_SOFT))
            .when(!compact, |bar| {
                bar.child(self.render_route_history_buttons(cx))
            });
        if let Some(folder) = &thread.folder {
            header = header.child(
                toolbar_button("code-project")
                    .debug_selector(|| "code-project".into())
                    .accessibility_label("Switch project")
                    .tooltip(folder.path().display().to_string())
                    .selected(thread.panel == Panel::Projects)
                    .disabled(!ready || blocked || self.chooser_open)
                    .child(icon("folder-open", 15, MUTED))
                    .child(
                        div()
                            .max_w(px(if compact { 72. } else { 180. }))
                            .truncate()
                            .text_sm()
                            .child(thread.folder_name().unwrap_or_default()),
                    )
                    .child(icon("chevron-down", 12, MUTED))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.set_code_panel(Panel::Projects, window, cx)
                    })),
            );
        }
        header = header.child(caption(thread.title()).truncate().min_w_0().flex_1());
        if ready && thread.folder.is_some() {
            if self.page_width(window) >= 760.
                && let Some(repo) = &thread.repo.status
            {
                header = header.child(caption(repo.branch.clone()).truncate().max_w(px(130.)));
            }
            header = header
                .child(
                    toolbar_button("code-changes")
                        .debug_selector(|| "code-changes".into())
                        .disabled(blocked)
                        .selected(thread.panel == Panel::Changes)
                        .label(thread.repo.status.as_ref().map_or_else(
                            || "Changes".into(),
                            |s| format!("Changes ({})", s.changes.len()),
                        ))
                        .when(thread.panel == Panel::Changes, |b| b.bg(rgb(ACTIVE)))
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.set_code_panel(Panel::Changes, window, cx)
                        })),
                )
                .child(
                    icon_button(
                        "code-manage",
                        "more",
                        "Thread and projects",
                        thread.panel == Panel::Manage,
                    )
                    .disabled(blocked)
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.set_code_panel(Panel::Manage, window, cx)
                    })),
                );
        }
        header = header
            .when(ready, |bar| {
                bar.child(
                    icon_button(
                        "code-settings",
                        "cog",
                        "Code settings",
                        thread.panel == Panel::Settings,
                    )
                    .disabled(blocked)
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.set_code_panel(Panel::Settings, window, cx)
                    })),
                )
            })
            .when(!empty || coding.threads.len() > 1, |bar| {
                bar.child(
                    icon_button("code-close", "small-cross", "Close thread", false)
                        .disabled(thread.busy() || thread.has_draft(cx) || thread.repo.action)
                        .on_click(cx.listener(|this, _, window, cx| this.close_thread(window, cx))),
                )
            })
            .when(thread.folder.is_some() && ready, |bar| {
                bar.child(
                    icon_button("code-new", "plus", "New thread", false)
                        .on_click(cx.listener(|this, _, window, cx| this.new_thread(window, cx))),
                )
            });

        let mut body = column()
            .size_full()
            .max_w(px(848.))
            .gap_3()
            .px(self.metrics().reader_inset_x)
            .when(width < 580., |body| body.px_4())
            .py_4();
        if let Some(message) = coding.active().notice.as_ref().or(thread.notice.as_ref()) {
            body = body.child(
                row()
                    .child(
                        caption(message.clone())
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_color(rgb(WAITING)),
                    )
                    .child(
                        icon_button("code-dismiss", "small-cross", "Dismiss notice", false)
                            .tooltip(message.clone())
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.coding.active_mut().notice = None;
                                app.coding.current_mut().notice = None;
                                cx.notify();
                            })),
                    ),
            );
        }
        if ready && thread.panel == Panel::Settings && !blocked {
            body = body.child(self.code_panel(thread, cx));
        } else if !ready || thread.folder.is_none() {
            body = body.child(self.code_setup(cx));
            if ready {
                body = body.child(
                    div()
                        .id("code-recent-projects")
                        .max_h(px(215.))
                        .overflow_y_scroll()
                        .child(self.code_projects(cx)),
                );
            }
        } else if matches!(thread.activity, Activity::Resuming | Activity::Archiving) {
            body = body.child(caption(if thread.activity == Activity::Archiving {
                "Archiving thread…"
            } else {
                "Opening thread…"
            }));
        } else {
            if thread.panel != Panel::None && review.is_none() && !thread.waiting() {
                body = body.child(self.code_panel(thread, cx));
            } else if empty {
                body = body
                    .justify_center()
                    .child(self.code_title("What should we build?"));
            } else {
                body = body.child(self.code_transcript(thread, cx));
                if thread.scroll.max_offset().y + thread.scroll.offset().y > px(100.) {
                    body = body.child(button("code-latest", "Jump to latest ↓").on_click(
                        cx.listener(|app, _, _, cx| {
                            app.coding.current().scroll.scroll_to_bottom();
                            cx.notify();
                        }),
                    ));
                }
            }
            if thread.activity == Activity::Stopping {
                body = body.child(caption("Stopping…"));
            } else if let Some(approval) = thread.approvals.front() {
                body = body.child(self.code_approval(thread, approval, cx));
            } else if !thread.questions.is_empty() {
                body = body.child(self.code_questions(thread, cx));
            } else {
                body = body.child(self.code_composer(thread, width, window, cx));
            }
            if empty && (thread.panel == Panel::None || review.is_some()) {
                body = body.child(caption("Use @ for project files or $ for skills. Drop a note or Canvas tab to include an excerpt."));
            }
        }
        column()
            .size_full()
            .gap_0()
            .debug_selector(|| "code-page".into())
            .track_focus(&thread.page_focus)
            .capture_key_down(cx.listener(Self::code_key))
            .capture_action(cx.listener(|app, _: &input::Search, window, cx| {
                cx.stop_propagation();
                app.search_code(window, cx);
            }))
            .capture_action(cx.listener(|app, _: &input::Escape, window, cx| {
                if app.escape_code(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(header)
            .child(
                div()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(div().flex_1().min_w_0().flex().justify_center().child(body))
                    .child(motion::inspector(
                        "code-review",
                        review.unwrap_or_default(),
                        CANVAS,
                        review.map(|width| {
                            self.code_panel(thread, cx)
                                .flex_none()
                                .w(px(width))
                                .h_full()
                                .p_4()
                                .border_l_1()
                                .border_color(rgb(LINE_SOFT))
                        }),
                    )),
            )
    }

    fn code_title(&self, title: impl Into<SharedString>) -> Div {
        div()
            .text_size(self.metrics().library_heading)
            .font_weight(FontWeight::SEMIBOLD)
            .child(title.into())
    }

    /// Shown until a project is open. Later the composer has the same choice.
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
                    .label(agent.name())
                    .selected(selected)
                    .when(selected, |b| b.bg(rgb(ACTIVE)))
                    .on_click(
                        cx.listener(move |app, _, window, cx| app.choose_agent(agent, window, cx)),
                    ),
            );
        }
        choice
    }

    fn code_agent_menu(&self, thread: &Thread, cx: &Context<Self>) -> impl IntoElement {
        let current = thread.agent;
        let key = thread.key();
        let app = cx.weak_entity();
        toolbar_button("code-agent")
            .debug_selector(|| "code-agent".into())
            .accessibility_label(format!("Agent · {}", current.name()))
            .tooltip("Choose an agent for this thread")
            .child(div().text_sm().child(current.name()))
            .child(icon("chevron-down", 12, MUTED))
            .dropdown_menu_with_anchor(gpui::Anchor::BottomLeft, move |menu, _, _| {
                Agent::ALL
                    .into_iter()
                    .fold(menu.min_w(px(150.)).label("Agent"), |menu, agent| {
                        menu.item(
                            thread_item(&app, key, agent.name(), move |app, window, cx| {
                                app.choose_agent(agent, window, cx);
                            })
                            .checked(agent == current),
                        )
                    })
            })
    }

    fn code_setup(&self, cx: &mut Context<Self>) -> Div {
        let agent = self.coding.agent();
        let name = agent.name();
        let setup = column()
            .flex_1()
            .justify_center()
            .gap_3()
            .when(self.coding.current().unsent(), |setup| {
                setup.child(self.code_agent_choice(cx))
            });
        let retry = |label| {
            button("code-retry", label)
                .on_click(cx.listener(move |this, _, _, cx| this.connect_code(agent, cx)))
        };
        match (&self.coding.active().connection, agent) {
            (Connection::Checking, _) => setup.child(caption(format!("Connecting to {name}…"))),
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
            (Connection::Ready(_), _) => {
                let choose = primary_action("code-folder", "Choose folder", cx)
                    .disabled(self.chooser_open)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.choose_code_folder(false, window, cx);
                    }));
                let actions =
                    row()
                        .flex_wrap()
                        .child(choose)
                        .when(cfg!(feature = "dev-assets"), |row| {
                            row.child(button("code-checkout", "Open Castle checkout").on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.choose_code_folder(true, window, cx);
                                }),
                            ))
                        });
                setup
                    .child(self.code_title("Open a project"))
                    .child(caption(format!(
                        "Choose a trusted folder. {name} can read files, make edits and run commands."
                    )))
                    .child(actions)
            }
        }
    }

    fn code_composer(
        &self,
        thread: &Thread,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let focused = thread.draft.focus_handle(cx).is_focused(window);
        let empty = thread.message_text(cx).is_empty();
        let action = if thread.busy() {
            self.code_stop(thread, cx)
        } else if empty || self.chooser_open || thread.repo.action {
            button("code-send", "Send").disabled(true).bg(rgb(ACTIVE))
        } else {
            primary_action("code-send", "Send", cx)
                .tooltip(if self.coding.newline_on_enter() {
                    "Send (⌘Return)"
                } else {
                    "Send (Return)"
                })
                .on_click(cx.listener(|this, _, window, cx| this.send_code(window, cx)))
        };
        let mut status = thread.usage.clone();
        if let Some(started) = thread.started {
            let time = format!("{}s", started.elapsed().as_secs());
            status = if status.is_empty() {
                time
            } else {
                format!("{time} · {status}")
            };
        }
        let compact = width < 630.;
        let tools = row()
            .gap_1()
            .child(self.code_attachments_menu(thread, cx))
            .when(thread.unsent(), |tools| {
                tools.child(self.code_agent_menu(thread, cx))
            })
            .child(self.code_model_picker(super::settings::Scope::Composer, cx));
        let actions = row()
            .gap_1()
            .justify_end()
            .when(thread.activity == Activity::Working, |r| {
                r.child(
                    button("code-queue", "Queue")
                        .tooltip("Send after this turn")
                        .disabled(empty)
                        .on_click(
                            cx.listener(|app, _, window, cx| app.code_followup(false, window, cx)),
                        ),
                )
                .child(
                    button("code-steer", "Steer")
                        .tooltip("Send a correction now (⌘Return)")
                        .disabled(empty || thread.steering.is_some())
                        .on_click(
                            cx.listener(|app, _, window, cx| app.code_followup(true, window, cx)),
                        ),
                )
            })
            .child(action);
        let footer = row()
            .gap_1()
            .flex_wrap()
            .child(tools)
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .justify_end()
                    .when(!status.is_empty() && (!compact || !thread.busy()), |info| {
                        info.child(caption(status).truncate().px_2())
                    }),
            )
            .child(actions);
        column()
            .flex_none()
            .gap_1()
            .on_drop(cx.listener(Self::drop_code_paths))
            .on_drop(cx.listener(Self::drop_code_document))
            .key_context("CastleTextInput")
            .debug_selector(|| "code-composer".into())
            .capture_action(cx.listener(|app, _: &input::MoveUp, window, cx| {
                if app.move_suggestion(-1, cx) {
                    cx.stop_propagation();
                } else {
                    app.recall_code(true, window, cx);
                }
            }))
            .capture_action(cx.listener(|app, _: &input::MoveDown, window, cx| {
                if app.move_suggestion(1, cx) {
                    cx.stop_propagation();
                } else {
                    app.recall_code(false, window, cx);
                }
            }))
            .capture_action(cx.listener(|app, action: &Enter, window, cx| {
                if !action.secondary && !action.shift && app.accept_suggestion(None, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|app, _: &input::IndentInline, window, cx| {
                if app.accept_suggestion(None, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|app, _: &input::Paste, _, cx| {
                if app.paste_code_image(cx) {
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, action: &Enter, window, cx| {
                cx.stop_propagation();
                if action.secondary && this.coding.current().busy() {
                    this.code_followup(true, window, cx);
                } else {
                    this.send_code(window, cx);
                }
            }))
            .p_3()
            .rounded(px(14.))
            .border_1()
            .border_color(rgb(if focused { ACCENT } else { LINE }))
            .bg(rgb(PANEL))
            .child(self.code_extras(thread, cx))
            .child(
                Textarea::new(&thread.draft)
                    .aria_label(format!("Message {}", thread.agent.name()))
                    .accessibility_id("code-draft")
                    .appearance(false)
                    .bordered(false)
                    .w_full()
                    .text_sm()
                    .line_height(px(22.)),
            )
            .child(footer)
    }

    fn code_attachments_menu(&self, t: &Thread, cx: &Context<Self>) -> impl IntoElement {
        let app = cx.weak_entity();
        let key = t.key();
        icon_button("code-attach", "plus", "Attach files or context", false)
            .dropdown_menu_with_anchor(gpui::Anchor::BottomLeft, move |menu, _, cx| {
                let Some(view) = app.upgrade() else {
                    return menu;
                };
                let menu = menu
                    .min_w(px(195.))
                    .item(thread_item(
                        &app,
                        key,
                        "Files or images…",
                        |app, window, cx| {
                            app.pick_code_paths(false, window, cx);
                        },
                    ))
                    .item(thread_item(
                        &app,
                        key,
                        "Project folder…",
                        |app, window, cx| {
                            app.pick_code_paths(true, window, cx);
                        },
                    ))
                    .item(thread_item(&app, key, "Paste image", |app, _, cx| {
                        if !app.paste_code_image(cx) {
                            app.coding.current_mut().notice = Some("Copy an image first.".into());
                            cx.notify();
                        }
                    }));
                let coding = &view.read(cx).coding;
                if coding
                    .current()
                    .folder
                    .as_ref()
                    .is_some_and(|f| coding.project_context(f.path()).is_some())
                {
                    menu.separator().item(thread_item(
                        &app,
                        key,
                        "Insert project context",
                        CastleApp::insert_code_context,
                    ))
                } else {
                    menu
                }
            })
    }

    pub(super) fn code_stop(&self, thread: &Thread, cx: &Context<Self>) -> Button {
        let key = thread.key();
        button("code-stop", "Stop")
            .child(icon("square", 12, DANGER))
            .disabled(thread.activity == Activity::Stopping)
            .on_click(cx.listener(move |app, _, window, cx| app.stop_code(key, window, cx)))
    }

    fn code_approval(&self, thread: &Thread, approval: &Approval, cx: &mut Context<Self>) -> Div {
        let key = thread.key();
        let request = approval.request;
        let decide = |allow| {
            cx.listener(move |this, _, _, _| {
                if this.coding.current().key() == key
                    && this
                        .coding
                        .current()
                        .approvals
                        .front()
                        .is_some_and(|a| a.request == request)
                {
                    this.coding.send(Action::Decide {
                        key,
                        request,
                        allow,
                    });
                }
            })
        };
        column()
            .min_h_0()
            .flex_1()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL))
            .child(
                row().child(icon("warning-sign", 15, WAITING)).child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(approval.title),
                ),
            )
            .child(caption(
                "This may allow access outside the workspace sandbox.",
            ))
            .child(
                div()
                    .id(("code-approval", request))
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .child(code(&approval.detail, approval.diff)),
            )
            .child(
                row()
                    .child(self.code_stop(thread, cx))
                    .child(div().flex_1())
                    .child(button("code-decline", "Decline").on_click(decide(false)))
                    .child(primary_action("code-allow", "Allow once", cx).on_click(decide(true))),
            )
    }
}

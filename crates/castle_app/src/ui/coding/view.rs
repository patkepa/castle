use gpui::{Context, Div, Focusable, FontWeight, SharedString, Window, div, prelude::*, px, rgb};
use gpui_kit::component::{
    Disableable,
    button::Button,
    input::{Enter, Textarea},
};

use super::{Action, Activity, Approval, CastleApp, Connection, Thread, transcript::code};
use crate::{
    theme::*,
    ui::{
        controls::{button, icon_button, primary_action, toolbar_button},
        icons::icon,
        sidebar::sidebar_label,
    },
};

fn caption(text: impl Into<SharedString>) -> Div {
    div().text_xs().text_color(rgb(MUTED)).child(text.into())
}

fn row() -> Div {
    div().flex().min_w_0().items_center().gap_2()
}

fn column() -> Div {
    div().flex().flex_col().min_w_0().gap_2()
}

impl CastleApp {
    pub(in crate::ui) fn code_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let coding = &self.coding;
        let mut list = column().gap_0().child(sidebar_label("Threads"));
        for (index, thread) in coding.threads.iter().enumerate().rev() {
            let folder = thread.folder_name().unwrap_or_default();
            let (status, color) = if !thread.approvals.is_empty() {
                ("Approve", WAITING)
            } else if thread.busy() {
                ("Working", ACCENT_HOVER)
            } else {
                ("", MUTED)
            };
            let label = thread.title();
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
                    .when(!folder.is_empty(), |r| {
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
        if let Some(folder) = &coding.current().folder
            && let Some(recent) = coding.recent.get(folder.path())
            && matches!(coding.connection, Connection::Ready(_))
        {
            let mut rows = recent
                .iter()
                .filter(|r| !coding.threads.iter().any(|t| t.id.as_ref() == Some(&r.id)))
                .peekable();
            if rows.peek().is_some() {
                list = list.child(
                    sidebar_label(format!(
                        "Recent in {}",
                        coding.current().folder_name().unwrap_or_default()
                    ))
                    .truncate(),
                );
            }
            for (index, thread) in rows.enumerate() {
                let id = thread.id.clone();
                list = list.child(
                    self.sidebar_row(("code-recent", index), None, thread.title.clone(), false)
                        .debug_selector(move || format!("code-recent-{index}"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.resume_thread(&id, window, cx)
                        })),
                );
            }
        }
        list
    }

    pub(in crate::ui) fn render_code(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let coding = &self.coding;
        let thread = coding.current();
        let compact = self.page_width(window) < 580.;
        let empty = thread.turns.is_empty();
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
                    .tooltip(folder.path().display().to_string())
                    .disabled(!empty || thread.busy() || thread.id.is_some())
                    .child(icon("folder-open", 15, MUTED))
                    .child(
                        div()
                            .max_w(px(if compact { 118. } else { 220. }))
                            .truncate()
                            .text_sm()
                            .child(thread.folder_name().unwrap_or_default()),
                    )
                    .when(empty && thread.id.is_none(), |b| {
                        b.child(icon("chevron-down", 12, MUTED))
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.choose_code_folder(false, window, cx)
                    })),
            );
        }
        header = header
            .child(caption(thread.title()).truncate().min_w_0().flex_1())
            .when(
                !thread.busy()
                    && thread.draft.read(cx).value().is_empty()
                    && (!empty || coding.threads.len() > 1),
                |bar| {
                    bar.child(
                        icon_button("code-close", "small-cross", "Close thread", false).on_click(
                            cx.listener(|this, _, window, cx| this.close_thread(window, cx)),
                        ),
                    )
                },
            )
            .when(
                thread.folder.is_some() && matches!(coding.connection, Connection::Ready(_)),
                |bar| {
                    bar.child(
                        icon_button("code-new", "plus", "New thread", false).on_click(
                            cx.listener(|this, _, window, cx| this.new_thread(window, cx)),
                        ),
                    )
                },
            );

        let mut body = column()
            .size_full()
            .max_w(px(848.))
            .gap_3()
            .px(self.metrics().reader_inset_x)
            .py_4();
        if let Some(message) = coding.notice.as_ref().or(thread.notice.as_ref()) {
            body = body.child(caption(message.clone()).text_color(rgb(WAITING)));
        }
        if !matches!(coding.connection, Connection::Ready(_)) || thread.folder.is_none() {
            body = body.child(self.code_setup(cx));
        } else if thread.activity == Activity::Resuming {
            body = body.child(caption("Opening thread…"));
        } else {
            if empty {
                body = body
                    .justify_center()
                    .child(self.code_title("What should we build?"));
            } else {
                body = body.child(self.code_transcript(thread, cx));
            }
            if let Some(approval) = thread.approvals.front() {
                body = body.child(self.code_approval(thread, approval, cx));
            } else {
                body = body.child(self.code_composer(thread, window, cx));
            }
            if empty {
                body = body.child(caption("Codex can read project files, make edits and run commands. Only open projects you trust."));
            }
        }
        column()
            .size_full()
            .gap_0()
            .debug_selector(|| "code-page".into())
            .child(header)
            .child(
                div()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .justify_center()
                    .child(body),
            )
    }

    fn code_title(&self, title: &'static str) -> Div {
        div()
            .text_size(self.metrics().library_heading)
            .font_weight(FontWeight::SEMIBOLD)
            .child(title)
    }

    fn code_setup(&self, cx: &mut Context<Self>) -> Div {
        let setup = column().flex_1().justify_center().gap_3();
        let retry = |label| {
            button("code-retry", label)
                .on_click(cx.listener(|this, _, _, cx| this.connect_code(cx)))
        };
        match self.coding.connection {
            Connection::Checking => setup.child(caption("Connecting to Codex…")),
            Connection::Missing => {
                let guide = primary_action("code-install", "Installation guide", cx).on_click(
                    cx.listener(|_, _, _, cx| {
                        cx.open_url("https://developers.openai.com/codex/cli/");
                    }),
                );
                setup
                    .child(self.code_title("Install Codex CLI"))
                    .child(caption(
                        "Castle uses the Codex CLI on this computer. Install it, then try again.",
                    ))
                    .child(row().child(guide).child(retry("Try again")))
            }
            Connection::Failed => setup
                .child(self.code_title("Codex disconnected"))
                .child(row().child(retry("Reconnect"))),
            Connection::SignedOut => {
                let login = primary_action("code-sign-in", "Sign in with ChatGPT", cx).on_click(
                    cx.listener(|this, _, _, cx| {
                        if this.coding.send(Action::SignIn) {
                            this.coding.notice = None;
                            this.coding.connection = Connection::SigningIn;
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
            Connection::SigningIn => setup
                .child(caption("Finish signing in in your browser."))
                .child(row().child(retry("Cancel"))),
            Connection::Ready(_) => {
                let choose = primary_action("code-folder", "Choose folder", cx).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.choose_code_folder(false, window, cx);
                    }),
                );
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
                    .child(caption(
                        "Choose a local folder to start a thread or pick up where you left off.",
                    ))
                    .child(actions)
            }
        }
    }

    fn code_composer(&self, thread: &Thread, window: &Window, cx: &mut Context<Self>) -> Div {
        let focused = thread.draft.focus_handle(cx).is_focused(window);
        let mut status = "Codex · ChatGPT".to_owned();
        if let Connection::Ready(plan) = &self.coding.connection
            && !plan.is_empty()
            && plan != "unknown"
        {
            let mut letters = plan.chars();
            status.push(' ');
            status.extend(letters.next().unwrap().to_uppercase());
            status.push_str(letters.as_str());
        }
        if !thread.model.is_empty() {
            status.push_str(&format!(" · {}", thread.model));
        }
        let action = if thread.busy() {
            self.code_stop(thread, cx)
        } else {
            primary_action("code-send", "Send", cx)
                .disabled(thread.draft.read(cx).value().trim().is_empty() || self.chooser_open)
                .on_click(cx.listener(|this, _, window, cx| this.send_code(window, cx)))
        };
        column()
            .flex_none()
            .key_context("CastleTextInput")
            .debug_selector(|| "code-composer".into())
            .on_action(cx.listener(|this, _: &Enter, window, cx| {
                cx.stop_propagation();
                this.send_code(window, cx);
            }))
            .p_3()
            .rounded(px(14.))
            .border_1()
            .border_color(rgb(if focused { ACCENT } else { LINE }))
            .bg(rgb(PANEL))
            .child(
                Textarea::new(&thread.draft)
                    .aria_label("Message Codex")
                    .accessibility_id("code-draft")
                    .appearance(false)
                    .bordered(false)
                    .w_full()
                    .text_sm()
                    .line_height(px(22.)),
            )
            .child(
                row()
                    .child(caption(status).min_w_0().truncate().flex_1())
                    .child(action),
            )
    }

    fn code_stop(&self, thread: &Thread, cx: &Context<Self>) -> Button {
        let key = thread.key();
        button("code-stop", "Stop")
            .child(icon("square", 12, DANGER))
            .disabled(thread.activity == Activity::Stopping)
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.coding.current().key() == key && this.coding.send(Action::Stop(key)) {
                    this.coding.current_mut().activity = Activity::Stopping;
                    this.coding.current_mut().approvals.clear();
                    cx.notify();
                }
            }))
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

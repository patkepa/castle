use castle_runtime::development::{MAX_TOOL_BYTES, Proposal};
use gpui::{Context, Div, Focusable, FontWeight, SharedString, Window, div, prelude::*, px, rgb};
use gpui_kit::component::{
    Disableable,
    button::Button,
    input::{Enter, Textarea},
};

use super::{CastleApp, ChatProviderKind, Connection, Request, Role, Thread, Workspace};
use crate::{
    theme::*,
    ui::{
        controls::{button, icon_button, primary_action, toolbar_button, view_switcher},
        icons::icon,
        sidebar::{sidebar_label, sidebar_message},
    },
};

pub(super) fn glyph(role: Role) -> &'static str {
    match role {
        Role::Engineer => "edit",
        Role::Reviewer => "search",
        Role::Planner => "diagram-tree",
    }
}

fn intro(role: Role) -> (&'static str, &'static str, [&'static str; 2]) {
    match role {
        Role::Engineer => (
            "What should we build?",
            if Workspace::WRITABLE {
                "Choose a source folder to review edits and run checks, or start with a question."
            } else {
                "Discuss code and get implementation help. Folder access is read-only on this device."
            },
            [
                "Show me how this project works",
                "Find a missing test and write it",
            ],
        ),
        Role::Reviewer => (
            "What should I review?",
            "Look for regressions and missing tests. The reviewer can read files in the folder you choose.",
            [
                "Review the error handling",
                "Look for gaps in test coverage",
            ],
        ),
        Role::Planner => (
            "What should we plan?",
            "Trace the code and break a change into steps. The planner can read files in the folder you choose.",
            ["Map out the main dependencies", "Plan a small refactor"],
        ),
    }
}

fn caption(text: impl Into<SharedString>) -> Div {
    div().text_xs().text_color(rgb(MUTED)).child(text.into())
}

fn row() -> Div {
    div().flex().items_center().gap_2()
}

fn column() -> Div {
    div().flex().flex_col().min_w_0().gap_2()
}

impl CastleApp {
    pub(in crate::ui) fn agents_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let agents = &self.ai_chat.agents;
        let current = agents.current();
        column()
            .gap_0()
            .child(sidebar_label("Agents"))
            .children(Role::ALL.into_iter().enumerate().map(|(index, role)| {
                let active = current.role == role;
                self.sidebar_row(
                    ("agent-role", index),
                    Some(
                        icon(glyph(role), 16, if active { ACCENT_HOVER } else { MUTED })
                            .into_any_element(),
                    ),
                    role.label(),
                    false,
                )
                .debug_selector(move || format!("agent-role-{index}"))
                .when(active, |row| {
                    row.text_color(rgb(TEXT)).font_weight(FontWeight::SEMIBOLD)
                })
                .on_click(
                    cx.listener(move |this, _, window, cx| this.choose_role(role, window, cx)),
                )
            }))
            .child(sidebar_label("Threads").child(self.new_thread_button("agents-sidebar-new", cx)))
            .children(
                agents
                    .threads
                    .iter()
                    .enumerate()
                    .rev()
                    .map(|(index, thread)| {
                        let selected = index == agents.selected;
                        let (status, color) = if thread.approval.is_some() {
                            ("Needs approval", WAITING)
                        } else if thread.active.is_some() {
                            ("Working", ACCENT_HOVER)
                        } else if thread.review.is_some() {
                            ("Draft", MUTED)
                        } else if thread.turns.last().is_some_and(|t| t.error.is_some()) {
                            ("Stopped", MUTED)
                        } else {
                            ("", MUTED)
                        };
                        let label = thread.title();
                        let mut detail = thread.role.label().to_owned();
                        if let Some(folder) = thread.folder() {
                            detail.push_str(&format!(" · {folder}"));
                        }
                        div()
                            .id(("agent-thread", index))
                            .role(gpui::Role::Button)
                            .aria_label(format!("{label} · {detail} {status}"))
                            .debug_selector(move || format!("agent-thread-{index}"))
                            .tab_index(0)
                            .when(selected, |row| {
                                row.bg(rgb(ACTIVE))
                                    .track_focus(&self.focus_regions.sidebar_selected)
                                    .anchor_scroll(Some(
                                        self.focus_regions.sidebar_selected_anchor.clone(),
                                    ))
                            })
                            .cursor_pointer()
                            .rounded_md()
                            .px_2()
                            .py_2()
                            .hover(|row| row.bg(rgb(HOVER)))
                            .focus(|row| row.bg(rgb(LINE)))
                            .child(div().truncate().text_size(px(13.)).child(label))
                            .child(
                                row()
                                    .mt_1()
                                    .child(caption(detail).truncate().flex_1().min_w_0())
                                    .when(!status.is_empty(), |row| {
                                        row.child(caption(status).text_color(rgb(color)))
                                    }),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select_thread(index, window, cx)
                            }))
                    }),
            )
            .child(
                sidebar_message(
                    "Threads stay in memory until you switch libraries or close Castle.",
                )
                .mt_3(),
            )
    }

    fn new_thread_button(&self, id: &'static str, cx: &mut Context<Self>) -> Button {
        icon_button(id, "plus", "New thread", false).on_click(cx.listener(|this, _, window, cx| {
            this.new_thread(this.ai_chat.agents.current().role, window, cx);
        }))
    }

    pub(in crate::ui) fn render_agents(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let agents = &self.ai_chat.agents;
        let thread = agents.current();
        let width = self.page_width(window);
        let compact = width < 580.;
        let height = f32::from(window.viewport_size().height);
        let phone = self.on_phone();
        let header = row()
            .w_full()
            .h(px(46.))
            .px_3()
            .flex_none()
            .border_b_1()
            .border_color(rgb(LINE_SOFT))
            .when(phone, |header| {
                header.child(
                    icon_button("agents-threads", "list", "Show threads", agents.show_list)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.ai_chat.agents.show_list = !this.ai_chat.agents.show_list;
                            this.focus_shell(window, cx);
                            cx.notify();
                        })),
                )
            })
            .when(!compact, |bar| {
                bar.child(self.render_route_history_buttons(cx))
            })
            .child(icon(glyph(thread.role), 16, ACCENT_HOVER))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(thread.role.label()),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_sm()
                    .text_color(rgb(MUTED))
                    .child(thread.title()),
            )
            .when(
                !compact && self.ai_chat.account.provider().is_some(),
                |bar| {
                    bar.child(
                        caption(self.ai_chat.account.status())
                            .max_w(px(280.))
                            .truncate(),
                    )
                },
            )
            .child(
                icon_button("agents-settings", "cog", "AI settings", false)
                    .on_click(cx.listener(|this, _, window, cx| this.agent_settings(window, cx))),
            )
            .when(thread.active.is_none(), |bar| {
                bar.child(
                    icon_button("agents-remove", "trash", "Remove thread", false).on_click(
                        cx.listener(|this, _, _, cx| {
                            let thread = this.ai_chat.agents.current_mut();
                            thread.review = None;
                            thread.removing = !thread.removing;
                            cx.notify();
                        }),
                    ),
                )
            })
            .child(self.new_thread_button("agents-new", cx));
        let page = column()
            .debug_selector(|| "agents-page".into())
            .size_full()
            .gap_0()
            .child(header);
        if phone && agents.show_list {
            return page.child(
                div()
                    .id("agents-list")
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .p_3()
                    .child(self.agents_sidebar(cx)),
            );
        }
        let empty = thread.turns.is_empty();
        let mut main = column()
            .h_full()
            .min_h_0()
            .flex_1()
            .w_full()
            .max_w(px(828.))
            .px(self.metrics().reader_inset_x)
            .py_3()
            .gap_3();
        if thread.removing {
            main = main.child(self.agent_remove_prompt(cx));
        } else if let Some((request, choice)) = &thread.review {
            main = main.child(self.agent_review(request, choice, cx));
        } else if let Some(approval) = &thread.approval {
            main = main.child(self.agent_approval(&approval.proposal, cx));
        } else if empty {
            let (title, description, prompts) = intro(thread.role);
            let selected = Role::ALL
                .iter()
                .position(|r| *r == thread.role)
                .unwrap_or(0);
            let switcher = view_switcher(
                "agent-selection",
                selected,
                Role::ALL.into_iter().enumerate().map(|(index, role)| {
                    toolbar_button(("agents-choice", index))
                        .debug_selector(move || format!("agents-choice-{index}"))
                        .when(!compact, |button| {
                            button.child(icon(glyph(role), 16, MUTED))
                        })
                        .label(role.label())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.choose_role(role, window, cx)
                        }))
                }),
            );
            main = main.child(
                div()
                    .id("agent-welcome")
                    .size_full()
                    .overflow_y_scroll()
                    .child(
                        column()
                            .min_h_full()
                            .justify_center()
                            .gap_4()
                            .child(switcher)
                            .when(height > 460., |panel| {
                                panel.child(
                                    column()
                                        .child(
                                            div()
                                                .text_size(self.metrics().library_heading)
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(title),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .text_color(rgb(MUTED))
                                                .child(description),
                                        ),
                                )
                            })
                            .child(self.agent_composer(thread, window, cx))
                            .when(
                                height > 540. && thread.draft.read(cx).value().is_empty(),
                                |panel| {
                                    panel.child(row().flex_wrap().children(
                                        prompts.into_iter().enumerate().map(|(index, prompt)| {
                                            toolbar_button(("agents-prompt", index))
                                                .debug_selector(move || {
                                                    format!("agents-prompt-{index}")
                                                })
                                                .child(icon("arrow-top-right", 13, MUTED))
                                                .child(caption(prompt))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.set_agent_prompt(prompt, window, cx)
                                                    },
                                                ))
                                        }),
                                    ))
                                },
                            ),
                    ),
            );
        } else {
            main = main
                .child(self.agent_transcript(thread, cx))
                .child(self.agent_composer(thread, window, cx));
        }
        page.child(
            div()
                .w_full()
                .flex_1()
                .min_h_0()
                .flex()
                .justify_center()
                .child(main),
        )
    }

    fn agent_composer(&self, thread: &Thread, window: &Window, cx: &mut Context<Self>) -> Div {
        let busy = thread.active.is_some();
        let connected = self.ai_chat.account.provider().is_some();
        let focused = thread.draft.focus_handle(cx).is_focused(window);
        let can_pick = thread.turns.is_empty() && Workspace::SUPPORTED;
        let folder = thread.folder();
        let path = thread
            .workspace
            .as_ref()
            .map(|folder| folder.path().display().to_string());
        let tools = row()
            .flex_wrap()
            .justify_between()
            .child(
                row()
                    .min_w_0()
                    .when(can_pick, |row| {
                        row.child(
                            toolbar_button("agents-folder")
                                .debug_selector(|| "agents-folder".into())
                                .tooltip(
                                    path.clone()
                                        .unwrap_or_else(|| "Choose source folder".into()),
                                )
                                .child(icon("folder-open", 15, MUTED))
                                .child(div().max_w(px(142.)).truncate().text_size(px(13.)).child(
                                    folder.clone().unwrap_or_else(|| "Choose folder".into()),
                                ))
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.choose_agent_folder(cx)),
                                ),
                        )
                    })
                    .when(can_pick && folder.is_some(), |row| {
                        row.child(
                            icon_button("agents-detach", "small-cross", "Remove folder", false)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.ai_chat.agents.current_mut().workspace = None;
                                    cx.notify();
                                })),
                        )
                    })
                    .when(!can_pick, |row| {
                        row.child(
                            caption(folder.clone().unwrap_or_else(|| "Chat only".into()))
                                .max_w(px(165.))
                                .truncate(),
                        )
                    })
                    .when(folder.is_some() && self.page_width(window) > 540., |row| {
                        row.child(caption(
                            if thread.role == Role::Engineer && Workspace::WRITABLE {
                                "Ask before changes"
                            } else {
                                "Read only"
                            },
                        ))
                    }),
            )
            .child(if busy {
                self.agent_stop_button(cx)
            } else if !connected {
                primary_action("agents-connect", "Connect AI", cx)
                    .disabled(self.ai_chat.account.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.agent_settings(window, cx)))
            } else {
                primary_action("agents-review", "Review", cx)
                    .disabled(
                        thread.draft.read(cx).value().trim().is_empty()
                            || self.ai_chat.account.busy
                            || self.chooser_open,
                    )
                    .on_click(
                        cx.listener(|this, _, window, cx| this.review_agent_message(window, cx)),
                    )
            });
        column()
            .flex_none()
            .when_some(thread.notice.clone(), |panel, error| {
                panel.child(caption(error).text_color(rgb(WAITING)))
            })
            .child(
                column()
                    .key_context("CastleTextInput")
                    .debug_selector(|| "agent-composer".into())
                    .on_action(cx.listener(|this, _: &Enter, window, cx| {
                        cx.stop_propagation();
                        this.review_agent_message(window, cx);
                    }))
                    .p_2()
                    .rounded(px(14.))
                    .border_1()
                    .border_color(rgb(if focused { ACCENT } else { LINE }))
                    .bg(rgb(PANEL))
                    .child(
                        Textarea::new(&thread.draft)
                            .aria_label("Message agent")
                            .accessibility_id("agents-draft")
                            .appearance(false)
                            .bordered(false)
                            .w_full()
                            .text_sm()
                            .line_height(px(22.)),
                    )
                    .child(tools),
            )
            .when(!connected, |panel| {
                panel.child(caption(if self.ai_chat.account.busy {
                    "Checking AI settings…"
                } else {
                    "Connect ChatGPT or an API key to send a message."
                }))
            })
    }

    fn agent_stop_button(&self, cx: &Context<Self>) -> Button {
        let run = self.ai_chat.agents.current().active.clone();
        button("agents-stop", "Stop")
            .child(icon("square", 12, DANGER))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(thread) = run
                    .as_ref()
                    .and_then(|run| this.ai_chat.agents.running(run))
                {
                    thread.cancel();
                    cx.notify();
                }
            }))
    }

    fn agent_remove_prompt(&self, cx: &mut Context<Self>) -> Div {
        column()
            .pt_4()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Remove this thread?"),
            )
            .child(caption(
                "This clears its messages and draft. Files you edited will stay as they are.",
            ))
            .child(
                row().child(self.back_to_draft(cx)).child(
                    button("agents-delete", "Remove thread").on_click(
                        cx.listener(|this, _, window, cx| this.remove_thread(window, cx)),
                    ),
                ),
            )
    }

    fn back_to_draft(&self, cx: &mut Context<Self>) -> Button {
        button("agents-back", "Back").on_click(cx.listener(|this, _, window, cx| {
            this.dismiss_agent_review(window, cx);
        }))
    }

    fn agent_review(&self, request: &Request, choice: &Connection, cx: &mut Context<Self>) -> Div {
        let billing = match choice.kind() {
            ChatProviderKind::ChatGpt => "Eligible requests use your ChatGPT plan or credits.",
            ChatProviderKind::Anthropic => "Anthropic API charges apply.",
            ChatProviderKind::Rig => "OpenAI API charges apply.",
            ChatProviderKind::Local => unreachable!(),
        };
        let history = match request.history_len() {
            0 => "No previous messages will be sent.".to_owned(),
            1 => "This message and the last completed exchange will be sent.".to_owned(),
            n => format!("This message and the last {n} completed exchanges will be sent."),
        };
        let scope = match &request.workspace {
            Some(folder) => {
                let mode = if request.can_edit() {
                    "Each edit and check needs your approval."
                } else {
                    "Access is read-only."
                };
                format!(
                    "The agent can list, search and read files in this folder. Choose a folder you can share with your provider. Up to {MAX_TOOL_BYTES} bytes of tool results may be shared. {mode}\n\n{}",
                    folder.path().display()
                )
            }
            None => "No folder access.".to_owned(),
        };
        let current = self.ai_chat.account.provider() == Some(choice);
        column()
            .flex_1()
            .min_h_0()
            .py_2()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("Send to {}?", choice.kind().label())),
            )
            .child(
                div()
                    .id("agents-review-details")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        column()
                            .gap_4()
                            .pt_2()
                            .child(
                                div()
                                    .rounded_lg()
                                    .p_3()
                                    .bg(rgb(ACTIVE))
                                    .text_sm()
                                    .child(request.question.clone()),
                            )
                            .child(div().text_sm().child(history))
                            .child(div().text_sm().child(scope))
                            .child(caption("Castle library access and web search are off."))
                            .child(caption(billing))
                            .child(caption(if current {
                                self.ai_chat.account.status()
                            } else {
                                "The connection changed. Go back to review again.".into()
                            })),
                    ),
            )
            .child(
                row().justify_end().child(self.back_to_draft(cx)).child(
                    primary_action("agents-send", "Send message", cx)
                        .disabled(self.ai_chat.account.busy || !current)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.dispatch_agent(window, cx)),
                        ),
                ),
            )
    }

    fn agent_approval(&self, proposal: &Proposal, cx: &mut Context<Self>) -> Div {
        let thread = self.ai_chat.agents.current();
        let folder = thread
            .workspace
            .as_ref()
            .map(|w| w.path().display().to_string())
            .unwrap_or_default();
        let (heading, accept, body) = match proposal {
            Proposal::Edit { path, diff } => (
                "Review edit",
                "Apply edit",
                column()
                    .child(div().font_family(CODE_FONT).text_sm().child(path.clone()))
                    .child(super::transcript::code(diff, true)),
            ),
            Proposal::Check { command } => (
                "Run this check?",
                "Run check",
                column()
                    .gap_3()
                    .child(super::transcript::code(command, false))
                    .child(div().text_sm().child(
                        "Only run checks in a project you trust. Project code runs with your permissions and can access files outside the folder and use the network.",
                    ))
                    .child(caption(format!(
                        "Up to 8 KiB of command output will go to {}.",
                        thread.turns.last().unwrap().provider.label()
                    ))),
            ),
        };
        let respond = |allowed| {
            let run = thread.active.clone();
            let step = thread.turns.last().map(|turn| turn.steps.len());
            cx.listener(move |this, _, _, cx| {
                if let Some(thread) = run
                    .as_ref()
                    .and_then(|run| this.ai_chat.agents.running(run))
                    && thread.turns.last().map(|turn| turn.steps.len()) == step
                    && let Some(approval) = thread.approval.take()
                {
                    approval.respond(allowed);
                    cx.notify();
                }
            })
        };
        column()
            .flex_1()
            .min_h_0()
            .py_2()
            .child(
                row().child(icon("circle", 14, WAITING)).child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(heading),
                ),
            )
            .child(caption(folder))
            .child(
                div()
                    .id("agents-proposal")
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(
                row()
                    .justify_end()
                    .child(self.agent_stop_button(cx))
                    .child(div().flex_1())
                    .child(button("agents-decline", "Decline").on_click(respond(false)))
                    .child(primary_action("agents-allow", accept, cx).on_click(respond(true))),
            )
    }
}

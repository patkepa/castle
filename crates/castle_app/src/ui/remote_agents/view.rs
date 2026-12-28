use super::*;
use crate::ui::{
    brick::{self, Place},
    coding::{patch, transcript},
    controls::{choice_button, primary_action, words},
    phone::TopBar,
};
use castle_runtime::agents::Line;
use gpui::{App, Div};
use gpui_kit::component::{Disableable, Selectable, input::Textarea};

fn caption(text: impl Into<SharedString>) -> Div {
    div().text_sm().text_color(rgb(MUTED)).child(text.into())
}

fn column() -> Div {
    div().flex().flex_col().min_w_0().gap_3()
}

fn row() -> Div {
    div().flex().items_center().min_w_0().gap_2()
}

impl CastleApp {
    fn remote_sky(&self) -> Div {
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(self.brick.keep(false))
    }

    fn remote_button(
        &self,
        id: &'static str,
        label: &'static str,
        danger: bool,
        cx: &App,
    ) -> Button {
        if self.on_phone() {
            return Button::new(id).label(label).when(danger, |b| b.danger());
        }
        choice_button(id, label, true, cx).bg(rgb(RAISED))
    }

    fn tablet_threads(&self, cx: &mut Context<Self>) -> Div {
        let remote = &self.remote_agents;
        let mut list = column().gap(px(brick::GAP));
        let Some(view) = &remote.snapshot else {
            return list;
        };
        if view.access != Access::View && !view.agents.is_empty() {
            list = list.child(
                self.on_stone(
                    choice_button("remote-new", "New thread", true, cx)
                        .debug_selector(|| "remote-new".into())
                        .w_full()
                        .on_click(cx.listener(|app, _, _, cx| app.new_remote_thread(cx))),
                ),
            );
        }
        if view.threads.is_empty() {
            return list.child(caption("No open threads in this folder.").p_3());
        }
        for (index, thread) in view.threads.iter().enumerate() {
            let id = thread.id.clone();
            let selected = matches!(&remote.page, Page::Thread(key) if key == &id);
            let place = Place::Row(SharedString::from(format!("remote-{id}")).into());
            let lit = selected && self.brick.is_on(&place);
            let ink = if lit { brick::SOFT_INK } else { QUIET };
            let name = thread.title.clone();
            let tile = column()
                .id(("remote-thread", index))
                .debug_selector(move || format!("remote-thread-{index}"))
                .relative()
                .gap(px(4.))
                .px(px(12.))
                .py(px(10.))
                .role(gpui::Role::Button)
                .tab_index(0)
                .aria_label(format!("{name}, {}", thread.status))
                .child(
                    self.brick
                        .stone(selected.then_some(place))
                        .base(if selected { brick::SELECTED } else { 0. }),
                )
                .child(
                    words(name)
                        .truncate()
                        .text_color(rgb(if lit { brick::INK } else { TEXT })),
                )
                .child(
                    row()
                        .gap(px(6.))
                        .text_size(px(12.))
                        .text_color(rgb(ink))
                        .child(brick::mark(thread.status == "Working", ink))
                        .child(
                            div()
                                .truncate()
                                .child(format!("{} · {}", thread.agent, thread.status)),
                        ),
                )
                .cursor_pointer()
                .focus_visible(|row| row.shadow(crate::ui::controls::focus_ring()))
                .on_click(
                    cx.listener(move |app, _, _, cx| app.open_remote(Page::Thread(id.clone()), cx)),
                );
            list = list.child(self.lift_row(tile));
        }
        list
    }

    pub(in crate::ui) fn remote_threads(&self, cx: &mut Context<Self>) -> Div {
        let remote = &self.remote_agents;
        let mut list = column().gap_1();
        if self.on_tablet() {
            return self.tablet_threads(cx);
        }
        let Some(view) = &remote.snapshot else {
            return list;
        };
        if view.access != Access::View && !view.agents.is_empty() {
            list = list.child(
                Button::new("remote-new")
                    .label("New thread")
                    .debug_selector(|| "remote-new".into())
                    .h(px(44.))
                    .on_click(cx.listener(|app, _, _, cx| app.new_remote_thread(cx))),
            );
        }
        if view.threads.is_empty() {
            return list.child(caption("No open threads in this folder.").p_3());
        }
        for (index, thread) in view.threads.iter().enumerate() {
            let id = thread.id.clone();
            let selected = matches!(&remote.page, Page::Thread(key) if key == &id);
            let ink = match thread.status.as_str() {
                "Working" => ACCENT_HOVER,
                "Needs input" => WAITING,
                "Failed" => DANGER,
                _ => MUTED,
            };
            list = list.child(
                column()
                    .id(("remote-thread", index))
                    .debug_selector(move || format!("remote-thread-{index}"))
                    .gap_1()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .when(selected, |row| row.bg(rgb(ACTIVE)))
                    .hover(|row| row.bg(rgb(HOVER)))
                    .active(|row| row.bg(rgb(ACTIVE)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.open_remote(Page::Thread(id.clone()), cx)
                    }))
                    .child(div().truncate().child(thread.title.clone()))
                    .child(
                        row()
                            .justify_between()
                            .child(caption(thread.agent.clone()))
                            .child(caption(thread.status.clone()).text_color(rgb(ink))),
                    ),
            );
        }
        list
    }

    pub(in crate::ui) fn render_remote_agents(
        &self,
        beneath: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let remote = &self.remote_agents;
        let list = beneath || !remote.in_thread();
        let tablet = self.on_tablet();
        let mut page = column()
            .size_full()
            .min_h_0()
            .gap_0()
            .when(tablet, |page| page.gap(px(brick::GAP)))
            .bg(rgb(CANVAS))
            .debug_selector(|| "remote-agents".into());
        if self.on_phone() {
            let mut bar = TopBar::new();
            if !list {
                bar = bar.back("Threads", cx.listener(|app, _, _, cx| app.remote_back(cx)));
            }
            page = page.child(bar);
        }
        let Some(view) = &remote.snapshot else {
            let (title, help) = match remote.connection {
                Connection::Unpaired => (
                    "Connect to your Mac",
                    "Pair this device in Sync & devices to use Agents.",
                ),
                Connection::Connecting if remote.command.is_some() => ("Sending…", ""),
                Connection::Connecting => ("Connecting to your Mac…", ""),
                Connection::NoAccess => (
                    "Allow access on your Mac",
                    "Choose a project in Agents. Open Sync & devices on the Mac, select this device and grant access under Remote Agents.",
                ),
                Connection::Unavailable => (
                    "Agents unavailable",
                    "Open the latest Castle desktop app on the hosting Mac and enable Agents for this device.",
                ),
                Connection::Offline => (
                    "Mac offline",
                    "Keep Castle open and the Mac awake. Trying to reconnect…",
                ),
                Connection::Live => ("Opening thread…", ""),
            };
            let mut content = column()
                .when(tablet, |panel| {
                    panel.relative().child(self.brick.stone(None)).p(px(12.))
                })
                .p_4()
                .child(
                    div()
                        .text_xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(caption(help));
            if remote.connection != Connection::Connecting {
                content = content.child(
                    Button::new("remote-sync")
                        .label("Sync & devices")
                        .h(px(44.))
                        .on_click(cx.listener(|app, _, _, cx| app.show_cloud(cx))),
                );
            }
            return page
                .child(content)
                .when(tablet, |page| page.child(self.remote_sky()));
        };
        let access = match view.access {
            Access::View => "View only",
            Access::Control => "Control",
            Access::Approve => "Control + approve",
        };
        let name = match &remote.page {
            Page::New(_) if !list => "New thread",
            Page::Thread(id) if !list => view
                .threads
                .iter()
                .find(|t| &t.id == id)
                .map_or("Thread", |t| t.title.as_str()),
            _ => "Agents",
        };
        let mut header = row()
            .px_4()
            .py_2()
            .flex_none()
            .when(!tablet, |bar| bar.border_b_1().border_color(rgb(LINE_SOFT)))
            .when(tablet, |bar| {
                bar.relative()
                    .flex_wrap()
                    .gap(px(brick::GAP))
                    .p_0()
                    .child(self.brick.stone(None))
            });
        if !self.on_phone() && !list {
            header = header.child(
                icon_button("remote-back", "chevron-left", "Threads", false)
                    .on_click(cx.listener(|app, _, _, cx| app.remote_back(cx))),
            );
        }
        let description = format!("{} · Mac · {access}", view.folder);
        header = header.child(
            column()
                .gap_1()
                .flex_1()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name.to_owned()),
                )
                .child(caption(description).truncate())
                .when(tablet, |label| label.min_w(px(124.)).px(px(12.)).py(px(8.))),
        );
        if !list && let Some(t) = remote.selected() {
            if t.has_changes {
                header = header.child(
                    self.remote_button(
                        "remote-changes",
                        if remote.changes { "Chat" } else { "Changes" },
                        false,
                        cx,
                    )
                    .h(px(44.))
                    .debug_selector(|| "remote-changes".into())
                    .on_click(cx.listener(|app, _, _, cx| {
                        let remote = &mut app.remote_agents;
                        remote.changes = !remote.changes;
                        remote.watch = None;
                        remote.scroll = ScrollHandle::new();
                        if !remote.changes {
                            remote.scroll.scroll_to_bottom();
                        }
                        cx.notify();
                    })),
                );
            }
            if t.can_stop && view.access != Access::View {
                let action = Action::Stop {
                    thread: t.id.clone(),
                    turn: t.turn.clone(),
                };
                header = header.child(
                    self.remote_button("remote-stop", "Stop", true, cx)
                        .h(px(44.))
                        .debug_selector(|| "remote-stop".into())
                        .disabled(remote.command.is_some())
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.remote_action(action.clone(), None, cx)
                        })),
                );
            }
        }
        page = page.child(header);
        if let Some(notice) = &remote.notice {
            page = page.child(
                caption(notice.clone())
                    .px_4()
                    .py_2()
                    .text_color(rgb(WAITING)),
            );
        }
        if list {
            if !self.on_phone() && self.sidebar_visible() {
                return page.child(
                    column()
                        .p_4()
                        .child(caption("Choose a thread in the sidebar."))
                        .child(self.remote_sky())
                        .flex_1()
                        .when(view.agents.is_empty(), |body| {
                            body.child(caption("Sign in to an agent on your Mac."))
                        }),
                );
            }
            return page.child(
                div()
                    .id("remote-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_3()
                    .child(self.remote_threads(cx)),
            );
        }
        if let Page::New(agent) = &remote.page {
            let mut choices = row().flex_wrap().when(tablet, |r| r.gap(px(brick::GAP)));
            for (index, name) in view.agents.iter().enumerate() {
                let name = name.clone();
                let selected = &name == agent;
                let button = if tablet {
                    choice_button(("remote-agent", index), name.clone(), selected, cx)
                } else {
                    Button::new(("remote-agent", index))
                        .h(px(44.))
                        .label(name.clone())
                }
                .selected(&name == agent)
                .on_click(
                    cx.listener(move |app, _, _, cx| app.open_remote(Page::New(name.clone()), cx)),
                );
                choices = if tablet {
                    choices.child(self.on_choice(button, selected))
                } else {
                    choices.child(button)
                };
            }
            page = page.child(
                column()
                    .flex_1()
                    .min_h_0()
                    .p_4()
                    .child(choices)
                    .child(caption(
                        "Your message runs on the Mac with the selected agent’s permissions.",
                    ))
                    .when(tablet, |body| body.child(self.remote_sky())),
            );
            return self.remote_composer(page, view.agents.contains(agent), false, window, cx);
        }
        let Some(t) = remote.selected() else {
            return page.child(caption("Opening thread…").p_4());
        };
        let mut content = column().p_4();
        let changes = remote.changes && t.has_changes;
        if changes && t.diff.is_empty() {
            return page.child(caption("Loading changes…").p_4());
        }
        if changes {
            content = content
                .child(caption("Latest turn · Read only"))
                .child(patch::view("remote-diff", &t.diff, false));
        } else {
            if t.truncated {
                content = content.child(caption("See the full history on your Mac."));
            }
            for message in &t.messages {
                content = content.child(match message {
                    Line::User(text) => transcript::prompt(text.clone()),
                    Line::Agent(text) => div().text_base().line_height(px(24.)).child(text.clone()),
                    Line::Step(text) if tablet => self
                        .brick
                        .slab()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(14.))
                        .py(px(10.))
                        .child(brick::mark(false, MUTED))
                        .child(words(text.clone()).text_color(rgb(QUIET))),
                    Line::Step(text) => caption(text.clone()),
                    Line::Error(text) => caption(text.clone()).text_color(rgb(DANGER)),
                });
            }
            if let Some(info) = view.threads.iter().find(|info| info.id == t.id) {
                let status = caption(format!("{} · {}", info.agent, info.status));
                content = if tablet {
                    content.child(
                        row()
                            .child(brick::mark(info.status == "Working", QUIET))
                            .child(status),
                    )
                } else {
                    content.child(status)
                };
            }
            if let Some(pending) = &t.pending {
                content = content.child(self.remote_request(t, pending, view.access, cx));
            }
        }
        page = page.child(
            div()
                .id("remote-messages")
                .min_h_0()
                .flex_1()
                .overflow_y_scroll()
                .track_scroll(&remote.scroll)
                .child(content),
        );
        if !changes && view.access != Access::View {
            match &t.pending {
                Some(Pending::Question { .. }) => {
                    return self.remote_composer(page, true, true, window, cx);
                }
                None => return self.remote_composer(page, t.can_send, false, window, cx),
                _ => {}
            }
        }
        page
    }

    fn remote_request(
        &self,
        t: &Conversation,
        pending: &Pending,
        access: Access,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut body = column()
            .when(self.on_tablet(), |body| {
                body.relative()
                    .child(self.brick.stone(None).base(12.))
                    .gap(px(10.))
            })
            .when(self.on_phone(), |body| {
                body.rounded_lg()
                    .border_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(PANEL))
            })
            .p_3();
        let busy = self.remote_agents.command.is_some();
        match pending {
            Pending::OnMac => body.child("Review this request on the Mac."),
            Pending::Approval {
                request,
                title,
                detail,
            } => {
                body = body
                    .child(div().text_color(rgb(WAITING)).child(title.clone()))
                    .child(caption(
                        "Allowing this can give the agent access outside its workspace.",
                    ))
                    .child(transcript::code(detail));
                if access != Access::Approve {
                    return body.child(caption("Waiting for approval on the Mac."));
                }
                let mut buttons = row().flex_wrap().justify_end();
                for (id, label, allow) in [
                    ("remote-deny", "Decline", false),
                    ("remote-allow", "Allow once", true),
                ] {
                    let action = Action::Decide {
                        thread: t.id.clone(),
                        turn: t.turn.clone(),
                        request: *request,
                        allow,
                    };
                    buttons = buttons.child(
                        self.remote_button(id, label, false, cx)
                            .h(px(44.))
                            .debug_selector(move || id.into())
                            .disabled(busy)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.remote_action(action.clone(), None, cx)
                            })),
                    );
                }
                body.child(buttons)
            }
            Pending::Question {
                request,
                index,
                text,
                options,
            } => {
                body = body.child(text.clone());
                for (i, (name, description)) in options.iter().enumerate() {
                    let action = Action::Answer {
                        thread: t.id.clone(),
                        turn: t.turn.clone(),
                        request: *request,
                        index: *index,
                        text: name.clone(),
                    };
                    body = body.child(
                        column()
                            .gap_1()
                            .child(
                                Button::new(("remote-option", i))
                                    .label(name.clone())
                                    .h(px(44.))
                                    .disabled(busy || access == Access::View)
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        app.remote_action(action.clone(), None, cx)
                                    })),
                            )
                            .child(caption(description.clone())),
                    );
                }
                body
            }
        }
    }

    fn remote_composer(
        &self,
        page: Div,
        ready: bool,
        answer: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let remote = &self.remote_agents;
        let Some(input) = remote.draft_key().and_then(|key| remote.drafts.get(&key)) else {
            return page;
        };
        let disabled =
            !ready || remote.command.is_some() || input.read(cx).value().trim().is_empty();
        if self.on_tablet() {
            let field = Textarea::new(input)
                .aria_label(if answer {
                    "Answer the agent"
                } else {
                    "Message the agent"
                })
                .accessibility_id("remote-draft")
                .appearance(false)
                .bordered(false)
                .w_full()
                .text_size(px(15.))
                .line_height(px(22.));
            let composer = self
                .brick
                .slab()
                .flex_1()
                .min_w_0()
                .p(px(12.))
                .child(field)
                .children(self.brick.cursor(input, 19., window, cx));
            let send = choice_button(
                "remote-send",
                if answer { "Answer" } else { "Send" },
                !disabled,
                cx,
            )
            .debug_selector(|| "remote-send".into())
            .disabled(disabled)
            .on_click(cx.listener(|app, _, _, cx| app.submit_remote(cx)));
            return page.child(
                row()
                    .flex_none()
                    .items_end()
                    .gap(px(brick::GAP))
                    .child(composer)
                    .child(self.on_choice(send, !disabled)),
            );
        }
        page.child(
            row()
                .flex_none()
                .items_end()
                .p_3()
                .border_t_1()
                .border_color(rgb(LINE_SOFT))
                .child(
                    div().min_w_0().flex_1().child(
                        Textarea::new(input)
                            .aria_label(if answer {
                                "Answer the agent"
                            } else {
                                "Message the agent"
                            })
                            .accessibility_id("remote-draft")
                            .w_full()
                            .text_base(),
                    ),
                )
                .child(
                    primary_action("remote-send", if answer { "Answer" } else { "Send" }, cx)
                        .h(px(44.))
                        .disabled(disabled)
                        .on_click(cx.listener(|app, _, _, cx| app.submit_remote(cx))),
                ),
        )
    }
}

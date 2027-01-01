use super::*;
use crate::ui::{
    brick,
    coding::{
        composer::{main_tool, tool},
        patch,
        settings::choice_label,
        transcript,
        view::{agent_icon, caption, chat_text, column, row},
    },
    controls::{stone_button, words},
};
use castle_runtime::{
    agents::{Chat, Queued},
    coding::Agent,
};
use gpui::{Anchor, relative};
use gpui_kit::component::{
    Disableable,
    input::{Enter, Textarea},
    menu::DropdownMenu,
};

impl CastleApp {
    pub(super) fn remote_composer(
        &self,
        ready: bool,
        running: bool,
        place: (f32, bool),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let r = &self.remote_agents;
        let key = r.draft_key()?;
        let input = r.drafts.get(&key)?;
        let text = input.read(cx).value();
        let blank = text.trim().is_empty() && r.review().is_none_or(|r| r.is_empty(cx));
        let items = r.contexts.get(&key).map(Vec::as_slice).unwrap_or_default();
        let chat = r.selected().and_then(|t| t.chat.as_ref());
        let disabled = r.busy() || blank;
        let size = self.metrics().message_action;
        let mut actions = row().gap_0().flex_none().ml_auto();
        if let Some(t) = r.selected().filter(|_| running) {
            if let Some(chat) = chat {
                let queue = tool("remote-queue")
                    .debug_selector(|| "remote-queue".into())
                    .h(size)
                    .label("Queue")
                    .accessibility_label("Queue for later")
                    .disabled(disabled || !chat.can_queue)
                    .on_click(cx.listener(|app, _, _, cx| app.submit_remote(false, cx)));
                let steer = tool("remote-steer")
                    .debug_selector(|| "remote-steer".into())
                    .h(size)
                    .label("Steer")
                    .accessibility_label("Steer now")
                    .disabled(disabled || !chat.can_steer)
                    .on_click(cx.listener(|app, _, _, cx| app.submit_remote(true, cx)));
                actions = actions.child(queue).child(steer);
            }
            actions = actions.child(self.remote_stop(t, cx));
        } else {
            let disabled = disabled || !ready;
            actions = actions.child(
                main_tool(
                    "remote-send",
                    "send",
                    "Send",
                    if disabled { STILL } else { TEXT },
                )
                .size(size)
                .disabled(disabled)
                .on_click(cx.listener(|app, _, _, cx| app.submit_remote(false, cx))),
            );
        }
        let mut tools = row()
            .flex_wrap()
            .gap_1()
            .when(r.accepts_context(), |r| {
                r.child(self.remote_attach_tool(cx))
            })
            .child(self.remote_model_picker(&key, cx));
        if let Some(t) = r.selected()
            && let Some(chat) = &t.chat
            && chat.can_queue
            && !chat.can_steer
        {
            tools = tools.child(caption("Steering unavailable"));
        }
        let footer = row().flex_wrap().gap_1().child(tools).child(actions);
        let field = self.remote_field(input, false, window, cx);
        let contents = column()
            .gap(px(8.))
            .pt(px(16.))
            .pb(px(8.))
            .children(chat.and_then(|chat| {
                self.remote_queue(chat, !text.is_empty() || r.has_extras(&key, cx), cx)
            }))
            .children(self.remote_attachments(r.review(), items, r.preview.as_ref(), cx))
            .child(field)
            .child(footer);
        Some(
            self.code_foot(place.0, place.1, contents)
                .debug_selector(|| "remote-composer".into())
                .max_h(relative(0.65)),
        )
    }

    fn remote_field(
        &self,
        input: &Entity<TextareaState>,
        answer: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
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
            .p_0()
            .text_size(px(14.))
            .line_height(px(22.));
        let cursor = self.brick.cursor(input, 19., window, cx);
        div().relative().min_h_0().w_full().child(
            div()
                .id("remote-composer-field")
                .relative()
                .max_h(px(134.))
                .overflow_y_scroll()
                .child(field)
                .children(cursor)
                .key_context("CastleTextInput CastleAgentDraft")
                .capture_action(cx.listener(|app, action: &Enter, _, cx| {
                    if action.secondary {
                        cx.stop_propagation();
                        app.submit_remote(true, cx);
                    }
                })),
        )
    }

    fn remote_model_picker(&self, key: &str, cx: &Context<Self>) -> Div {
        let remote = &self.remote_agents;
        let Some(view) = &remote.snapshot else {
            return div();
        };
        let Some(agent) = remote.agent() else {
            return div();
        };
        let new = matches!(remote.page, Page::New(_));
        let current = remote.choice().cloned();
        let label = current
            .as_ref()
            .map_or_else(|| agent.to_owned(), |c| c.model.clone());
        let selected = Agent::ALL.into_iter().find(|a| a.name() == agent);
        let size = self.metrics().message_action;
        let trigger = tool("remote-model")
            .debug_selector(|| "remote-model".into())
            .h(size)
            .max_w(px(182.))
            .accessibility_label(format!("{agent} model · {label}"))
            .children(selected.map(agent_icon))
            .child(div().min_w_0().truncate().child(label));
        let catalogs = view.catalog.as_deref().unwrap_or_default();
        let mut choices = Vec::new();
        for provider in view.agents.iter().filter(|a| new || a.as_str() == agent) {
            if let Some(c) = catalogs.iter().find(|c| c.agent == *provider)
                && !c.models.is_empty()
            {
                for m in &c.models {
                    choices.push((
                        provider.clone(),
                        Some(Choice {
                            model: m.id.clone(),
                            effort: m.default_effort.clone(),
                        }),
                    ));
                }
            } else {
                choices.push((provider.clone(), None));
            }
        }
        let effort = current
            .as_ref()
            .and_then(|choice| {
                catalogs
                    .iter()
                    .find(|c| c.agent == agent)?
                    .models
                    .iter()
                    .find(|m| m.id == choice.model)
            })
            .filter(|m| !m.efforts.is_empty());
        let dropdown = self.dropdown();
        let item = |provider: String, choice: Option<Choice>, label: String, checked: bool| {
            let app = cx.weak_entity();
            let grant = view.grant.clone();
            let key = key.to_owned();
            move || {
                let app = app.clone();
                let grant = grant.clone();
                let key = key.clone();
                let provider = provider.clone();
                let choice = choice.clone();
                dropdown
                    .item(label.clone())
                    .checked(checked)
                    .on_click(move |_, _, cx| {
                        let _ = app.update(cx, |app, cx| {
                            let r = &mut app.remote_agents;
                            if r.grant.as_ref() != Some(&grant)
                                || r.draft_key().as_ref() != Some(&key)
                                || r.busy()
                            {
                                return;
                            }
                            if new {
                                r.page = Page::New(provider.clone());
                            }
                            if let Some(choice) = &choice {
                                r.choices.insert(key.clone(), choice.clone());
                            } else {
                                r.choices.remove(&key);
                            }
                            cx.notify();
                        });
                    })
            }
        };
        let menu = choices
            .into_iter()
            .map(|(provider, choice)| {
                let label = choice.as_ref().map_or_else(
                    || provider.clone(),
                    |c| {
                        if new {
                            format!("{} · {provider}", c.model)
                        } else {
                            c.model.clone()
                        }
                    },
                );
                let checked = provider == agent
                    && choice.as_ref().map(|c| &c.model) == current.as_ref().map(|c| &c.model);
                item(provider, choice, label, checked)
            })
            .collect::<Vec<_>>();
        let mut tools = row().gap_0().flex_wrap().child(
            trigger
                .disabled(menu.is_empty() || remote.busy())
                .dropdown_menu_with_anchor(Anchor::BottomLeft, move |popup, window, _| {
                    let mut popup = dropdown.menu(popup, window).label("Model");
                    for option in &menu {
                        popup = popup.item(option());
                    }
                    popup
                }),
        );
        if let Some(model) = effort {
            let active = current
                .as_ref()
                .and_then(|c| c.effort.as_deref())
                .or(model.default_effort.as_deref())
                .unwrap_or_default();
            let items = model
                .efforts
                .iter()
                .map(|e| {
                    item(
                        agent.to_owned(),
                        Some(Choice {
                            model: model.id.clone(),
                            effort: Some(e.clone()),
                        }),
                        choice_label(e),
                        active == e,
                    )
                })
                .collect::<Vec<_>>();
            tools = tools.child(
                tool("remote-effort")
                    .h(size)
                    .label(choice_label(active))
                    .accessibility_label("Reasoning effort")
                    .disabled(remote.busy())
                    .debug_selector(|| "remote-effort".into())
                    .dropdown_menu_with_anchor(Anchor::BottomLeft, move |popup, window, _| {
                        let mut popup = dropdown.menu(popup, window).label("Reasoning effort");
                        for option in &items {
                            popup = popup.item(option());
                        }
                        popup
                    }),
            );
        }
        tools
    }

    fn remote_queue(&self, chat: &Chat, has_draft: bool, cx: &Context<Self>) -> Option<Div> {
        let first = chat.queue.first()?;
        let busy = self.remote_agents.busy();
        let len = chat.queue.len();
        let mut queue = column().gap_0();
        if chat.can_resume {
            let id = first.id.clone();
            queue = queue.child(
                tool("remote-resume")
                    .label(format!("Resume queue ({len})"))
                    .debug_selector(|| "remote-resume".into())
                    .h(self.metrics().message_action)
                    .disabled(busy)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.remote_chat(ChatAction::Resume { first: id.clone() }, cx)
                    })),
            );
        }
        let rows = if chat.paused { len } else { 1 };
        let list = column()
            .id("remote-queued")
            .max_h(px(106.))
            .gap_0()
            .overflow_y_scroll()
            .children(
                chat.queue
                    .iter()
                    .take(rows)
                    .enumerate()
                    .map(|(i, msg)| self.remote_queued_row(i, msg, chat, has_draft, cx)),
            );
        Some(queue.child(list))
    }

    fn remote_queued_row(
        &self,
        i: usize,
        msg: &Queued,
        chat: &Chat,
        has_draft: bool,
        cx: &Context<Self>,
    ) -> Div {
        let label = if chat.paused {
            format!("{}. {}", i + 1, msg.prompt)
        } else {
            format!("{} queued · Next: {}", chat.queue.len(), msg.prompt)
        };
        let size = self.metrics().message_action;
        let busy = self.remote_agents.busy();
        let id = msg.id.clone();
        let edit = id.clone();
        row()
            .gap_0()
            .flex_none()
            .child(caption(label).flex_1().min_w_0().truncate())
            .child(
                tool(("remote-edit-queued", i))
                    .label("Edit")
                    .h(size)
                    .disabled(busy || has_draft)
                    .on_click(
                        cx.listener(move |app, _, _, cx| {
                            app.remove_remote_message(&edit, true, cx)
                        }),
                    ),
            )
            .child(
                tool(("remote-remove", i))
                    .label("Remove")
                    .h(size)
                    .disabled(busy)
                    .on_click(
                        cx.listener(move |app, _, _, cx| app.remove_remote_message(&id, false, cx)),
                    ),
            )
    }

    pub(super) fn remote_request(
        &self,
        t: &Conversation,
        pending: &Pending,
        access: Access,
        place: (f32, bool),
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let r = &self.remote_agents;
        let size = self.metrics().message_action;
        let busy = r.busy();
        let mut content = column().gap(px(8.)).pt(px(14.)).pb(px(10.));
        let mut answers = row().gap(px(brick::GAP)).flex_none().flex_wrap();
        if t.can_stop && access != Access::View {
            answers = answers.child(self.remote_stop(t, cx));
        }
        let mut details = column()
            .id("remote-request")
            .gap(px(brick::GAP))
            .min_h_0()
            .overflow_y_scroll();
        match pending {
            Pending::OnMac => {
                details = details
                    .child(caption("Review this request on the Mac.").text_color(rgb(WAITING)))
            }
            Pending::Approval {
                request,
                title,
                detail,
            } => {
                let diff = t.chat.as_ref().is_some_and(|c| c.approval_diff);
                details = details
                    .child(
                        div()
                            .map(chat_text)
                            .text_color(rgb(WAITING))
                            .child(title.clone()),
                    )
                    .child(caption(
                        "This may allow access outside the workspace sandbox.",
                    ))
                    .child(if diff {
                        patch::view("remote-approval", detail, true)
                    } else {
                        transcript::code(detail)
                    });
                if access == Access::Approve {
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
                        let button = stone_button(id, cx)
                            .h(size)
                            .w_full()
                            .disabled(busy)
                            .debug_selector(move || id.into())
                            .accessibility_label(label)
                            .child(words(label))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.remote_action(action.clone(), None, cx)
                            }));
                        answers = answers.child(self.on_stone(button).min_w(px(84.)).flex_1());
                    }
                } else {
                    details = details.child(
                        caption("Waiting for approval on the Mac.").text_color(rgb(WAITING)),
                    );
                }
            }
            Pending::Question {
                request,
                index,
                text,
                options,
            } => {
                details = details.child(
                    div()
                        .map(chat_text)
                        .text_color(rgb(WAITING))
                        .child(text.clone()),
                );
                for (i, (name, description)) in options.iter().enumerate() {
                    let action = Action::Answer {
                        thread: t.id.clone(),
                        turn: t.turn.clone(),
                        request: *request,
                        index: *index,
                        text: name.clone(),
                    };
                    let button = stone_button(("remote-option", i), cx)
                        .min_h(size)
                        .h_auto()
                        .w_full()
                        .py_2()
                        .accessibility_label(name.clone())
                        .disabled(busy || access == Access::View)
                        .child(
                            column()
                                .gap_0()
                                .child(format!("{}. {name}", i + 1))
                                .child(caption(description.clone())),
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.remote_action(action.clone(), None, cx)
                        }));
                    details = details.child(self.on_stone(button));
                }
            }
        }
        content = content.child(details);
        if matches!(pending, Pending::Question { .. })
            && let Some(input) = r.draft_key().and_then(|key| r.drafts.get(&key))
        {
            content = content.child(self.remote_field(input, true, window, cx));
            answers = answers.child(
                tool("remote-send")
                    .label("Answer")
                    .ml_auto()
                    .h(size)
                    .debug_selector(|| "remote-send".into())
                    .disabled(busy || input.read(cx).value().trim().is_empty())
                    .on_click(cx.listener(|app, _, _, cx| app.submit_remote(false, cx))),
            );
        }
        self.code_foot(place.0, place.1, content.child(answers))
            .max_h(relative(0.7))
    }
}

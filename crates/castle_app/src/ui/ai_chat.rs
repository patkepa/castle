mod audit;
mod picker;
mod settings;
use settings::Connection;

pub(super) use picker::bind_composer_keys;

use castle_runtime::{
    ChatAudit, ChatCitation, ChatProviderKind, ChatRequest, ChatRun, ChatUpdate, ExternalConsent,
    MAX_CHAT_CONTEXT_BYTES, MAX_CHAT_SOURCES, WebCitation,
};
use gpui::{
    Context, Div, Entity, Focusable, FontWeight, ScrollHandle, Stateful, Window, div, prelude::*,
    px, rgb,
};

use super::{
    CastleApp,
    actions::{OpenSelected, SubmitAiChat},
    attrea::Scene,
    controls::{button, switch},
    form_factor::Policy,
    motion::{PANEL_SLIDE, Reveal},
    text_input::{TextInput, TextInputKind},
    top_bar::TOP_BAR_HEIGHT,
};
use crate::{route::Route, theme::*};

pub(super) struct AiChat {
    overlay_open: bool,
    slide: Reveal,
    default_library_search: bool,
    draft: Entity<TextInput>,
    attached: Vec<(String, String)>,
    search_library: bool,
    messages: Vec<Exchange>,
    active: Option<ChatRun>,
    audit: ChatAudit,
    show_audit: bool,
    account: settings::Account,
    review: Option<(ChatRequest, ChatRun, Connection)>,
    activity: Option<String>,
    web_search: bool,
    scroll: ScrollHandle,
    picker_index: usize,
    picker_scroll: ScrollHandle,
}

struct Exchange {
    question: String,
    answer: String,
    citations: Vec<ChatCitation>,
    web_citations: Vec<WebCitation>,
    unsupported_citation_handles: Vec<String>,
}

impl AiChat {
    pub(super) fn attrea_scene(&self) -> Option<Scene> {
        if !self.composing() {
            return None;
        }
        let Some(last) = self.messages.last() else {
            return Some(Scene::Welcome);
        };
        self.active.as_ref().map(|_| {
            if self.activity.is_some() || last.answer.is_empty() {
                Scene::Thinking
            } else {
                Scene::Speaking
            }
        })
    }

    pub(super) fn new(policy: &Policy, cx: &mut Context<CastleApp>) -> Self {
        let draft = cx.new(|cx| TextInput::new(cx, TextInputKind::Editor, "Ask your Castle…"));
        cx.observe(&draft, |this, _, cx| {
            this.ai_chat.picker_index = 0;
            this.ai_chat.picker_scroll.scroll_to_item(0);
            cx.notify();
        })
        .detach();
        Self {
            overlay_open: false,
            slide: Reveal::default(),
            default_library_search: policy.chat_searches_library,
            draft,
            attached: Vec::new(),
            search_library: policy.chat_searches_library,
            messages: Vec::new(),
            active: None,
            audit: ChatAudit::default(),
            show_audit: false,
            account: settings::Account::default(),
            review: None,
            activity: None,
            web_search: false,
            scroll: ScrollHandle::new(),
            picker_index: 0,
            picker_scroll: ScrollHandle::new(),
        }
    }

    fn reset_scope(&mut self) {
        self.search_library = self.account.provider().is_none() && self.default_library_search;
        self.web_search = false;
    }

    fn composing(&self) -> bool {
        !self.show_audit && self.review.is_none() && self.account.input.is_none()
    }

    pub(in crate::ui) fn dismiss_chat_panels(&mut self) {
        if let Some((_, run, _)) = self.review.take() {
            run.cancel();
        }
        self.account.close();
        self.show_audit = false;
    }

    fn cancel(&mut self) {
        self.activity = None;
        if let Some(active) = self.active.take() {
            active.cancel();
            if let Some(message) = self.messages.last_mut() {
                message.answer.push_str(if message.answer.is_empty() {
                    "Cancelled."
                } else {
                    "\n\nCancelled."
                });
            }
        }
    }

    pub(super) fn reset(&mut self, cx: &mut Context<CastleApp>) {
        self.clear_conversation();
        self.overlay_open = false;
        self.slide = Reveal::default();
        self.attached.clear();
        self.reset_scope();
        self.dismiss_chat_panels();
        self.audit = ChatAudit::default();
        self.scroll = ScrollHandle::new();
        self.picker_scroll = ScrollHandle::new();
        self.draft.update(cx, |draft, cx| draft.clear(cx));
    }

    fn clear_conversation(&mut self) {
        self.cancel();
        self.messages.clear();
    }
}

impl Drop for AiChat {
    fn drop(&mut self) {
        if let Some(active) = &self.active {
            active.cancel();
        }
    }
}

impl CastleApp {
    pub(super) fn open_chat_overlay(&mut self, cx: &mut Context<Self>) {
        self.load_chat_key(cx);
        self.ai_chat.overlay_open = true;
        cx.notify();
    }

    /// Whether the chat shows: in its own tab on the phone, in an overlay
    /// elsewhere.
    pub(super) fn chat_visible(&self) -> bool {
        match &self.phone {
            Some(phone) => phone.chat_open(),
            None => self.ai_chat.overlay_open,
        }
    }

    fn chat_context_route(&self) -> &Route {
        self.phone
            .as_ref()
            .and_then(|phone| phone.chat_context_route())
            .unwrap_or(&self.route)
    }

    pub(super) fn toggle_ai_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_ai_chat(window, cx) {
            return;
        }
        if self.library_chooser_visible || self.search_palette.is_some() {
            return;
        }
        self.close_view_settings(window, cx);
        if self.on_phone() {
            self.open_phone_chat(cx);
        } else {
            self.open_chat_overlay(cx);
        }
        window.focus(&self.ai_chat.draft.focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn close_ai_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.chat_visible() {
            return false;
        }
        self.ai_chat.dismiss_chat_panels();
        if self.on_phone() {
            self.close_phone_chat(cx);
        } else {
            self.ai_chat.overlay_open = false;
        }
        self.focus_shell(window, cx);
        cx.notify();
        true
    }

    fn start_ai_chat(&mut self, _: &SubmitAiChat, window: &mut Window, cx: &mut Context<Self>) {
        if !self.chat_visible()
            || !self.ai_chat.composing()
            || self.search_palette.is_some()
            || self.ai_chat.account.busy
        {
            return;
        }
        let text = self.ai_chat.draft.read(cx).text().trim().to_owned();
        if self.try_local_chat_command(&text, window, cx) || self.ai_chat.active.is_some() {
            return;
        }
        let Some(snapshot) = self.library_state.snapshot() else {
            return;
        };
        if self.client.is_none() || (text.is_empty() && self.ai_chat.attached.is_empty()) {
            return;
        }
        let current_note_id = match self.chat_context_route() {
            Route::Note(id) if self.ai_chat.search_library && snapshot.note_by_id(id).is_some() => {
                Some(id.clone())
            }
            _ => None,
        };
        let request = ChatRequest {
            question: if text.is_empty() {
                "Summarize the attached notes.".into()
            } else {
                text
            },
            current_note_id,
            attached_note_ids: self
                .ai_chat
                .attached
                .iter()
                .map(|(id, _)| id.clone())
                .collect(),
            search_library: self.ai_chat.search_library,
            web_search: self.ai_chat.web_search,
        };
        if let Some(provider) = self.ai_chat.account.provider().cloned() {
            let run = self.ai_chat.audit.begin(provider.kind());
            self.ai_chat.review = Some((request, run, provider));
            cx.notify();
        } else {
            let run = self.ai_chat.audit.begin(ChatProviderKind::Local);
            self.dispatch_chat(request, run, None, cx);
        }
    }

    fn dispatch_chat(
        &mut self,
        request: ChatRequest,
        active: ChatRun,
        provider: Option<Connection>,
        cx: &mut Context<Self>,
    ) {
        let (Some(client), Some(snapshot)) =
            (self.client.clone(), self.library_state.snapshot().cloned())
        else {
            active.cancel();
            return;
        };
        self.ai_chat.draft.update(cx, |draft, cx| draft.clear(cx));
        self.ai_chat.attached.clear();
        self.ai_chat.reset_scope();
        self.ai_chat.messages.push(Exchange {
            question: request.question.clone(),
            answer: String::new(),
            citations: Vec::new(),
            web_citations: Vec::new(),
            unsupported_citation_handles: Vec::new(),
        });
        self.ai_chat.scroll.scroll_to_bottom();
        self.ai_chat.active = Some(active.clone());
        let retrieval = active.clone();
        let epoch = client.epoch();
        let (send, receive) = async_channel::bounded(32);
        let store = self.chat_store();
        let work = cx.background_executor().spawn(async move {
            match provider {
                Some(choice) => store.provider(&choice).and_then(|provider| {
                    client.external_chat(
                        &snapshot,
                        request,
                        &provider,
                        ExternalConsent::Granted,
                        &retrieval,
                        move |event| {
                            let _ = send.send_blocking(event);
                        },
                    )
                }),
                None => client.local_chat(&snapshot, request, &retrieval),
            }
        });
        cx.spawn(async move |this, cx| {
            while let Ok(event) = receive.recv().await {
                let accepted = this
                    .update(cx, |this, cx| {
                        if this.library_state.active_epoch() != Some(epoch) {
                            return false;
                        }
                        match event {
                            ChatUpdate::Text(text) => {
                                let applied = this.update_ai_exchange(&active, cx, |message| {
                                    message.answer.push_str(&text)
                                });
                                if applied {
                                    this.ai_chat.activity = None;
                                }
                                applied
                            }
                            ChatUpdate::Tool(name) => {
                                if !this
                                    .ai_chat
                                    .active
                                    .as_ref()
                                    .is_some_and(|run| run.same_request(&active))
                                {
                                    return false;
                                }
                                this.ai_chat.activity = Some(name);
                                cx.notify();
                                true
                            }
                        }
                    })
                    .unwrap_or(false);
                if !accepted {
                    active.cancel();
                    return;
                }
            }
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                if this.update_ai_exchange(&active, cx, |message| match result {
                    Ok(answer) => {
                        // A tool turn may have streamed a preamble. Only the
                        // final turn is the answer the citations refer to.
                        message.answer = answer.text;
                        message.citations = answer.citations;
                        message.web_citations = answer.web_citations;
                        message.unsupported_citation_handles = answer.unsupported_citation_handles;
                        active.record_response(message.answer.chars().count());
                        active.complete(
                            message.citations.len(),
                            message.unsupported_citation_handles.len(),
                        );
                    }
                    Err(error) => {
                        message.answer = error.to_string();
                        active.fail();
                    }
                }) {
                    this.ai_chat.activity = None;
                    this.ai_chat.active = None;
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn render_chat_review(
        &self,
        request: &ChatRequest,
        choice: &Connection,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id("ai-review")
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(match choice.kind() {
                        ChatProviderKind::ChatGpt => "Use your ChatGPT plan for this question?",
                        ChatProviderKind::Anthropic => "Ask Claude through the Anthropic API?",
                        ChatProviderKind::Rig => "Send this question to the OpenAI API?",
                        ChatProviderKind::Local => {
                            unreachable!("Only external requests require review")
                        }
                    }),
            )
            .child(
                div()
                    .text_sm()
                    .child(external_scope(request, choice.kind())),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(button("ai-deny", "Cancel").on_click(cx.listener(
                        |this, _, window, cx| {
                            this.ai_chat.dismiss_chat_panels();
                            window.focus(&this.ai_chat.draft.focus_handle(cx), cx);
                            cx.notify();
                        },
                    )))
                    .child(button("ai-approve", "Send question").on_click(cx.listener(
                        |this, _, _, cx| {
                            let Some((request, run, provider)) = this.ai_chat.review.take() else {
                                return;
                            };
                            if this.ai_chat.account.provider() != Some(&provider) {
                                run.cancel();
                                return;
                            }
                            this.dispatch_chat(request, run, Some(provider), cx);
                        },
                    ))),
            )
    }

    fn update_ai_exchange(
        &mut self,
        active: &ChatRun,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut Exchange),
    ) -> bool {
        if !self
            .ai_chat
            .active
            .as_ref()
            .is_some_and(|request| request.same_request(active))
        {
            return false;
        }
        if let Some(message) = self.ai_chat.messages.last_mut() {
            update(message);
            self.ai_chat.scroll.scroll_to_bottom();
            cx.notify();
            true
        } else {
            false
        }
    }

    pub(super) fn render_ai_chat(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let open = self.ai_chat.overlay_open;
        // A replacement overlay must own focus and pointer input immediately.
        let replaced = self.library_chooser_visible || self.search_palette.is_some();
        if self.ai_chat.slide.advance(
            PANEL_SLIDE,
            open && !replaced,
            replaced || cx.reduce_motion(),
            cx.background_executor().now(),
        ) {
            window.request_animation_frame();
        }
        let shown = self.ai_chat.slide.shown();
        if replaced || (!open && shown == 0.) {
            return None;
        }
        let width = px(440.).min(window.viewport_size().width * 0.94);
        Some(
            div()
                .absolute()
                .inset_0()
                .overflow_hidden()
                .flex()
                .justify_end()
                .pt(px(TOP_BAR_HEIGHT))
                .when(open, |layer| {
                    layer.child(
                        div()
                            .id("ai-chat-backdrop")
                            .debug_selector(|| "ai-chat-backdrop".into())
                            .absolute()
                            .inset_0()
                            .occlude()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_ai_chat(window, cx);
                            })),
                    )
                })
                .child(
                    div()
                        .relative()
                        .flex_none()
                        .w(width)
                        .left((width * (1. - shown)).round())
                        .debug_selector(|| "chat-panel".into())
                        .child(self.render_chat_content("Castle chat", cx))
                        .when(!open, |panel| {
                            panel.child(div().absolute().inset_0().occlude())
                        }),
                ),
        )
    }

    pub(super) fn render_chat_content(
        &self,
        title: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let current_note = match self.chat_context_route() {
            Route::Note(id) => self
                .library_state
                .snapshot()
                .and_then(|library| library.note_by_id(id)),
            _ => None,
        };
        let available = self.client.is_some() && self.library_state.snapshot().is_some();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(
                        self.attrea.enabled && !self.ai_chat.messages.is_empty(),
                        |row| row.child(self.attrea.chat_face(cx)),
                    )
                    .child(
                        if self.attrea.enabled && !self.ai_chat.messages.is_empty() {
                            "Attrea"
                        } else {
                            title
                        },
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_1()
                    .when(
                        self.ai_chat.review.is_none() && self.ai_chat.active.is_none(),
                        |row| {
                            row.child(
                                button(
                                    "ai-settings",
                                    if self.ai_chat.account.input.is_some() {
                                        "Back"
                                    } else {
                                        "AI settings"
                                    },
                                )
                                .on_click(cx.listener(
                                    |this, _, window, cx| this.toggle_ai_settings(window, cx),
                                )),
                            )
                        },
                    )
                    .when(
                        self.ai_chat.account.input.is_none() && self.ai_chat.review.is_none(),
                        |row| {
                            row.child(
                                button(
                                    "ai-audit-toggle",
                                    if self.ai_chat.show_audit {
                                        "Back to chat"
                                    } else {
                                        "Audit"
                                    },
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.ai_chat.show_audit = !this.ai_chat.show_audit;
                                        cx.notify();
                                    },
                                )),
                            )
                        },
                    )
                    .child(button("close-ai-chat", "Close").on_click(cx.listener(
                        |this, _, window, cx| {
                            this.close_ai_chat(window, cx);
                        },
                    ))),
            );
        let attachments = div().flex().flex_wrap().gap_2().children(
            self.ai_chat
                .attached
                .iter()
                .enumerate()
                .map(|(index, (id, title))| {
                    let id = id.clone();
                    div()
                        .id(("ai-attached", index))
                        .tab_index(0)
                        .cursor_pointer()
                        .text_xs()
                        .text_color(rgb(ACCENT_HOVER))
                        .hover(|item| item.underline())
                        .focus(|item| item.underline())
                        .child(format!("Remove · {title}"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.ai_chat
                                .attached
                                .retain(|(attached, _)| attached != &id);
                            cx.notify();
                        }))
                }),
        );
        let panel = div()
            .id("castle-ai-chat")
            .key_context("CastleAiChat")
            .occlude()
            .h_full()
            .w_full()
            .min_h_0()
            .bg(rgb(NAV))
            .border_l_1()
            .border_color(rgb(LINE))
            .flex()
            .flex_col()
            .p_3()
            .gap_3()
            .on_action(cx.listener(Self::start_ai_chat))
            .on_action(cx.listener(|_, _: &OpenSelected, _, cx| cx.stop_propagation()))
            .child(header)
            .child(div().text_xs().text_color(rgb(MUTED)).child(if !available {
                "Open a library to use Castle chat.".to_owned()
            } else {
                self.ai_chat.account.status()
            }));
        if let Some(input) = &self.ai_chat.account.input {
            panel.child(self.render_ai_settings(input, cx))
        } else if let Some((request, _, choice)) = &self.ai_chat.review {
            panel.child(self.render_chat_review(request, choice, cx))
        } else if self.ai_chat.show_audit {
            panel.child(self.render_ai_audit(cx))
        } else {
            panel
                .child(self.render_ai_messages(cx))
                .when_some(current_note, |panel, note| {
                    let attached = self.ai_chat.attached.iter().any(|(id, _)| id == &note.id);
                    let label = if attached {
                        "Remove current note"
                    } else {
                        "Attach current note"
                    };
                    let id = note.id.clone();
                    let title = note.title.clone();
                    panel.child(button("ai-attach-note", label).on_click(cx.listener(
                        move |this, _, _, cx| {
                            let selected = &mut this.ai_chat.attached;
                            if let Some(index) =
                                selected.iter().position(|(existing, _)| existing == &id)
                            {
                                selected.remove(index);
                            } else {
                                this.attach_chat_note(id.clone(), title.clone());
                            }
                            cx.notify();
                        },
                    )))
                })
                .when(!self.ai_chat.attached.is_empty(), |panel| {
                    panel.child(attachments)
                })
                .child(self.render_ai_composer(cx))
                .child(self.render_ai_controls(available, cx))
        }
    }

    fn render_ai_messages(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let status = self.ai_chat.active.is_some().then(|| {
            if let Some(tool) = &self.ai_chat.activity {
                format!("Using {}…", tool.replace('_', " "))
            } else if self
                .ai_chat
                .messages
                .last()
                .is_some_and(|m| m.answer.is_empty())
            {
                "Preparing response…".to_owned()
            } else {
                "Writing response…".to_owned()
            }
        });
        div()
            .id("ai-chat-messages")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.ai_chat.scroll)
            .flex()
            .flex_col()
            .gap_3()
            .when(self.ai_chat.messages.is_empty(), |messages| {
                let hint = if self.ai_chat.account.provider().is_some() {
                        "Ask a question. Attach a note or enable library or web search for this message."
                    } else if self.ai_chat.search_library {
                        "Ask a question about your library."
                    } else {
                        "Attach a note or turn on library search to answer from your notes."
                    };
                if self.attrea.enabled {
                    messages.child(self.attrea.welcome(hint, cx))
                } else {
                    messages.child(div().text_sm().text_color(rgb(MUTED)).child(hint))
                }
            })
            .children(
                self.ai_chat
                    .messages
                    .iter()
                    .enumerate()
                    .map(|(index, exchange)| {
                        let answer = exchange
                            .answer
                            .split("\n\n")
                            .filter(|text| !text.is_empty());
                        let citations = exchange.citations.iter().enumerate().map(
                            |(citation_index, citation)| {
                                let note_id = citation.note_id.clone();
                                div()
                                    .id(gpui::SharedString::from(format!("ai-citation-{index}-{citation_index}")))
                                    .tab_index(0)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(rgb(ACCENT_HOVER))
                                    .hover(|link| link.underline())
                                    .focus(|link| link.underline())
                                    .child(format!(
                                        "[{}] {} · lines {}–{}",
                                        citation.handle,
                                        citation.title,
                                        citation.start_line,
                                        citation.end_line,
                                    ))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_chat_citation(note_id.clone(), window, cx);
                                    }))
                            },
                        );
                        div()
                            .id(("ai-exchange", index))
                            .flex()
                            .flex_col()
                            .flex_none()
                            .gap_2()
                            .child(
                                div()
                                    .p_2()
                                    .bg(rgb(PANEL))
                                    .text_sm()
                                    .child(exchange.question.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .text_sm()
                                    .children(answer.map(|text| div().child(text.to_owned()))),
                            )
                            .children(citations)
                            .children(exchange.web_citations.iter().enumerate().map(|(i, link)| {
                                let url = link.url.clone();
                                let host = url::Url::parse(&url).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_default();
                                div().id(gpui::SharedString::from(format!("ai-web-{index}-{i}")))
                                    .tab_index(0).cursor_pointer().text_xs().text_color(rgb(ACCENT_HOVER))
                                    .hover(|link| link.underline()).focus(|link| link.underline())
                                    .child(if link.title.is_empty() { host } else { format!("{} · {host}", link.title) })
                                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url)))
                            }))
                            .when(!exchange.unsupported_citation_handles.is_empty(), |item| {
                                item.child(div().text_xs().text_color(rgb(MUTED)).child(format!(
                                    "Unverified citations: {}",
                                    exchange.unsupported_citation_handles.join(", "),
                                )))
                            })
                    }),
            )
            .when_some(status, |messages, status| {
                messages.child(div().text_xs().text_color(rgb(MUTED)).child(status))
            })
    }

    fn open_chat_citation(&mut self, note_id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.close_ai_chat(window, cx);
        self.follow_reader_route(Route::Note(note_id), None, window, cx);
    }

    fn render_ai_controls(&self, available: bool, cx: &mut Context<Self>) -> Div {
        let busy = self.ai_chat.active.is_some();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                switch(
                    "ai-search-library",
                    "Library search",
                    self.ai_chat.search_library,
                )
                .on_change(cx.listener(|this, checked: &bool, _, cx| {
                    this.ai_chat.search_library = *checked;
                    cx.notify();
                })),
            )
            .when(self.ai_chat.account.provider().is_some(), |row| {
                row.child(
                    switch("ai-search-web", "Web search", self.ai_chat.web_search).on_change(
                        cx.listener(|this, enabled: &bool, _, cx| {
                            this.ai_chat.web_search = *enabled;
                            cx.notify();
                        }),
                    ),
                )
            })
            .children(self.dictation_button("ai-dictate", self.ai_chat.draft.focus_handle(cx), cx))
            .when(busy, |row| {
                row.child(
                    button("ai-cancel", "Cancel").on_click(cx.listener(|this, _, _, cx| {
                        this.ai_chat.cancel();
                        cx.notify();
                    })),
                )
            })
            .when(available && !busy && !self.ai_chat.account.busy, |row| {
                row.child(button("ai-send", "Send").on_click(
                    cx.listener(|this, _, window, cx| {
                        this.start_ai_chat(&SubmitAiChat, window, cx)
                    }),
                ))
            })
            .when(!self.ai_chat.messages.is_empty(), |row| {
                row.child(button("ai-clear", "Clear chat").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.ai_chat.clear_conversation();
                        cx.notify();
                    },
                )))
            })
    }
}

fn external_scope(request: &ChatRequest, kind: ChatProviderKind) -> String {
    let billing = match kind {
        ChatProviderKind::ChatGpt => "Eligible requests use your ChatGPT plan or credits.",
        ChatProviderKind::Anthropic => "Anthropic API charges apply.",
        ChatProviderKind::Rig => "OpenAI API charges apply.",
        ChatProviderKind::Local => unreachable!("local questions stay on this device"),
    };
    let mut question = request.question.chars();
    let mut preview = question.by_ref().take(419).collect::<String>();
    if question.next().is_some() {
        preview.push('…');
    }
    let search = if request.search_library {
        "The provider may search and read notes, tasks, events, people and relationships in this library."
    } else {
        "Library search is off."
    };
    let web = if request.web_search {
        "Web search is on. The provider may use details from this request in search queries."
    } else {
        "Web search is off."
    };
    let context = if request.search_library || !request.attached_note_ids.is_empty() {
        format!(
            "Castle may send up to {MAX_CHAT_SOURCES} relevant note excerpts ({MAX_CHAT_CONTEXT_BYTES} bytes total), including titles and note IDs."
        )
    } else {
        "Castle will send your question without library data.".to_owned()
    };
    format!(
        "“{preview}”\n\nAttached notes: {}. {search}\n\n{web}\n\n{context} Earlier messages stay on this device. {billing}",
        request.attached_note_ids.len(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn attrea_responds_to_the_current_exchange_only(cx: &mut gpui::TestAppContext) {
        cx.update(crate::theme::init_kit);
        let temp = tempfile::tempdir().unwrap();
        let app = cx.new(|cx| {
            CastleApp::with_layout(
                castle_app::SessionLauncher::new(temp.path(), temp.path().join("cache")),
                Ok(vec![]),
                Ok(None),
                crate::ui::form_factor::FormFactor::Desktop,
                cx,
            )
        });
        app.update(cx, |app, _| {
            let chat = &mut app.ai_chat;
            assert!(matches!(chat.attrea_scene(), Some(Scene::Welcome)));
            chat.messages.push(Exchange {
                question: "Hello".into(),
                answer: String::new(),
                citations: vec![],
                web_citations: vec![],
                unsupported_citation_handles: vec![],
            });
            chat.active = Some(chat.audit.begin(ChatProviderKind::Local));
            assert!(matches!(chat.attrea_scene(), Some(Scene::Thinking)));
            chat.messages[0].answer.push_str("Welcome");
            assert!(matches!(chat.attrea_scene(), Some(Scene::Speaking)));
            chat.activity = Some("search".into());
            assert!(matches!(chat.attrea_scene(), Some(Scene::Thinking)));
            chat.cancel();
            assert!(chat.attrea_scene().is_none());
        });
    }

    #[gpui::test]
    fn phone_chat_preserves_draft_and_opens_citations_in_document_history(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::ui::{phone::PhoneTab, route_history::HistoryDirection};
        use castle_app::SessionLauncher;

        let temp = tempfile::tempdir().unwrap();
        cx.update(crate::theme::init_kit);
        let (app, cx) = cx.add_window_view(|_, cx| {
            CastleApp::with_layout(
                SessionLauncher::new(temp.path(), temp.path().join("cache")),
                Ok(vec![]),
                Ok(None),
                crate::ui::form_factor::FormFactor::Phone,
                cx,
            )
        });
        cx.update(|window, cx| {
            app.update(cx, |this, cx| {
                assert_eq!(this.route, Route::Tasks);
                let original = Route::Note("notes/original".into());
                this.navigate(original.clone(), cx);
                this.navigate(Route::AgentsChat, cx);
                assert!(this.chat_visible());
                assert!(!this.ai_chat.overlay_open);
                assert_eq!(this.chat_context_route(), &original);
                this.ai_chat
                    .draft
                    .update(cx, |input, cx| input.set_text("unfinished", cx));
                this.select_phone_tab(PhoneTab::Todo, cx);
                this.navigate(Route::AgentsChat, cx);
                assert_eq!(this.ai_chat.draft.read(cx).text(), "unfinished");
                this.open_chat_citation("notes/cited".into(), window, cx);
                assert!(!this.chat_visible());
                assert_eq!(this.route, Route::Note("notes/cited".into()));
                let back = this.history().step(HistoryDirection::Back).unwrap();
                assert!(this.navigate_with_history(back, cx));
                assert_eq!(this.route, original);
                this.select_phone_tab(PhoneTab::Chat, cx);
                assert_eq!(this.route, Route::AgentsChat);
                assert_eq!(this.ai_chat.draft.read(cx).text(), "unfinished");
            })
        });
    }

    #[test]
    fn confirmation_shows_the_requested_scope_without_note_contents() {
        let mut request = ChatRequest {
            question: format!("{}excluded tail", "é".repeat(419)),
            current_note_id: None,
            attached_note_ids: vec!["notes/quiet".into()],
            search_library: false,
            web_search: false,
        };
        let detail = external_scope(&request, ChatProviderKind::Rig);
        assert!(detail.contains("Attached notes: 1."));
        let plan = external_scope(&request, ChatProviderKind::ChatGpt);
        assert!(plan.contains("ChatGPT plan") && !plan.contains("API charges"));
        assert!(
            external_scope(&request, ChatProviderKind::Anthropic).contains("Anthropic API charges")
        );
        assert!(detail.contains("Library search is off."));
        assert!(detail.contains("…"));
        assert!(!detail.contains("excluded tail"));
        assert!(!detail.contains("notes/quiet"));
        assert!(detail.contains("Web search is off."));
        request.web_search = true;
        assert!(external_scope(&request, ChatProviderKind::Rig).contains("in search queries"));
        request.attached_note_ids.clear();
        assert!(external_scope(&request, ChatProviderKind::Rig).contains("without library data"));
        request.search_library = true;
        assert!(
            external_scope(&request, ChatProviderKind::Rig)
                .contains("up to 8 relevant note excerpts")
        );
    }
}

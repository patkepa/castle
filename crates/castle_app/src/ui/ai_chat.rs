mod audit;
mod picker;

pub(super) use picker::bind_composer_keys;

use std::time::Duration;

use castle_runtime::{
    ChatAudit, ChatCitation, ChatProviderKind, ChatRequest, ChatRun, CodexProvider,
    ExternalConsent, MAX_CHAT_CONTEXT_BYTES, MAX_CHAT_SOURCES,
};
use gpui::{
    Context, Div, Entity, Focusable, FontWeight, ScrollHandle, Stateful, Window, div, prelude::*,
    px, rgb,
};

use super::{
    CastleApp,
    actions::{OpenSelected, SubmitAiChat},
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
    external_provider: Option<CodexProvider>,
    waiting_for_consent: bool,
    scroll: ScrollHandle,
    picker_index: usize,
    picker_scroll: ScrollHandle,
}

struct Exchange {
    question: String,
    answer: String,
    citations: Vec<ChatCitation>,
    unsupported_citation_handles: Vec<String>,
}

impl AiChat {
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
            external_provider: policy
                .external_chat_providers
                .then(CodexProvider::discover)
                .flatten(),
            waiting_for_consent: false,
            scroll: ScrollHandle::new(),
            picker_index: 0,
            picker_scroll: ScrollHandle::new(),
        }
    }

    fn cancel(&mut self) {
        self.waiting_for_consent = false;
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
        self.search_library = self.default_library_search;
        self.show_audit = false;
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
        if !self.chat_visible() || self.ai_chat.show_audit || self.search_palette.is_some() {
            return;
        }
        let text = self.ai_chat.draft.read(cx).text().trim().to_owned();
        if self.try_local_chat_command(&text, window, cx) || self.ai_chat.active.is_some() {
            return;
        }
        let (Some(client), Some(snapshot)) =
            (self.client.clone(), self.library_state.snapshot().cloned())
        else {
            return;
        };
        if text.is_empty() && self.ai_chat.attached.is_empty() {
            return;
        }
        let question = if text.is_empty() {
            "Summarize the attached notes.".into()
        } else {
            text
        };
        let current_note_id = match self.chat_context_route() {
            Route::Note(id) if self.ai_chat.search_library && snapshot.note_by_id(id).is_some() => {
                Some(id.clone())
            }
            _ => None,
        };
        let request = ChatRequest {
            question: question.clone(),
            current_note_id,
            attached_note_ids: self.ai_chat.attached.drain(..).map(|(id, _)| id).collect(),
            search_library: std::mem::replace(
                &mut self.ai_chat.search_library,
                self.ai_chat.default_library_search,
            ),
        };
        self.ai_chat.draft.update(cx, |draft, cx| draft.clear(cx));
        self.ai_chat.messages.push(Exchange {
            question,
            answer: String::new(),
            citations: Vec::new(),
            unsupported_citation_handles: Vec::new(),
        });
        self.ai_chat.scroll.scroll_to_bottom();
        let provider = self.ai_chat.external_provider.clone();
        let provider_kind = if provider.is_some() {
            ChatProviderKind::Codex
        } else {
            ChatProviderKind::Local
        };
        let active = self.ai_chat.audit.begin(provider_kind);
        self.ai_chat.active = Some(active.clone());
        let prompt = provider.as_ref().map(|_| {
            self.ai_chat.waiting_for_consent = true;
            let detail = external_scope(&request);
            confirm_external_chat(window, cx, &detail)
        });
        let background = cx.background_executor().clone();
        let retrieval = active.clone();
        let epoch = client.epoch();
        cx.spawn(async move |this, cx| {
            if let Some(prompt) = prompt {
                let approved = prompt.await;
                let proceed = this
                    .update(cx, |this, cx| {
                        if this.library_state.active_epoch() != Some(epoch)
                            || !this
                                .ai_chat
                                .active
                                .as_ref()
                                .is_some_and(|request| request.same_request(&active))
                        {
                            return false;
                        }
                        this.ai_chat.waiting_for_consent = false;
                        if !approved {
                            active.cancel();
                            this.update_ai_exchange(&active, cx, |message| {
                                message.answer = "Request wasn’t sent.".into();
                            });
                            this.ai_chat.active = None;
                        }
                        cx.notify();
                        approved
                    })
                    .unwrap_or(false);
                if !proceed {
                    return;
                }
            }
            let external = provider.is_some();
            let result = background
                .spawn(async move {
                    match provider {
                        Some(provider) => client.external_chat(
                            &snapshot,
                            request,
                            &provider,
                            ExternalConsent::Granted,
                            &retrieval,
                        ),
                        None => client.local_chat(&snapshot, request, &retrieval),
                    }
                })
                .await;
            match result {
                Ok(answer) => {
                    let mut characters = answer.text.chars().peekable();
                    while characters.peek().is_some() && !active.is_cancelled() {
                        let chunk = characters
                            .by_ref()
                            .take(if external { 96 } else { 48 })
                            .collect::<String>();
                        let accepted = this
                            .update(cx, |this, cx| {
                                if this.library_state.active_epoch() != Some(epoch) {
                                    return false;
                                }
                                let applied = this.update_ai_exchange(&active, cx, |message| {
                                    message.answer.push_str(&chunk)
                                });
                                if applied {
                                    active.record_response(chunk.chars().count());
                                }
                                applied
                            })
                            .unwrap_or(false);
                        if !accepted {
                            return;
                        }
                        if !external {
                            background.timer(Duration::from_millis(8)).await;
                        }
                    }
                    let _ = this.update(cx, |this, cx| {
                        let cited = answer.citations.len();
                        let unsupported = answer.unsupported_citation_handles.len();
                        if this.update_ai_exchange(&active, cx, |message| {
                            message.citations = answer.citations;
                            message.unsupported_citation_handles =
                                answer.unsupported_citation_handles;
                        }) {
                            active.complete(cited, unsupported);
                            this.ai_chat.active = None;
                        }
                    });
                }
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        if this.update_ai_exchange(&active, cx, |message| {
                            message.answer = format!("{error:#}")
                        }) {
                            active.fail();
                            this.ai_chat.active = None;
                        }
                    });
                }
            }
        })
        .detach();
        cx.notify();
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
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button(
                            "ai-audit-toggle",
                            if self.ai_chat.show_audit {
                                "Back to chat"
                            } else {
                                "Audit"
                            },
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ai_chat.show_audit = !this.ai_chat.show_audit;
                            cx.notify();
                        })),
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
                "Open a library to use Castle chat."
            } else if self.ai_chat.external_provider.is_some() {
                "OpenAI Codex · Confirm before sending"
            } else {
                "Local retrieval · Sources stay on this device"
            }));
        if self.ai_chat.show_audit {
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
            if self.ai_chat.waiting_for_consent {
                "Waiting for approval…"
            } else if self
                .ai_chat
                .messages
                .last()
                .is_some_and(|message| message.answer.is_empty())
            {
                "Preparing sources…"
            } else {
                "Writing response…"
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
                messages.child(div().text_sm().text_color(rgb(MUTED)).child(
                    if self.ai_chat.search_library {
                        "Ask a question about your library."
                    } else {
                        "Attach a note or turn on library search to answer from your notes."
                    },
                ))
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
                                    .id(("ai-citation", citation_index))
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
            .when(busy, |row| {
                row.child(
                    button("ai-cancel", "Cancel").on_click(cx.listener(|this, _, _, cx| {
                        this.ai_chat.cancel();
                        cx.notify();
                    })),
                )
            })
            .when(available && !busy, |row| {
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

fn external_scope(request: &ChatRequest) -> String {
    let mut question = request.question.chars();
    let mut preview = question.by_ref().take(419).collect::<String>();
    if question.next().is_some() {
        preview.push('…');
    }
    let search = if request.search_library {
        format!("Search Castle for up to {MAX_CHAT_SOURCES} relevant note excerpts.")
    } else {
        "Library search is off.".into()
    };
    format!(
        "“{preview}”\n\nAttached notes: {}.\n{search}\n\nCastle will send this message, selected note titles, and up to {MAX_CHAT_CONTEXT_BYTES} bytes of note excerpts.",
        request.attached_note_ids.len(),
    )
}

#[cfg(target_os = "macos")]
fn confirm_external_chat(
    window: &mut Window,
    _: &mut Context<CastleApp>,
    detail: &str,
) -> impl Future<Output = bool> + use<> {
    use std::ffi::{CString, c_char, c_void};

    use futures_channel::oneshot;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    unsafe extern "C" {
        fn castle_confirm_external_chat(
            host_view: *mut c_void,
            detail: *const c_char,
            callback: unsafe extern "C" fn(*mut c_void, bool),
            context: *mut c_void,
        );
    }
    unsafe extern "C" fn finish(context: *mut c_void, approved: bool) {
        // AppKit completes the sheet once, or rejects it immediately without a host window.
        let sender = unsafe { Box::from_raw(context.cast::<oneshot::Sender<bool>>()) };
        let _ = sender.send(approved);
    }
    let (sender, receiver) = oneshot::channel();
    if let Ok(handle) = HasWindowHandle::window_handle(window)
        && let RawWindowHandle::AppKit(handle) = handle.as_raw()
        && let Ok(detail) = CString::new(detail)
    {
        let context = Box::into_raw(Box::new(sender)).cast();
        unsafe {
            castle_confirm_external_chat(handle.ns_view.as_ptr(), detail.as_ptr(), finish, context);
        }
    }
    async move { receiver.await.unwrap_or(false) }
}

#[cfg(not(target_os = "macos"))]
fn confirm_external_chat(
    window: &mut Window,
    cx: &mut Context<CastleApp>,
    detail: &str,
) -> impl Future<Output = bool> + use<> {
    use gpui::{PromptButton, PromptLevel};

    let reply = window.prompt(
        PromptLevel::Warning,
        "Send this message to OpenAI Codex?",
        Some(detail),
        &[PromptButton::cancel("Cancel"), PromptButton::new("Send")],
        cx,
    );
    async move { reply.await.ok() == Some(1) }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        };
        let detail = external_scope(&request);
        assert!(detail.contains("Attached notes: 1."));
        assert!(detail.contains("Library search is off."));
        assert!(detail.contains("…"));
        assert!(!detail.contains("excluded tail"));
        assert!(!detail.contains("notes/quiet"));
        request.search_library = true;
        assert!(external_scope(&request).contains("up to 8 relevant note excerpts"));
    }
}

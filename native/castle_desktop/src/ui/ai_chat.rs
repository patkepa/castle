use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use castle_runtime::{ChatCitation, ChatRequest};
use gpui::{
    Context, Div, Entity, Focusable, FontWeight, ScrollHandle, Stateful, Window, div, prelude::*,
    px, rgb,
};

use super::{
    CastleApp,
    actions::{OpenSelected, SubmitAiChat},
    library_creation::button,
    text_input::{TextInput, TextInputKind},
};
use crate::{route::Route, theme::*};

pub(super) struct AiChat {
    pub(super) open: bool,
    draft: Entity<TextInput>,
    attached: Vec<(String, String)>,
    search_library: bool,
    messages: Vec<Exchange>,
    active: Option<Arc<AtomicBool>>,
    scroll: ScrollHandle,
}

struct Exchange {
    question: String,
    answer: String,
    citations: Vec<ChatCitation>,
}

impl AiChat {
    pub(super) fn new(cx: &mut Context<CastleApp>) -> Self {
        let draft = cx.new(|cx| TextInput::new(cx, TextInputKind::Editor, "Ask your Castle…"));
        cx.observe(&draft, |_, _, cx| cx.notify()).detach();
        Self {
            open: false,
            draft,
            attached: Vec::new(),
            search_library: false,
            messages: Vec::new(),
            active: None,
            scroll: ScrollHandle::new(),
        }
    }

    fn cancel(&mut self) {
        if let Some(active) = self.active.take() {
            active.store(true, Ordering::Release);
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
        self.cancel();
        self.open = false;
        self.attached.clear();
        self.messages.clear();
        self.search_library = false;
        self.scroll = ScrollHandle::new();
        self.draft.update(cx, |draft, cx| draft.clear(cx));
    }
}

impl Drop for AiChat {
    fn drop(&mut self) {
        if let Some(active) = &self.active {
            active.store(true, Ordering::Release);
        }
    }
}

impl CastleApp {
    pub(super) fn toggle_ai_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_ai_chat(window, cx) {
            return;
        }
        if self.library_chooser_visible || self.search_palette.is_some() {
            return;
        }
        self.close_view_settings(window, cx);
        self.ai_chat.open = true;
        window.focus(&self.ai_chat.draft.focus_handle(cx));
        cx.notify();
    }

    pub(super) fn close_ai_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.ai_chat.open {
            return false;
        }
        self.ai_chat.open = false;
        self.focus_shell(window);
        cx.notify();
        true
    }

    fn start_ai_chat(&mut self, _: &SubmitAiChat, _: &mut Window, cx: &mut Context<Self>) {
        if !self.ai_chat.open || self.ai_chat.active.is_some() || self.search_palette.is_some() {
            return;
        }
        let question = self.ai_chat.draft.read(cx).text().trim().to_owned();
        let (Some(client), Some(snapshot)) =
            (self.client.clone(), self.library_state.snapshot().cloned())
        else {
            return;
        };
        if question.is_empty() {
            return;
        }
        let current_note_id = match &self.route {
            Route::Note(id) if self.ai_chat.search_library && snapshot.note_by_id(id).is_some() => {
                Some(id.clone())
            }
            _ => None,
        };
        let request = ChatRequest {
            question: question.clone(),
            current_note_id,
            attached_note_ids: self.ai_chat.attached.drain(..).map(|(id, _)| id).collect(),
            search_library: std::mem::take(&mut self.ai_chat.search_library),
        };
        self.ai_chat.draft.update(cx, |draft, cx| draft.clear(cx));
        self.ai_chat.messages.push(Exchange {
            question,
            answer: String::new(),
            citations: Vec::new(),
        });
        self.ai_chat.scroll.scroll_to_bottom();
        let active = Arc::new(AtomicBool::new(false));
        self.ai_chat.active = Some(active.clone());
        let background = cx.background_executor().clone();
        let retrieval = active.clone();
        let epoch = client.epoch();
        cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move { client.local_chat(&snapshot, request, &retrieval) })
                .await;
            match result {
                Ok(answer) => {
                    let mut characters = answer.text.chars().peekable();
                    while characters.peek().is_some() && !active.load(Ordering::Acquire) {
                        let chunk = characters.by_ref().take(48).collect::<String>();
                        let accepted = this
                            .update(cx, |this, cx| {
                                if this.library_state.active_epoch() != Some(epoch) {
                                    return false;
                                }
                                this.update_ai_exchange(&active, cx, |message| {
                                    message.answer.push_str(&chunk)
                                })
                            })
                            .unwrap_or(false);
                        if !accepted {
                            return;
                        }
                        background.timer(Duration::from_millis(8)).await;
                    }
                    let _ = this.update(cx, |this, cx| {
                        if this.update_ai_exchange(&active, cx, |message| {
                            message.citations = answer.citations
                        }) {
                            this.ai_chat.active = None;
                        }
                    });
                }
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        if this.update_ai_exchange(&active, cx, |message| {
                            message.answer = format!("{error:#}")
                        }) {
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
        active: &Arc<AtomicBool>,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut Exchange),
    ) -> bool {
        if !self
            .ai_chat
            .active
            .as_ref()
            .is_some_and(|request| Arc::ptr_eq(request, active))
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

    pub(super) fn render_ai_chat_trigger(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        self.chrome_button("chat", "Castle AI")
            .tab_index(0)
            .focus(|button| button.bg(rgb(RAISED)))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_ai_chat(window, cx)))
    }

    pub(super) fn render_ai_chat(&self, cx: &mut Context<Self>) -> Div {
        let current_note = match &self.route {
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
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Castle chat"))
            .child(button("close-ai-chat", "Close").on_click(cx.listener(
                |this, _, window, cx| {
                    this.close_ai_chat(window, cx);
                },
            )));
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
            .w(px(440.))
            .max_w(gpui::relative(0.94))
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
            .child(div().text_xs().text_color(rgb(MUTED)).child(if available {
                "Local retrieval · Sources stay on this device"
            } else {
                "Open a library to use Castle chat."
            }))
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
                        } else if selected.len() < 10 {
                            selected.push((id.clone(), title.clone()));
                        }
                        cx.notify();
                    },
                )))
            })
            .when(!self.ai_chat.attached.is_empty(), |panel| {
                panel.child(attachments)
            })
            .child(
                div()
                    .h(px(76.))
                    .flex_none()
                    .child(self.ai_chat.draft.clone()),
            )
            .child(self.render_ai_controls(available, cx));
        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_end()
            .pt(px(48.))
            .child(
                div()
                    .id("ai-chat-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_ai_chat(window, cx);
                    })),
            )
            .child(panel)
    }

    fn render_ai_messages(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let status = self.ai_chat.active.is_some().then(|| {
            if self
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
                messages.child(
                    div().text_sm().text_color(rgb(MUTED)).child(
                        "Attach a note or turn on library search to answer from your notes.",
                    ),
                )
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
                                        "[C{}] {} · lines {}–{}",
                                        citation_index + 1,
                                        citation.title,
                                        citation.start_line,
                                        citation.end_line,
                                    ))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.close_ai_chat(window, cx);
                                        this.follow_reader_route(
                                            Route::Note(note_id.clone()),
                                            None,
                                            window,
                                            cx,
                                        );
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
                    }),
            )
            .when_some(status, |messages, status| {
                messages.child(div().text_xs().text_color(rgb(MUTED)).child(status))
            })
    }

    fn render_ai_controls(&self, available: bool, cx: &mut Context<Self>) -> Div {
        let busy = self.ai_chat.active.is_some();
        let search = if self.ai_chat.search_library {
            "Library search on"
        } else {
            "Library search off"
        };
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(
                button("ai-search-library", search).on_click(cx.listener(|this, _, _, cx| {
                    this.ai_chat.search_library = !this.ai_chat.search_library;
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
                        this.ai_chat.cancel();
                        this.ai_chat.messages.clear();
                        cx.notify();
                    },
                )))
            })
    }
}

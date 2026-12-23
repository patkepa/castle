use super::{CastleApp, Connection, Key, Operation, store::AccountRow};
use crate::{
    theme::*,
    ui::controls::{button, toolbar_button},
};
use gpui::{Context, Div, Entity, FontWeight, Stateful, div, prelude::*, rgb};
use gpui_kit::component::{
    Selectable, Sizable,
    input::{Input, InputState},
};

fn caption(text: impl Into<gpui::SharedString>) -> Div {
    div().text_xs().text_color(rgb(MUTED)).child(text.into())
}
fn actions() -> Div {
    div().flex().flex_wrap().gap_1().items_center()
}
fn heading(text: &'static str) -> Div {
    div()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}
fn section() -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap_2()
        .border_t_1()
        .border_color(rgb(LINE))
        .pt_3()
}

impl CastleApp {
    fn manage_usage(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        button("ai-usage", "Manage usage")
            .on_click(cx.listener(|_, _, _, cx| cx.open_url("https://chatgpt.com/settings/usage")))
    }

    pub(in crate::ui::ai_chat) fn render_ai_settings(
        &self,
        input: &Entity<InputState>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let account = &self.ai_chat.account;
        let summary = &account.summary;
        let panel = div()
            .id("ai-account")
            .flex()
            .flex_col()
            .gap_3()
            .min_h_0()
            .overflow_y_scroll()
            .when_some(account.message.clone(), |panel, message| {
                panel.child(div().text_sm().child(message))
            });
        if account.busy {
            return panel.when(account.login.is_some(), |panel| {
                panel
                    .child(caption(
                        "Sign in through your browser, then return to Castle.",
                    ))
                    .child(
                        actions().child(button("ai-cancel-login", "Cancel sign-in").on_click(
                            cx.listener(|this, _, window, cx| this.toggle_ai_settings(window, cx)),
                        )),
                    )
            });
        }
        if !account.loaded {
            return panel.child(
                actions().child(
                    button("ai-reload-key", "Retry Keychain")
                        .on_click(cx.listener(|this, _, _, cx| this.load_chat_key(cx))),
                ),
            );
        }
        if summary.welcome {
            let proceed =
                button("ai-welcome", "Continue").on_click(cx.listener(|this, _, _, cx| {
                    this.update_chat_key(Operation::DismissWelcome, cx)
                }));
            return panel
                .child(heading("Using your ChatGPT plan"))
                .child(div().text_sm().child(
                    "Eligible requests in Castle use your ChatGPT plan or credits. You can review usage and set limits in ChatGPT settings.",
                ))
                .child(actions().child(proceed).child(self.manage_usage(cx)));
        }
        let connect = button("ai-chatgpt", "Continue with ChatGPT")
            .on_click(cx.listener(|this, _, _, cx| this.sign_in_chatgpt(None, cx)));
        let plan = div()
            .flex()
            .flex_col()
            .gap_2()
            .flex_none()
            .child(heading("ChatGPT plan"))
            .child(caption(
                "Use your ChatGPT plan or credits for eligible requests.",
            ))
            .children(
                summary
                    .accounts
                    .iter()
                    .enumerate()
                    .map(|(i, row)| self.chatgpt_row(i, row, cx)),
            )
            .child(
                actions()
                    .child(connect)
                    .when(!summary.accounts.is_empty(), |row| {
                        row.child(self.manage_usage(cx))
                    }),
            );
        let local = section()
            .child(heading("Local retrieval"))
            .child(caption(
                "Search this library on your device without an account.",
            ))
            .when(summary.active.is_some(), |panel| {
                let button = button("ai-local", "Use local retrieval").on_click(
                    cx.listener(|this, _, _, cx| this.update_chat_key(Operation::Select(None), cx)),
                );
                panel.child(actions().child(button))
            });
        panel
            .child(plan)
            .child(self.api_section(input, cx))
            .child(local)
            .child(caption(
                "Castle saves credentials in Apple Keychain. You review each question before it leaves this device.",
            ))
    }

    fn api_section(&self, input: &Entity<InputState>, cx: &mut Context<Self>) -> Div {
        let account = &self.ai_chat.account;
        let key = account.key;
        let saved = account.summary.saved(key);
        let active = account.provider() == Some(&Connection::Api(key));
        let options = [(Key::OpenAi, "ai-openai"), (Key::Anthropic, "ai-anthropic")];
        let picker = actions().children(options.into_iter().map(|(choice, id)| {
            button(id, choice.label())
                .selected(choice == key)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.ai_chat.account.key != choice {
                        this.edit_api_key(choice, window, cx);
                    }
                }))
        }));
        let billing = match key {
            Key::OpenAi => "OpenAI bills API requests and web searches separately from ChatGPT.",
            Key::Anthropic => {
                "Claude requires an Anthropic API key. Anthropic bills API requests and web searches separately from Claude subscriptions."
            }
        };
        let save = button(
            "ai-save-key",
            if saved { "Replace key" } else { "Save key" },
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(input) = &this.ai_chat.account.input {
                let value = input.read(cx).value().to_string();
                this.update_chat_key(Operation::Save(key, value), cx);
            }
        }));
        let controls = actions()
            .when(saved && !active, |row| {
                row.child(button("ai-use-key", "Use saved key").on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.update_chat_key(Operation::Select(Some(Connection::Api(key))), cx)
                    },
                )))
            })
            .child(save)
            .when(saved, |row| {
                row.child(button("ai-forget-key", "Forget key").on_click(cx.listener(
                    move |this, _, _, cx| this.update_chat_key(Operation::Forget(key), cx),
                )))
            });
        let field = Input::new(input)
            .id("ai-api-key")
            .aria_label(key.label())
            .small()
            .bg(rgb(PANEL));
        section()
            .child(heading("API keys"))
            .child(picker)
            .child(caption(billing))
            .child(div().key_context("CastleTextInput").child(field))
            .child(controls)
    }

    fn chatgpt_row(&self, i: usize, row: &AccountRow, cx: &mut Context<Self>) -> Div {
        let choice = Connection::ChatGpt(row.id.clone());
        let active = self.ai_chat.account.provider() == Some(&choice);
        let id = row.id.clone();
        let sign_out = id.clone();
        let remove = id.clone();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_sm().child(row.label.clone()))
            .child(caption(format!(
                "{}{}",
                if active { "Active · " } else { "" },
                row.model.as_deref().unwrap_or("Signed out")
            )))
            .child(
                actions()
                    .when(row.model.is_some() && !active, |bar| {
                        bar.child(
                            toolbar_button(("ai-use-plan", i))
                                .label("Use account")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.update_chat_key(
                                        Operation::Select(Some(choice.clone())),
                                        cx,
                                    )
                                })),
                        )
                    })
                    .child(
                        toolbar_button(("ai-reconnect", i))
                            .label(if row.model.is_some() {
                                "Reconnect"
                            } else {
                                "Sign in"
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.sign_in_chatgpt(Some(id.clone()), cx)
                            })),
                    )
                    .when(row.model.is_some(), |bar| {
                        bar.child(toolbar_button(("ai-logout", i)).label("Sign out").on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.update_chat_key(
                                    Operation::Disconnect {
                                        id: sign_out.clone(),
                                        forget: false,
                                    },
                                    cx,
                                )
                            }),
                        ))
                    })
                    .when(row.model.is_none(), |bar| {
                        bar.child(
                            toolbar_button(("ai-remove", i))
                                .label("Forget account")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.update_chat_key(
                                        Operation::Disconnect {
                                            id: remove.clone(),
                                            forget: true,
                                        },
                                        cx,
                                    )
                                })),
                        )
                    }),
            )
    }
}

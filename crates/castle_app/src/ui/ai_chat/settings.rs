use castle_runtime::RigProvider;
use gpui::{Context, Div, Entity, Focusable, Stateful, Window, div, prelude::*, rgb};
use gpui_kit::component::{
    Sizable,
    input::{Input, InputState},
};

use super::{CastleApp, button, switch};
use crate::theme::*;

#[derive(Default)]
pub(super) struct Account {
    pub(super) input: Option<Entity<InputState>>,
    pub(super) busy: bool,
    loaded: bool,
    enabled: bool,
    provider: Option<RigProvider>,
    message: Option<&'static str>,
}

impl Account {
    pub(super) fn provider(&self) -> Option<&RigProvider> {
        self.provider.as_ref().filter(|_| self.enabled)
    }

    pub(super) fn status(&self) -> &'static str {
        if self.busy {
            "Accessing Keychain…"
        } else if self.provider().is_some() {
            "OpenAI via Rig · Confirm before sending"
        } else if self.message.is_some() && !self.loaded {
            "Local retrieval · Check AI settings for a Keychain error."
        } else {
            "Local retrieval · Sources stay on this device"
        }
    }
}

enum Operation {
    Load,
    Save(String),
    Forget,
}

type Result = std::result::Result<Option<RigProvider>, &'static str>;

#[cfg(all(target_vendor = "apple", not(test)))]
fn keychain(operation: Operation) -> Result {
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };
    const SERVICE: &str = "Castle AI";
    const ACCOUNT: &str = "OpenAI";
    const NOT_FOUND: i32 = -25300; // errSecItemNotFound
    let invalid = "Enter an OpenAI API key starting with sk-.";
    match operation {
        Operation::Load => match get_generic_password(SERVICE, ACCOUNT) {
            Ok(bytes) => {
                let key = std::str::from_utf8(&bytes).map_err(|_| invalid)?;
                RigProvider::new(key).map(Some).map_err(|_| invalid)
            }
            Err(error) if error.code() == NOT_FOUND => Ok(None),
            Err(_) => Err("Couldn’t read Keychain. Unlock it and try again."),
        },
        Operation::Save(key) => {
            let provider = RigProvider::new(&key).map_err(|_| invalid)?;
            set_generic_password(SERVICE, ACCOUNT, key.trim().as_bytes())
                .map_err(|_| "Couldn’t save the API key to Keychain.")?;
            Ok(Some(provider))
        }
        Operation::Forget => match delete_generic_password(SERVICE, ACCOUNT) {
            Ok(()) => Ok(None),
            Err(error) if error.code() == NOT_FOUND => Ok(None),
            Err(_) => Err("Couldn’t remove the saved key from Keychain."),
        },
    }
}

// UI tests must never touch a developer's real credentials.
#[cfg(test)]
fn keychain(operation: Operation) -> Result {
    match operation {
        Operation::Save(key) => RigProvider::new(&key).map(Some).map_err(|_| "Invalid key."),
        _ => Ok(None),
    }
}

#[cfg(all(not(target_vendor = "apple"), not(test)))]
fn keychain(operation: Operation) -> Result {
    match operation {
        Operation::Save(_) => Err("This build does not support Apple Keychain."),
        _ => Ok(None),
    }
}

impl CastleApp {
    pub(in crate::ui) fn load_chat_key(&mut self, cx: &mut Context<Self>) {
        if !self.ai_chat.account.loaded {
            self.update_chat_key(Operation::Load, cx);
        }
    }

    fn update_chat_key(&mut self, operation: Operation, cx: &mut Context<Self>) {
        let account = &mut self.ai_chat.account;
        if account.busy || self.ai_chat.active.is_some() {
            return;
        }
        account.busy = true;
        account.message = None;
        let editing = !matches!(operation, Operation::Load);
        let work = cx
            .background_executor()
            .spawn(async move { keychain(operation) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                let account = &mut this.ai_chat.account;
                account.busy = false;
                match result {
                    Ok(provider) => {
                        account.loaded = true;
                        account.enabled = provider.is_some();
                        account.provider = provider;
                        if editing {
                            account.input = None;
                        }
                        this.ai_chat.reset_scope();
                    }
                    Err(message) => account.message = Some(message),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn toggle_ai_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ai_chat.account.input.take().is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("sk-…"));
            window.focus(&input.focus_handle(cx), cx);
            self.ai_chat.account.input = Some(input);
            self.ai_chat.show_audit = false;
        } else {
            window.focus(&self.ai_chat.draft.focus_handle(cx), cx);
        }
        cx.notify();
    }

    pub(super) fn render_ai_settings(
        &self,
        input: &Entity<InputState>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let account = &self.ai_chat.account;
        let saved = account.provider.is_some();
        let panel = div()
            .id("ai-account")
            .flex()
            .flex_col()
            .gap_3()
            .min_h_0()
            .overflow_y_scroll()
            .child(div().text_sm().child("OpenAI API key"))
            .child(div().text_xs().text_color(rgb(MUTED)).child(
                "Castle stores your key in Apple Keychain. OpenAI bills API usage to your account, including web searches. Each question needs your approval."
            ))
            .child(div().key_context("CastleTextInput").child(
                Input::new(input).id("ai-api-key").aria_label("OpenAI API key").small().bg(rgb(PANEL))
            ))
            .when_some(account.message, |panel, message| panel.child(div().text_sm().child(message)));
        if account.busy {
            return panel;
        }
        let save = button(
            "ai-save-key",
            if saved { "Replace key" } else { "Save key" },
        )
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(input) = &this.ai_chat.account.input {
                let key = input.read(cx).value().to_string();
                this.update_chat_key(Operation::Save(key), cx);
            }
        }));
        let actions = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(save)
            .when(saved, |row| {
                row.child(button("ai-forget-key", "Forget key").on_click(
                    cx.listener(|this, _, _, cx| this.update_chat_key(Operation::Forget, cx)),
                ))
            })
            .when(!account.loaded, |row| {
                row.child(
                    button("ai-reload-key", "Retry Keychain")
                        .on_click(cx.listener(|this, _, _, cx| this.load_chat_key(cx))),
                )
            });
        panel.child(actions).when(saved, |panel| {
            panel.child(
                switch("ai-enabled", "Use OpenAI", account.enabled).on_change(cx.listener(
                    |this, enabled: &bool, _, cx| {
                        this.ai_chat.account.enabled = *enabled;
                        this.ai_chat.reset_scope();
                        cx.notify();
                    },
                )),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::form_factor::FormFactor;
    use castle_app::SessionLauncher;
    use castle_runtime::{ChatOutcome, LibrarySession, LibrarySessionOptions, RuntimeEvent};
    use gpui::{px, size};
    use gpui_kit::test::TestWindowExt;
    use std::{fs, path::Path, time::Duration};

    #[gpui::test]
    fn key_controls_and_cancelled_consent_work_in_both_layouts(cx: &mut gpui::TestAppContext) {
        cx.update(crate::theme::init_kit);
        cx.update(crate::ui::bind_keys);
        for layout in [FormFactor::Desktop, FormFactor::Phone] {
            let temp = tempfile::tempdir().unwrap();
            let library = temp.path().join("library");
            let cache = temp.path().join("cache");
            let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            fs::create_dir_all(library.join("notes")).unwrap();
            fs::write(library.join("notes/plan.md"), "# Plan\n").unwrap();
            let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
                crate::ui::import_test_project(&library),
                &repo,
                &cache,
            ));
            let ready = loop {
                let event = events.recv_timeout(Duration::from_secs(30)).unwrap();
                if matches!(event, RuntimeEvent::LibraryReady { .. }) {
                    break event;
                }
            };
            let mut handle = None;
            let (_, cx) = cx.add_window_view(|window, cx| {
                let app = cx.new(|cx| {
                    let mut app = CastleApp::with_layout(
                        SessionLauncher::new(&repo, &cache),
                        Ok(vec![]),
                        Ok(None),
                        layout,
                        cx,
                    );
                    app.library_chooser_visible = false;
                    app.library_state.activate(session.epoch());
                    app.library_state.apply(ready);
                    app.client = Some(session.client());
                    app.toggle_ai_chat(window, cx);
                    app
                });
                handle = Some(app.clone());
                gpui_kit::base::Root::new(app, window, cx)
            });
            let app = handle.unwrap();
            cx.simulate_resize(size(
                px(if layout.is_phone() { 390. } else { 1024. }),
                px(820.),
            ));
            let click = |cx: &mut gpui::VisualTestContext, id: &'static str| {
                cx.run_until_parked();
                cx.update(|window, cx| {
                    window.render_frame(cx);
                    window.click(id, cx);
                });
                cx.run_until_parked();
            };
            click(cx, "ai-settings");
            cx.update(|window, cx| {
                app.update(cx, |this, cx| {
                    let account = &this.ai_chat.account;
                    assert!(account.loaded && account.provider().is_none());
                    account.input.as_ref().unwrap().update(cx, |input, cx| {
                        input.set_value("sk-fake-test-key", window, cx);
                    });
                })
            });
            click(cx, "ai-save-key");
            cx.update(|_, cx| {
                app.update(cx, |this, cx| {
                    let chat = &this.ai_chat;
                    assert!(chat.account.provider().is_some() && chat.account.input.is_none());
                    assert!(!chat.search_library && !chat.web_search);
                    chat.draft
                        .update(cx, |draft, cx| draft.set_text("My question", cx));
                })
            });
            click(cx, "ai-search-web");
            click(cx, "ai-send");
            cx.update(|_, cx| {
                app.update(cx, |this, _| {
                    let (request, _) = this.ai_chat.review.as_ref().unwrap();
                    assert!(request.web_search && !request.search_library);
                })
            });
            click(cx, "ai-deny");
            cx.update(|_, cx| {
                app.update(cx, |this, cx| {
                    let chat = &this.ai_chat;
                    assert_eq!(chat.draft.read(cx).text(), "My question");
                    assert!(chat.active.is_none() && chat.messages.is_empty());
                    let entry = &chat.audit.entries()[0];
                    assert_eq!(entry.outcome, ChatOutcome::Cancelled);
                    assert!(!entry.external_dispatch);
                })
            });
            click(cx, "ai-settings");
            click(cx, "ai-enabled");
            cx.update(|_, cx| {
                app.update(cx, |this, _| {
                    let chat = &this.ai_chat;
                    assert!(chat.account.provider().is_none() && chat.account.provider.is_some());
                    assert!(!chat.web_search);
                    assert_eq!(chat.search_library, chat.default_library_search);
                })
            });
            click(cx, "ai-enabled");
            click(cx, "ai-forget-key");
            cx.update(|_, cx| {
                app.update(cx, |this, _| {
                    let account = &this.ai_chat.account;
                    assert!(account.provider.is_none() && account.input.is_none());
                })
            });
            session.shutdown();
        }
    }
}

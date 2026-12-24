mod store;
mod view;

use super::CastleApp;
use gpui::{Context, Entity, Focusable, Window, prelude::*};
use gpui_kit::component::input::InputState;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
pub(super) use store::Connection;
use store::{Key, Operation, Store, Summary};

#[derive(Default)]
pub(super) struct Account {
    pub(super) input: Option<Entity<InputState>>,
    pub(super) busy: bool,
    loaded: bool,
    summary: Summary,
    key: Key,
    store: Store,
    login: Option<Arc<AtomicBool>>,
    message: Option<String>,
}

impl Account {
    pub(super) fn provider(&self) -> Option<&Connection> {
        self.summary.active.as_ref()
    }

    pub(super) fn status(&self) -> String {
        if self.login.is_some() {
            "Waiting for ChatGPT sign-in…".into()
        } else if self.busy {
            "Updating AI settings…".into()
        } else if let Some(choice) = self.provider() {
            match choice {
                Connection::ChatGpt(id) => {
                    format!("Using ChatGPT plan · {}", self.summary.plan_label(id))
                }
                _ => format!("{} · Confirm before sending", choice.kind().label()),
            }
        } else if self.message.is_some() && !self.loaded {
            "Local retrieval · Check AI settings for a Keychain error.".into()
        } else {
            "Local retrieval · Sources stay on this device".into()
        }
    }

    pub(super) fn close(&mut self) {
        if let Some(cancelled) = self.login.take() {
            cancelled.store(true, Ordering::Release);
            self.busy = false;
        }
        self.input = None;
    }
}

impl Drop for Account {
    fn drop(&mut self) {
        self.close();
    }
}

impl CastleApp {
    pub(super) fn chat_store(&self) -> Store {
        self.ai_chat.account.store.at(self.launcher.cache_root())
    }

    pub(in crate::ui) fn load_chat_key(&mut self, cx: &mut Context<Self>) {
        if !self.ai_chat.account.loaded {
            self.update_chat_key(Operation::Load, cx);
        }
    }

    fn update_chat_key(&mut self, operation: Operation, cx: &mut Context<Self>) {
        let account = &mut self.ai_chat.account;
        if account.busy || self.ai_chat.active.is_some() || self.ai_chat.review.is_some() {
            return;
        }
        account.busy = true;
        account.message = None;
        let close = matches!(
            operation,
            Operation::Save(..)
                | Operation::Forget(_)
                | Operation::DismissWelcome
                | Operation::Select(Some(_))
        );
        let store = self.chat_store();
        let work = cx
            .background_executor()
            .spawn(async move { store.apply(operation) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| this.finish_chat_settings(result, close, cx));
        })
        .detach();
        cx.notify();
    }

    fn sign_in_chatgpt(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        let account = &mut self.ai_chat.account;
        if account.busy || self.ai_chat.active.is_some() || self.ai_chat.review.is_some() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        account.busy = true;
        account.message = None;
        account.login = Some(cancel.clone());
        let store = self.chat_store();
        let executor = cx.background_executor().clone();
        let task =
            executor.spawn(async move { store.login(id.as_deref()).map(|login| (store, login)) });
        cx.spawn(async move |this, cx| {
            let result = match task.await {
                Err(error) => Err(error),
                Ok((store, login)) => {
                    if cancel.load(Ordering::Acquire) {
                        return;
                    }
                    if this
                        .update(cx, |_, cx| cx.open_url(login.browser_url()))
                        .is_err()
                    {
                        return;
                    }
                    let cancelled = cancel.clone();
                    executor
                        .spawn(async move {
                            let profile = login.finish(&cancelled)?;
                            anyhow::ensure!(
                                !cancelled.load(Ordering::Acquire),
                                "Sign-in cancelled."
                            );
                            store.apply(Operation::Connected(Box::new(profile)))
                        })
                        .await
                }
            };
            let _ = this.update(cx, |this, cx| {
                if !cancel.load(Ordering::Acquire) {
                    this.ai_chat.account.login = None;
                    this.finish_chat_settings(result, true, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn finish_chat_settings(
        &mut self,
        result: anyhow::Result<Summary>,
        close: bool,
        cx: &mut Context<Self>,
    ) {
        let account = &mut self.ai_chat.account;
        account.busy = false;
        match result {
            Ok(summary) => {
                account.loaded = true;
                account.message = summary.warning.map(str::to_owned);
                if close && !summary.welcome && summary.warning.is_none() {
                    account.close();
                }
                let changed = account.summary.active != summary.active;
                account.summary = summary;
                if changed {
                    self.ai_chat.reset_scope();
                }
            }
            Err(error) => account.message = Some(error.to_string()),
        }
        cx.notify();
    }

    pub(super) fn toggle_ai_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ai_chat.account.input.is_none() {
            let key = match self.ai_chat.account.provider() {
                Some(Connection::Api(key)) => *key,
                _ => Key::OpenAi,
            };
            self.edit_api_key(key, window, cx);
            self.ai_chat.show_audit = false;
            self.update_chat_key(Operation::Load, cx);
        } else {
            self.ai_chat.account.close();
            window.focus(&self.ai_chat.draft.focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn edit_api_key(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = match key {
            Key::OpenAi => "sk-…",
            Key::Anthropic => "sk-ant-api…",
        };
        self.ai_chat.account.input = Some(cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(placeholder)
        }));
        self.ai_chat.account.key = key;
        self.ai_chat.account.message = None;
        cx.notify();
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
        cx.update(|cx| cx.set_reduce_motion(true));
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
                    let (request, _, _) = this.ai_chat.review.as_ref().unwrap();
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
            click(cx, "ai-local");
            cx.update(|_, cx| {
                app.update(cx, |this, _| {
                    let chat = &this.ai_chat;
                    assert!(chat.account.provider().is_none() && chat.account.summary.openai);
                    assert!(!chat.web_search);
                    assert_eq!(chat.search_library, chat.default_library_search);
                })
            });
            click(cx, "ai-anthropic");
            cx.update(|window, cx| {
                app.update(cx, |this, cx| {
                    let account = &this.ai_chat.account;
                    assert_eq!(account.key, Key::Anthropic);
                    account.input.as_ref().unwrap().update(cx, |input, cx| {
                        input.set_value("sk-ant-api03-example", window, cx)
                    });
                })
            });
            click(cx, "ai-save-key");
            click(cx, "ai-settings");
            click(cx, "ai-forget-key");
            cx.update(|_, cx| {
                app.update(cx, |this, _| {
                    let account = &this.ai_chat.account;
                    assert!(
                        account.summary.openai
                            && !account.summary.anthropic
                            && account.provider().is_none()
                            && account.input.is_none()
                    );
                })
            });
            session.shutdown();
        }
    }
}

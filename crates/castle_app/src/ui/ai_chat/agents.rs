//! Separate work threads live for one open library. Switching threads never
//! changes which draft, tool approval or running request receives an event.
mod transcript;
mod view;

use castle_runtime::{
    ChatProviderKind, ChatRun, ExternalConsent,
    development::{Approval, Request, Role, Update, Workspace},
};
use gpui::{Context, Entity, Focusable, PathPromptOptions, ScrollHandle, Window, prelude::*, px};
use gpui_kit::component::input::{InputEvent, TextareaState};

use super::{CastleApp, Connection};
use crate::route::Route;

#[derive(Default)]
pub(super) struct Agents {
    threads: Vec<Thread>,
    selected: usize,
    show_list: bool,
}

struct Thread {
    role: Role,
    draft: Entity<TextareaState>,
    workspace: Option<Workspace>,
    turns: Vec<Turn>,
    scroll: ScrollHandle,
    review: Option<(Request, Connection)>,
    active: Option<ChatRun>,
    approval: Option<Approval>,
    notice: Option<String>,
    removing: bool,
}

struct Turn {
    question: String,
    provider: ChatProviderKind,
    answer: String,
    steps: Vec<Step>,
    error: Option<String>,
}

struct Step {
    label: String,
    detail: Option<String>,
    expanded: bool,
}

impl Thread {
    fn new(
        role: Role,
        workspace: Option<Workspace>,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) -> Self {
        let draft = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .soft_wrap(true)
                .submit_on_enter(true)
                .placeholder("Ask a question or describe a change…")
        });
        cx.subscribe(&draft, |_, _, event, cx| {
            if matches!(
                event,
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur
            ) {
                cx.notify();
            }
        })
        .detach();
        Self {
            role,
            draft,
            workspace,
            turns: Vec::new(),
            scroll: ScrollHandle::new(),
            review: None,
            active: None,
            approval: None,
            notice: None,
            removing: false,
        }
    }

    fn title(&self) -> String {
        self.turns.first().map_or_else(
            || "New thread".into(),
            |turn| {
                turn.question
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(80)
                    .collect()
            },
        )
    }

    fn folder(&self) -> Option<String> {
        self.workspace
            .as_ref()?
            .path()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    }

    fn request(&self, question: String) -> Request {
        Request::new(
            self.role,
            question,
            self.workspace.clone(),
            self.turns
                .iter()
                .filter(|t| t.error.is_none())
                .map(|t| (t.question.as_str(), t.answer.as_str())),
        )
    }

    fn start(&mut self, question: String, provider: ChatProviderKind, run: ChatRun) {
        self.active = Some(run);
        self.turns.push(Turn {
            question,
            provider,
            answer: String::new(),
            steps: Vec::new(),
            error: None,
        });
        self.scroll.scroll_to_bottom();
    }

    fn follow_output(&self) {
        if self.scroll.max_offset().y + self.scroll.offset().y < px(60.) {
            self.scroll.scroll_to_bottom();
        }
    }

    fn update(&mut self, event: Update) {
        let Some(turn) = self.turns.last_mut() else {
            return;
        };
        match event {
            Update::Text(text) => turn.answer.push_str(&text),
            Update::Activity { label, detail } => turn.steps.push(Step {
                label,
                detail,
                expanded: false,
            }),
            Update::Review(approval) => self.approval = Some(approval),
        }
        self.follow_output();
    }

    fn finish(&mut self, result: anyhow::Result<String>) {
        self.approval = None;
        let (Some(active), Some(turn)) = (self.active.take(), self.turns.last_mut()) else {
            return;
        };
        match result {
            Ok(answer) => {
                active.record_response(answer.chars().count());
                active.complete(0, 0);
                turn.answer = answer;
            }
            Err(error) => {
                active.fail();
                turn.error = Some(error.to_string());
            }
        }
        self.follow_output();
    }

    fn cancel(&mut self) {
        if let Some(active) = self.active.take() {
            active.cancel();
            self.approval = None;
            if let Some(turn) = self.turns.last_mut() {
                turn.error =
                    Some("Stopped. Any changes already applied remain in the folder.".into());
            }
        }
    }
}

impl Drop for Thread {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Agents {
    fn current(&self) -> &Thread {
        &self.threads[self.selected]
    }

    fn current_mut(&mut self) -> &mut Thread {
        &mut self.threads[self.selected]
    }

    fn running(&mut self, run: &ChatRun) -> Option<&mut Thread> {
        self.threads.iter_mut().find(|thread| {
            thread
                .active
                .as_ref()
                .is_some_and(|active| active.same_request(run))
        })
    }
}

impl CastleApp {
    pub(in crate::ui) fn ensure_agents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.route == Route::Agents
            && self.ai_chat.agents.threads.is_empty()
            && self.library_state.snapshot().is_some()
        {
            self.ai_chat
                .agents
                .threads
                .push(Thread::new(Role::Engineer, None, window, cx));
            self.load_chat_key(cx);
        }
    }

    pub(in crate::ui) fn agent_activity(&self) -> Option<(&'static str, u32)> {
        let threads = &self.ai_chat.agents.threads;
        if threads.iter().any(|t| t.approval.is_some()) {
            Some(("Approval needed", crate::theme::WAITING))
        } else if threads.iter().any(|t| t.active.is_some()) {
            Some(("Working", crate::theme::ACCENT))
        } else {
            None
        }
    }

    fn select_thread(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let agents = &mut self.ai_chat.agents;
        agents.current_mut().removing = false;
        agents.selected = index;
        agents.show_list = false;
        let thread = agents.current();
        if thread.review.is_none() && thread.approval.is_none() {
            window.focus(&thread.draft.focus_handle(cx), cx);
        } else {
            self.focus_shell(window, cx);
        }
        self.close_sidebar_overlay(cx);
        cx.notify();
    }

    fn new_thread(&mut self, role: Role, window: &mut Window, cx: &mut Context<Self>) {
        let agents = &mut self.ai_chat.agents;
        let workspace = agents.current().workspace.clone();
        let thread = Thread::new(role, workspace, window, cx);
        agents.threads.push(thread);
        self.select_thread(self.ai_chat.agents.threads.len() - 1, window, cx);
    }

    fn choose_role(&mut self, role: Role, window: &mut Window, cx: &mut Context<Self>) {
        let agents = &mut self.ai_chat.agents;
        if agents.current().turns.is_empty() && agents.current().review.is_none() {
            agents.current_mut().role = role;
            let selected = agents.selected;
            self.select_thread(selected, window, cx);
        } else {
            self.new_thread(role, window, cx);
        }
    }

    fn remove_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let agents = &mut self.ai_chat.agents;
        if agents.current().active.is_some() {
            return;
        }
        agents.threads.remove(agents.selected);
        if agents.threads.is_empty() {
            agents
                .threads
                .push(Thread::new(Role::Engineer, None, window, cx));
        }
        agents.selected = agents.threads.len() - 1;
        self.select_thread(self.ai_chat.agents.selected, window, cx);
    }

    fn set_agent_prompt(&self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let draft = &self.ai_chat.agents.current().draft;
        draft.update(cx, |draft, cx| {
            draft.set_value(text.to_owned(), window, cx);
            draft.set_selected_range(text.len()..text.len(), cx);
        });
        window.focus(&draft.focus_handle(cx), cx);
    }

    fn choose_agent_folder(&mut self, cx: &mut Context<Self>) {
        let thread = self.ai_chat.agents.current();
        if self.chooser_open || !thread.turns.is_empty() || thread.review.is_some() {
            return;
        }
        let draft = thread.draft.entity_id();
        self.chooser_open = true;
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose source folder".into()),
        });
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result: anyhow::Result<Option<Workspace>> = async {
                let Some(path) = selection.await??.and_then(|mut paths| paths.pop()) else {
                    return Ok(None);
                };
                executor
                    .spawn(async move { Workspace::open(&path).map(Some) })
                    .await
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                this.chooser_open = false;
                cx.notify();
                let Some(thread) = this.ai_chat.agents.threads.iter_mut().find(|t| {
                    t.draft.entity_id() == draft && t.turns.is_empty() && t.review.is_none()
                }) else {
                    return;
                };
                match result {
                    Ok(Some(folder)) => {
                        thread.workspace = Some(folder);
                        thread.notice = None;
                    }
                    Ok(None) => {}
                    Err(error) => thread.notice = Some(format!("Couldn’t open folder. {error}")),
                }
            });
        })
        .detach();
    }

    fn agent_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_ai_chat(window, cx);
        if self.ai_chat.composing() && self.ai_chat.active.is_none() {
            self.toggle_ai_settings(window, cx);
        }
    }

    fn review_agent_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let thread = self.ai_chat.agents.current();
        if thread.active.is_some()
            || thread.review.is_some()
            || self.ai_chat.account.busy
            || self.chat_visible()
            || self.chooser_open
            || self.search_palette.is_some()
        {
            return;
        }
        let question = thread.draft.read(cx).value().trim().to_owned();
        if question.is_empty() {
            return;
        }
        let Some(provider) = self.ai_chat.account.provider().cloned() else {
            self.agent_settings(window, cx);
            return;
        };
        let thread = self.ai_chat.agents.current_mut();
        if question.encode_utf16().count() > 8000 {
            thread.notice = Some("Shorten the message to 8,000 characters.".into());
        } else {
            thread.notice = None;
            thread.review = Some((thread.request(question), provider));
            self.focus_shell(window, cx);
        }
        cx.notify();
    }

    pub(in crate::ui) fn dismiss_agent_review(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let agents = &mut self.ai_chat.agents;
        if self.route != Route::Agents || agents.threads.is_empty() {
            return false;
        }
        if agents.show_list {
            agents.show_list = false;
        } else if agents.current_mut().review.take().is_none()
            && !std::mem::take(&mut agents.current_mut().removing)
        {
            return false;
        }
        window.focus(&agents.current().draft.focus_handle(cx), cx);
        cx.notify();
        true
    }

    fn dispatch_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(epoch) = self.library_state.active_epoch() else {
            return;
        };
        let thread = self.ai_chat.agents.current_mut();
        let Some((request, choice)) = thread.review.take() else {
            return;
        };
        if self.ai_chat.account.busy || self.ai_chat.account.provider() != Some(&choice) {
            thread.notice = Some("The AI connection changed. Review your message again.".into());
            cx.notify();
            return;
        }
        let active = self.ai_chat.audit.begin(choice.kind());
        thread
            .draft
            .update(cx, |draft, cx| draft.set_value("", window, cx));
        thread.start(request.question.clone(), choice.kind(), active.clone());
        window.focus(&thread.draft.focus_handle(cx), cx);
        let store = self.chat_store();
        let (send, receive) = async_channel::bounded(32);
        let run = active.clone();
        let work = cx.background_executor().spawn(async move {
            store.provider(&choice)?.run_agent(
                request,
                ExternalConsent::Granted,
                &run,
                move |event| {
                    let _ = send.send_blocking(event);
                },
            )
        });
        cx.spawn(async move |this, cx| {
            while let Ok(event) = receive.recv().await {
                let accepted = this.update(cx, |this, cx| {
                    if this.library_state.active_epoch() != Some(epoch) {
                        return false;
                    }
                    let Some(thread) = this.ai_chat.agents.running(&active) else {
                        return false;
                    };
                    thread.update(event);
                    cx.notify();
                    true
                });
                if !matches!(accepted, Ok(true)) {
                    active.cancel();
                    return;
                }
            }
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() == Some(epoch)
                    && let Some(thread) = this.ai_chat.agents.running(&active)
                {
                    thread.finish(result);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}

#[cfg(test)]
mod tests;

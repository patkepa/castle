//! Inbox actions may target a chat other than the one in the composer.
use super::{Activity, CastleApp, Coding, Thread};
use crate::ui::inbox::{Chat, ChatId};
use gpui::Context;

impl Thread {
    fn inbox_id(&self) -> Option<ChatId> {
        if self.archived {
            return None;
        }
        let request = if self.asking() {
            Some(
                self.approvals
                    .front()
                    .map(|a| a.request)
                    .or_else(|| self.questions.front().map(|q| q.request))?,
            )
        } else if self.unread && self.activity == Activity::Idle && self.last_result.is_some() {
            None
        } else {
            return None;
        };
        Some(ChatId::Local {
            key: self.key(),
            request,
        })
    }
}

impl Coding {
    pub(in crate::ui) fn inbox_ids(&self) -> impl Iterator<Item = ChatId> + '_ {
        self.threads.iter().filter_map(Thread::inbox_id)
    }

    pub(in crate::ui) fn inbox_chats(&self) -> Vec<Chat<'_>> {
        let mut chats: Vec<_> = self
            .threads
            .iter()
            .filter_map(|t| {
                let id = t.inbox_id()?;
                let result = t.last_result.unwrap_or("Done");
                let (status, detail, can_decide) = if let Some(approval) = t.approvals.front() {
                    (
                        approval.title,
                        Some(approval.detail.as_str()),
                        !approval.detail.trim().is_empty(),
                    )
                } else if let Some(question) = t.questions.front() {
                    (
                        "Needs an answer",
                        question
                            .questions
                            .get(question.answers.len())
                            .map(|q| q.text.as_str()),
                        false,
                    )
                } else {
                    (result, None, false)
                };
                let mut context = t.agent.name().to_owned();
                if let Some(folder) = t.place() {
                    context.push_str(" · ");
                    context.push_str(&folder.path().display().to_string());
                }
                Some(Chat {
                    id,
                    title: t.title(),
                    context,
                    status,
                    detail,
                    can_decide,
                })
            })
            .collect();
        chats.sort_by_key(|chat| !chat.id.pending());
        chats
    }

    pub(in crate::ui) fn dismiss_result(&mut self, key: u64) {
        if let Some(i) = self.chat_index(key) {
            let thread = &mut self.threads[i];
            if !thread.waiting() && thread.activity == Activity::Idle {
                thread.unread = false;
            }
        }
    }
}

impl CastleApp {
    pub(in crate::ui) fn decide_inbox_request(
        &mut self,
        id: &ChatId,
        allow: bool,
        cx: &mut Context<Self>,
    ) {
        let ChatId::Local {
            key,
            request: Some(request),
        } = id
        else {
            return;
        };
        let sent = self.coding.chat_index(*key).is_some_and(|index| {
            let t = &self.coding.threads[index];
            !t.archived
                && t.inbox_id().as_ref() == Some(id)
                && self.decide_thread(index, *request, allow)
        });
        self.inbox.error = (!sent).then_some("Couldn’t send that decision. Check the chat.");
        cx.notify();
    }
}

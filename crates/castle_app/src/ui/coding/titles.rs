//! A new local conversation gets one title after its first successful turn.
//! The existing first-line label stays visible until a suggestion is ready.
use super::*;
use castle_runtime::ai::{Ai, Consent, Task, ThreadTitle, cli::TaskModel};

pub(super) fn excerpt(text: &str, bytes: usize) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text[..text.floor_char_boundary(bytes)].to_owned())
}

pub(super) struct Request {
    agent: Agent,
    generation: u64,
    owner: String,
    key: Key,
    id: String,
    pub(super) prompt: String,
    pub(super) response: Option<String>,
}

impl Coding {
    pub(super) fn request_title(
        &mut self,
        index: usize,
        prompt: String,
        cx: &mut Context<CastleApp>,
    ) {
        let thread = &self.threads[index];
        let backend = self.backend(thread.agent);
        let (Some(id), Some(owner), [turn]) = (&thread.id, &backend.owner, thread.turns.as_slice())
        else {
            return;
        };
        if !backend.ready()
            || thread.title.is_some()
            || thread.archived
            || thread.renaming.is_some()
            || thread.title_task.is_some()
            || backend.preferences.names.contains_key(id)
        {
            return;
        }
        let Ok(model) = TaskModel::new(ThreadTitle::PROFILE, thread.agent, owner, &backend.models)
        else {
            return;
        };
        let response = turn
            .items
            .iter()
            .rev()
            .find_map(|item| match &item.content {
                Content::Message(text) => excerpt(text, 1_500),
                _ => None,
            });
        let request = Request {
            agent: thread.agent,
            generation: backend.generation,
            owner: owner.clone(),
            key: thread.key(),
            id: id.clone(),
            prompt,
            response,
        };
        // Headless tests must never start either CLI.
        #[cfg(test)]
        if backend.client.is_none() {
            self.title_requests.push(request);
            return;
        }
        if self.ai.is_none() {
            self.ai = Ai::new().ok();
        }
        let Some(ai) = self.ai.clone() else { return };
        self.threads[index].title_task = Some(cx.spawn(async move |this, cx| {
            let task = ThreadTitle {
                prompt: &request.prompt,
                response: request.response.as_deref(),
            };
            // Only the just-completed exchange goes to that same signed-in CLI.
            let result = ai.run(&model, Consent::Granted, task).await;
            let _ = this.update(cx, |app, cx| {
                app.coding.finish_title(request, result.ok(), cx);
            });
        }));
    }

    pub(super) fn finish_title(
        &mut self,
        request: Request,
        title: Option<String>,
        cx: &mut Context<CastleApp>,
    ) {
        let Some(index) = self.chat_index(request.key) else {
            return;
        };
        let backend = self.backend(request.agent);
        let thread = &self.threads[index];
        if thread.agent != request.agent
            || thread.id.as_ref() != Some(&request.id)
            || backend.generation != request.generation
            || backend.owner.as_ref() != Some(&request.owner)
            || !backend.ready()
        {
            return;
        }
        let named = backend.preferences.names.contains_key(&request.id);
        let thread = &mut self.threads[index];
        thread.title_task = None;
        let Some(title) = title else { return };
        if named
            || thread.title.is_some()
            || thread.renaming.is_some()
            || thread.archived
            || thread.activity == Activity::Archiving
        {
            return;
        }
        thread.title = Some(title.clone());
        self.backend_mut(request.agent)
            .remember_title(&request.id, &title);
        self.dirty = true;
        cx.notify();
    }
}

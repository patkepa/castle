//! Restore the sidebar as each local agent identifies its account.
use super::*;

impl OpenChat {
    fn apply(
        &self,
        thread: &mut Thread,
        drafts: &mut Vec<Draft>,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) {
        thread.unread = self.unread;
        thread.last_result = ["Done", "Failed", "Stopped"]
            .into_iter()
            .find(|&result| self.last_result.as_deref() == Some(result));
        let drafts = drafts.extract_if(.., |draft| {
            draft.position == Some(self.position)
                && draft.id == self.id
                && draft.path.as_ref() == Some(&self.path)
        });
        for draft in drafts {
            if draft.queued {
                thread.queue_paused = true;
                thread.queue.push_back(draft.message);
            } else {
                thread.options = draft.message.options;
                thread.set_draft(draft.message.prompt, window, cx);
            }
        }
    }
}

impl Coding {
    pub(super) fn restore_chats(
        &mut self,
        agent: Agent,
        chats: Vec<OpenChat>,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) {
        let current = self.current();
        let previous = current.key();
        let focused = current.draft.focus_handle(cx).is_focused(window)
            || current.page_focus.is_focused(window);
        let fallback = self.startup.positions.contains_key(&previous);
        let automatic = self.startup.focus == Some(previous)
            && current.panel == Panel::None
            && (fallback || (current.unsent() && !current.has_draft(cx)));
        let placeholder = automatic && !fallback;

        let mut drafts = std::mem::take(&mut self.backend_mut(agent).preferences.drafts);
        let mut selected = None;
        let mut last = None;
        let mut folders = HashMap::new();
        for chat in chats {
            if let Some(id) = &chat.id
                && (self
                    .threads
                    .iter()
                    .any(|t| t.agent == agent && t.id.as_ref() == Some(id))
                    || self
                        .backend(agent)
                        .preferences
                        .archived
                        .iter()
                        .any(|t| &t.id == id))
            {
                continue;
            }
            let folder = folders.entry(chat.path.clone()).or_insert_with(|| {
                Workspace::open(&chat.path)
                    .ok()
                    .filter(|f| f.path() == chat.path)
            });
            let Some(folder) = folder else {
                self.backend_mut(agent).notice = Some(format!(
                    "Couldn’t reopen chats in {}. The folder is unavailable.",
                    chat.path.display()
                ));
                continue;
            };
            let thread = self.new_thread_for(agent, Some(folder.clone()), window, cx);
            let index = self.threads.len();
            self.threads.push(thread);
            if let Some(id) = &chat.id
                && !self.resume_chat(index, id)
            {
                self.threads.pop();
                continue;
            }
            let thread = &mut self.threads[index];
            chat.apply(thread, &mut drafts, window, cx);
            self.startup.positions.insert(thread.key(), chat.position);
            last = Some(thread.key());
            if chat.selected {
                selected = last;
            }
        }
        self.backend_mut(agent).preferences.drafts = drafts;
        let Some(last) = last else { return };
        for folder in folders.into_values().flatten() {
            self.list_threads(&folder);
        }
        self.projects.refresh = true;
        // Keep new work above the restored rows in each group. Sidebar order
        // is the reverse of the order in which the chats were opened.
        if placeholder {
            self.send(Action::Close(previous));
            self.threads.remove(self.selected);
        }
        self.threads.sort_by_key(|t| {
            self.startup
                .positions
                .get(&t.key())
                .copied()
                .unwrap_or(usize::MAX)
        });
        let key = if automatic && (placeholder || selected.is_some()) {
            selected.unwrap_or(last)
        } else {
            previous
        };
        self.selected = self.chat_index(key).unwrap();
        if key != previous {
            self.startup.focus = selected.is_none().then_some(key);
            self.projects.reveal_selected.set(true);
            if focused {
                window.focus(&self.current().draft.focus_handle(cx), cx);
            }
        }
    }
}

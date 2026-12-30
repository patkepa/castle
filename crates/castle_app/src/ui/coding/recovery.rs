//! Private per-account session preferences. Save chat references and drafts,
//! never transcripts, credential data or approval answers.
mod chats;

use super::*;
use gpui::{App, PromptLevel};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(default)]
pub(super) struct Preferences {
    pub projects: Vec<PathBuf>,
    pub favorites: HashSet<PathBuf>,
    pub pins: HashSet<String>,
    pub names: HashMap<String, String>,
    pub drafts: Vec<Draft>,
    open_chats: Vec<OpenChat>,
    pub defaults: settings::Selection,
    pub selections: HashMap<String, settings::Selection>,
    /// Full access is specific to the agent account, thread ID and original folder.
    pub full_access: HashMap<String, PathBuf>,
    pub newline_on_enter: bool,
    pub notify: bool,
    pub memory: HashMap<PathBuf, String>,
    /// Claude threads started here, latest first. Codex keeps its own list.
    pub threads: Vec<SavedThread>,
    /// Worktrees that agents moved to, by thread.
    pub worktrees: HashMap<String, PathBuf>,
    /// Threads archived in Castle, latest first, so they can be restored.
    pub archived: Vec<SavedThread>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct SavedThread {
    pub id: String,
    pub path: PathBuf,
    pub title: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Draft {
    pub path: Option<PathBuf>,
    pub id: Option<String>,
    pub message: Message,
    /// Only drafts from the same snapshot belong to a reopened chat.
    #[serde(default)]
    position: Option<usize>,
    #[serde(default)]
    queued: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct OpenChat {
    position: usize,
    path: PathBuf,
    id: Option<String>,
    selected: bool,
    unread: bool,
    last_result: Option<String>,
}

/// The agents can connect in either order. The first chat is a placeholder
/// until someone starts typing or chooses a chat.
#[derive(Default)]
pub(super) struct Startup {
    pub focus: Option<Key>,
    loaded: HashSet<Agent>,
    positions: HashMap<Key, usize>,
}

impl Coding {
    // These two are about typing and this device, not about an agent. The
    // switches set both, and either may be the only one signed in.
    pub(super) fn newline_on_enter(&self) -> bool {
        Agent::ALL.map(|a| self.backend(a).preferences.newline_on_enter) != [false; 2]
    }

    pub(super) fn notify(&self) -> bool {
        Agent::ALL.map(|a| self.backend(a).preferences.notify) != [false; 2]
    }

    /// Text saved for a project, whichever agent it was saved with.
    pub(super) fn project_context(&self, path: &Path) -> Option<&String> {
        let saved = |agent| self.backend(agent).preferences.memory.get(path);
        saved(self.agent()).or_else(|| Agent::ALL.into_iter().find_map(saved))
    }

    pub(super) fn set_project_context(&mut self, path: &Path, text: Option<String>) {
        for agent in Agent::ALL {
            self.backend_mut(agent).preferences.memory.remove(path);
        }
        if let Some(text) = text {
            let memory = &mut self.active_mut().preferences.memory;
            memory.insert(path.to_owned(), text);
        }
        self.dirty = true;
    }

    pub(super) fn take_draft(&mut self, agent: Agent, index: usize) -> Option<Draft> {
        let drafts = &mut self.backend_mut(agent).preferences.drafts;
        (index < drafts.len()).then(|| drafts.remove(index))
    }

    pub(super) fn toggle_favorite(&mut self, path: &Path) {
        if self.favorite_project(path) {
            for agent in Agent::ALL {
                self.backend_mut(agent).preferences.favorites.remove(path);
            }
        } else {
            let favorites = &mut self.active_mut().preferences.favorites;
            favorites.insert(path.to_owned());
        }
        self.dirty = true;
    }

    pub(super) fn favorite_project(&self, path: &Path) -> bool {
        Agent::ALL
            .into_iter()
            .any(|agent| self.backend(agent).preferences.favorites.contains(path))
    }

    /// Recent projects from both agents, the selected one's first.
    pub(super) fn projects(&self) -> Vec<PathBuf> {
        let mut projects = self.active().preferences.projects.clone();
        for agent in Agent::ALL {
            for path in &self.backend(agent).preferences.projects {
                if !projects.contains(path) {
                    projects.push(path.clone());
                }
            }
        }
        projects.sort_by_key(|path| !self.favorite_project(path));
        projects
    }

    pub(super) fn remember(&mut self, folder: &Workspace) {
        let path = folder.path();
        let preferences = &mut self.active_mut().preferences;
        preferences.projects.retain(|p| p != path);
        preferences.projects.insert(0, path.to_owned());
        let favorites = &preferences.favorites;
        let mut count = 0;
        preferences.projects.retain(|p| {
            if favorites.contains(p) {
                true
            } else {
                count += 1;
                count <= 12
            }
        });
        self.dirty = true;
    }

    fn snapshot(&self, agent: Agent, cx: &App) -> Preferences {
        let mut prefs = self.backend(agent).preferences.clone();
        for draft in &mut prefs.drafts {
            draft.position = None;
        }
        for (position, thread) in self.threads.iter().enumerate() {
            if thread.agent != agent || thread.archived || thread.activity == Activity::Archiving {
                continue;
            }
            let before = prefs.drafts.len();
            let current = Message {
                prompt: thread.message_text(cx),
                options: thread.options.clone(),
                command: None,
                remote: None,
            };
            for (index, message) in std::iter::once(&current)
                .chain(thread.recovered.iter())
                .chain(thread.steering.iter())
                .chain(thread.queue.iter())
                .filter(|message| message.remote.is_none())
                .enumerate()
            {
                if message.prompt.is_empty() && message.options.attachments.is_empty() {
                    continue;
                }
                let mut message = message.clone();
                // Clipboard images are temporary and expire at shutdown.
                message
                    .options
                    .attachments
                    .retain(|attachment| match attachment {
                        Attachment::Image(path) => !thread.images.iter().any(|img| **img == **path),
                        _ => true,
                    });
                if !message.prompt.is_empty() || !message.options.attachments.is_empty() {
                    prefs.drafts.push(Draft {
                        path: thread.folder.as_ref().map(|f| f.path().to_owned()),
                        id: thread.id.clone(),
                        message,
                        position: Some(position),
                        queued: index != 0,
                    });
                }
            }
            if let Some(folder) = &thread.folder
                && (thread.id.is_some() || prefs.drafts.len() > before)
            {
                prefs.open_chats.push(OpenChat {
                    position,
                    path: folder.path().to_owned(),
                    id: thread.id.clone(),
                    selected: self.selected == position,
                    unread: thread.unread,
                    last_result: thread.last_result.map(str::to_owned),
                });
            }
        }
        prefs
    }

    pub(super) fn reset_account(&mut self, agent: Agent, cx: &App) {
        if let Some(path) = self.backend_mut(agent).cache.take() {
            let _ = save(&path, &self.snapshot(agent, cx));
        }
        let backend = self.backend_mut(agent);
        *backend = Backend {
            client: backend.client.take(),
            generation: backend.generation,
            ..Default::default()
        };
        self.pending_task = None;
    }
}

pub(super) fn save(path: &Path, prefs: &impl Serialize) -> anyhow::Result<()> {
    let parent = path.parent().unwrap();
    std::fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(&mut tmp, prefs)?;
    tmp.persist(path)?;
    Ok(())
}

impl CastleApp {
    pub(in crate::ui) fn flush_code(&mut self, cx: &App) {
        self.coding.journal = None;
        for agent in Agent::ALL {
            if let Some(path) = &self.coding.backend(agent).cache
                && let Err(error) = save(path, &self.coding.snapshot(agent, cx))
            {
                self.coding.backend_mut(agent).notice =
                    Some(format!("Couldn’t save agent drafts. {error}"));
            }
        }
        if self.coding.agent_chosen {
            // Losing this only changes which agent the next launch offers.
            let _ = save(&self.code_agent_file(), &self.coding.agent);
        }
    }

    fn code_agent_file(&self) -> PathBuf {
        self.launcher.cache_root().join("code/agent.json")
    }

    pub(super) fn restore_code_agent(&mut self) {
        if let Ok(data) = std::fs::read(self.code_agent_file())
            && let Ok(agent) = serde_json::from_slice(&data)
        {
            self.coding.agent = agent;
            self.coding.agent_chosen = true;
        }
    }

    /// Opens the signed-in account's saved state. Returns false to retry later.
    fn load_code_account(
        &mut self,
        agent: Agent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let backend = self.coding.backend_mut(agent);
        let Some(account) = backend
            .owner
            .as_ref()
            .filter(|_| backend.cache.is_none() && backend.ready())
        else {
            return true;
        };
        let file = self
            .launcher
            .cache_root()
            .join("code")
            .join(format!("{}.json", castle_runtime::source_revision(account)));
        // Projects opened while the CLI was still connecting.
        let opened = std::mem::take(&mut backend.preferences.projects);
        if let Ok(data) = std::fs::read(&file) {
            match serde_json::from_slice(&data) {
                Ok(prefs) => backend.preferences = prefs,
                Err(_) => {
                    backend.notice = Some(
                        "Couldn’t read agent drafts. The damaged file was kept separately.".into(),
                    );
                    if std::fs::rename(&file, file.with_extension("unreadable")).is_err() {
                        return false;
                    }
                }
            }
        }
        let projects = &mut backend.preferences.projects;
        projects.retain(|path| !opened.contains(path));
        projects.splice(0..0, opened);
        backend.cache = Some(file);
        if agent == Agent::Claude {
            backend.show_saved_threads();
        }
        let chats = std::mem::take(&mut backend.preferences.open_chats);
        // A later account switch in this window only loads preferences.
        if self.coding.startup.loaded.insert(agent) && !chats.is_empty() {
            self.coding.restore_chats(agent, chats, window, cx);
        }
        self.coding.sync_send_key(cx);
        true
    }

    pub(super) fn sync_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for agent in Agent::ALL {
            if !self.load_code_account(agent, window, cx) && agent == self.coding.agent() {
                return;
            }
        }
        if self.coding.dirty
            && Agent::ALL.map(|a| self.coding.backend(a).cache.is_some()) != [false; 2]
        {
            self.coding.dirty = false;
            let timer = cx
                .background_executor()
                .timer(std::time::Duration::from_millis(350));
            self.coding.journal = Some(cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |app, cx| {
                    app.flush_code(cx);
                    cx.notify();
                });
            }));
        }
        // Offer the installed CLI first when there is only one.
        if !self.coding.agent_chosen
            && self.coding.current().unsent()
            && matches!(self.coding.active().connection, Connection::Missing)
            && let Some(other) = Agent::ALL
                .into_iter()
                .find(|&agent| self.coding.backend(agent).ready())
        {
            self.choose_agent(other, window, cx);
            self.coding.agent_chosen = false;
        }
        let ready = Agent::ALL.map(|a| self.coding.backend(a).ready());
        self.release_held_code(window, cx);
        self.coding.name_models();
        if !cfg!(test)
            && self.coding.visible
            && self.coding.current().started.is_some()
            && self.coding.ticker.is_none()
        {
            let timer = cx
                .background_executor()
                .timer(std::time::Duration::from_secs(1));
            self.coding.ticker = Some(cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |app, cx| {
                    app.coding.ticker = None;
                    cx.notify();
                });
            }));
        }
        if self.coding.visible {
            self.coding.current_mut().unread = false;
        }
        if let Some(task) = self.coding.pending_task.take() {
            let t = self.coding.current();
            if t.id.is_some() || t.busy() || t.has_draft(cx) || !t.turns.is_empty() {
                self.new_thread(window, cx);
            }
            let t = self.coding.current_mut();
            t.add_context(Ok(task));
            if !t.options.attachments.is_empty() {
                t.set_draft("Implement this task.".into(), window, cx);
            }
            self.coding.dirty = true;
        }
        if self.coding.threads.iter().any(|t| t.archived) {
            let current = self.coding.current();
            let selected = current.key();
            let (agent, folder) = (current.agent, current.folder.clone());
            self.coding.threads.retain(|t| !t.archived);
            if self.coding.threads.is_empty() {
                let thread = self.coding.new_chat(agent, folder, window, cx);
                self.coding.threads.push(thread);
            }
            if let Some(index) = self.coding.chat_index(selected) {
                self.coding.selected = index;
            } else if self.route == Route::Code && self.can_navigate_from_shell() {
                self.focus_thread(0, window, cx);
            } else {
                self.coding.selected = 0;
            }
        }
        if let Some((agent, saved)) = self.coding.reopen.take()
            && self.coding.current().folder.as_ref().map(Workspace::path) == Some(&*saved.path)
        {
            self.resume_thread(agent, &saved.id, window, cx);
            let thread = self.coding.current_mut();
            if thread.id.as_ref() == Some(&saved.id) {
                thread.title = Some(saved.title);
            }
        }
        self.resume_limited_chats(chrono::Local::now().timestamp(), window, cx);
        let mut work = vec![];
        let mut refresh = vec![];
        #[cfg(not(target_os = "ios"))]
        self.coding.retire_remote_queue();
        for t in &mut self.coding.threads {
            let question = t.questions.front().map(|q| q.request);
            if t.last_question != question {
                t.last_question = question;
                t.answer
                    .update(cx, |field, cx| field.set_value("", window, cx));
            }
            if t.queue.is_empty() {
                t.queue_paused = false;
            }
            if t.repo.refresh
                && !t.repo.loading
                && let Some(folder) = t.place().cloned()
            {
                t.repo.refresh = false;
                if folder.git_root.is_some() {
                    refresh.push((t.key(), folder));
                }
            }
            if t.dispatch
                && ready[t.agent as usize]
                && !t.queue_paused
                && !t.busy()
                && !t.repo.action
            {
                t.dispatch = false;
                if let Some(msg) = t.queue.pop_front() {
                    work.push((t.key(), msg));
                }
            }
        }
        for (key, folder) in refresh {
            self.refresh_code_git(key, folder, cx);
        }
        for (key, msg) in work {
            self.begin_code(key, msg, window, cx);
        }
        for t in &mut self.coding.threads {
            t.review.settle(t.panel, &t.page_focus, window, cx);
            t.sync_placeholder(window, cx);
            t.sync_focus(
                t.asking() || t.needs_folder(&self.coding.projects),
                window,
                cx,
            );
            t.transcript.sync(t.turns.len(), t.older.is_some());
        }
    }

    pub(in crate::ui) fn confirm_code_close(
        &mut self,
        quit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.flush_code(cx);
        #[cfg(not(target_os = "ios"))]
        let shells = self.coding.terminals.running(cx);
        #[cfg(target_os = "ios")]
        let shells = false;
        if std::mem::take(&mut self.coding.close_confirmed)
            || (!shells
                && !self
                    .coding
                    .threads
                    .iter()
                    .any(|t| t.busy() || t.resume.is_some() || t.has_draft(cx)))
        {
            return true;
        }
        self.close_prompt_open = true;
        let detail = "Active turns and terminal sessions will stop. Scheduled resumes will be canceled. Edits remain in your checkout. Text drafts are saved locally when signed in. Pasted images expire on close.";
        let answer = window.prompt(
            PromptLevel::Warning,
            "Close Castle with unfinished coding work?",
            Some(detail),
            &["Keep open", "Close Castle"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let close = answer.await.ok() == Some(1);
            let _ = this.update_in(cx, |app, window, cx| {
                app.close_prompt_open = false;
                if close {
                    app.coding.close_confirmed = true;
                    if app.prepare_window_close(quit, window, cx) {
                        crate::ui::app_menu::close_window(window, cx, quit);
                    }
                }
            });
        })
        .detach();
        false
    }

    pub(super) fn open_code_project(
        &mut self,
        path: PathBuf,
        draft: Option<(Agent, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match Workspace::open(&path) {
            Ok(folder) => self.open_code_workspace(folder, draft, window, cx),
            Err(error) => {
                self.coding.current_mut().notice =
                    Some(format!("Couldn’t reopen project. {error}"));
                cx.notify();
            }
        }
    }

    pub(super) fn open_code_workspace(
        &mut self,
        folder: Workspace,
        draft: Option<(Agent, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.coding.projects.removing.contains(folder.checkout()) {
            self.coding.current_mut().notice = Some("This worktree is being removed.".into());
            cx.notify();
            return;
        }
        self.coding.startup.focus = None;
        self.coding.projects.refresh = true;
        let saved = draft.and_then(|(agent, i)| {
            let drafts = &self.coding.backend(agent).preferences.drafts;
            drafts.get(i).cloned()
        });
        let agent = draft.map_or(self.coding.agent(), |(agent, _)| agent);
        if let Some(id) = saved.as_ref().and_then(|d| d.id.as_ref())
            && let Some(index) = self
                .coding
                .threads
                .iter()
                .position(|t| t.agent == agent && t.id.as_ref() == Some(id))
        {
            self.select_thread(index, window, cx);
        } else {
            let t = self.coding.current();
            // A task can fill the first draft before a project is chosen.
            if (t.has_draft(cx) && (t.folder.is_some() || saved.is_some()))
                || t.id.is_some()
                || t.busy()
                || t.repo.action
                || !t.turns.is_empty()
            {
                self.new_thread_here(window, cx);
            }
            if agent != self.coding.agent() {
                self.choose_agent(agent, window, cx);
            }
            let defaults = self.coding.active().default_choice();
            let thread = self.coding.current_mut();
            thread.set_folder(folder.clone(), &defaults);
            self.coding.remember(&folder);
            self.coding.list_threads(&folder);
            if let Some(id) = saved.as_ref().and_then(|d| d.id.as_ref()) {
                self.resume_thread(agent, id, window, cx);
            }
        }
        if let Some(saved) = saved {
            let t = self.coding.current_mut();
            if t.has_draft(cx) {
                t.queue_paused = true;
                t.queue.push_back(saved.message);
            } else {
                t.options = saved.message.options;
                t.set_draft(saved.message.prompt, window, cx);
            }
            let (agent, index) = draft.unwrap();
            self.coding.take_draft(agent, index);
            self.coding.dirty = true;
        }
        window.focus(&self.coding.current().draft.focus_handle(cx), cx);
        cx.notify();
    }
}

pub(super) fn notify(status: i32) {
    #[cfg(all(target_os = "macos", not(test)))]
    {
        unsafe extern "C" {
            fn castle_code_notification(status: i32);
        }
        // Only a fixed status code crosses the platform boundary.
        unsafe {
            castle_code_notification(status);
        }
    }
    #[cfg(not(all(target_os = "macos", not(test))))]
    let _ = status;
}

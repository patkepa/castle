//! Private per-account session preferences. Only explicit drafts are journaled,
//! never Codex history, credential data or approval answers.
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
    pub defaults: settings::Selection,
    pub selections: HashMap<String, settings::Selection>,
    pub newline_on_enter: bool,
    pub notify: bool,
    pub memory: HashMap<PathBuf, String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Draft {
    pub path: Option<PathBuf>,
    pub id: Option<String>,
    pub message: Message,
}

impl Coding {
    pub(super) fn remember(&mut self, folder: &Workspace) {
        let path = folder.path();
        self.preferences.projects.retain(|p| p != path);
        self.preferences.projects.insert(0, path.to_owned());
        let favorites = &self.preferences.favorites;
        let mut count = 0;
        self.preferences.projects.retain(|p| {
            if favorites.contains(p) {
                true
            } else {
                count += 1;
                count <= 12
            }
        });
        self.dirty = true;
    }

    fn snapshot(&self, cx: &App) -> Preferences {
        let mut prefs = self.preferences.clone();
        for thread in &self.threads {
            let current = Message {
                prompt: thread.message_text(cx),
                options: thread.options.clone(),
            };
            for message in std::iter::once(&current)
                .chain(thread.recovered.iter())
                .chain(thread.steering.iter())
                .chain(thread.queue.iter())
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
                    });
                }
            }
        }
        prefs
    }

    pub(super) fn reset_account(&mut self, cx: &App) {
        if let Some(path) = self.cache.take() {
            let _ = save(&path, &self.snapshot(cx));
        }
        self.journal = None;
        self.preferences = Preferences::default();
        self.models.clear();
        self.models_loading = false;
        self.model_error = None;
        self.account_usage = None;
        self.cursors.clear();
        self.pending_prompt = None;
    }
}

fn save(path: &Path, prefs: &Preferences) -> anyhow::Result<()> {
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
        if let Some(path) = &self.coding.cache
            && let Err(error) = save(path, &self.coding.snapshot(cx))
        {
            self.coding.notice = Some(format!("Couldn’t save Code drafts. {error}"));
        }
    }

    pub(super) fn sync_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(account) = &self.coding.owner
            && self.coding.cache.is_none()
        {
            let file = self
                .launcher
                .cache_root()
                .join("code")
                .join(format!("{}.json", castle_runtime::source_revision(account)));
            if let Ok(data) = std::fs::read(&file) {
                match serde_json::from_slice(&data) {
                    Ok(prefs) => self.coding.preferences = prefs,
                    Err(_) => {
                        self.coding.notice = Some(
                            "Couldn’t read Code drafts. The damaged file was kept separately."
                                .into(),
                        );
                        if std::fs::rename(&file, file.with_extension("unreadable")).is_err() {
                            return;
                        }
                    }
                }
            }
            self.coding.cache = Some(file);
            self.coding.sync_send_key(cx);
        }
        if self.coding.dirty && self.coding.cache.is_some() {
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
        if !matches!(self.coding.connection, Connection::Ready(_)) {
            return;
        }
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
        if let Some(prompt) = self.coding.pending_prompt.take() {
            let t = self.coding.current();
            if t.id.is_some() || t.busy() || t.has_draft(cx) || !t.turns.is_empty() {
                self.new_thread(window, cx);
            }
            self.coding.current_mut().set_draft(prompt, window, cx);
            self.coding.dirty = true;
        }
        if self.coding.threads.iter().any(|t| t.archived) {
            let selected = self.coding.current().key();
            let folder = self.coding.current().folder.clone();
            self.coding.threads.retain(|t| !t.archived);
            if self.coding.threads.is_empty() {
                self.coding
                    .threads
                    .push(Thread::new(folder, &self.coding.preferences, window, cx));
            }
            self.coding.selected = self
                .coding
                .threads
                .iter()
                .position(|t| t.key() == selected)
                .unwrap_or(0);
        }
        let mut work = vec![];
        let mut refresh = vec![];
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
                && let Some(folder) = t.folder.clone()
            {
                t.repo.refresh = false;
                if folder.git_root.is_some() {
                    refresh.push((t.key(), folder));
                }
            }
            if t.dispatch && !t.queue_paused && !t.busy() && !t.repo.action {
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
        }
    }

    pub(in crate::ui) fn confirm_code_close(
        &mut self,
        quit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.flush_code(cx);
        if std::mem::take(&mut self.coding.close_confirmed)
            || !self
                .coding
                .threads
                .iter()
                .any(|t| t.busy() || t.has_draft(cx))
        {
            return true;
        }
        self.close_prompt_open = true;
        let detail = "Active turns will stop. Edits remain in your checkout. Text drafts are saved locally when signed in. Pasted images expire on close.";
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
        draft: Option<usize>,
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
        draft: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let saved = draft.and_then(|i| self.coding.preferences.drafts.get(i).cloned());
        if let Some(id) = saved.as_ref().and_then(|d| d.id.as_ref())
            && let Some(index) = self
                .coding
                .threads
                .iter()
                .position(|t| t.id.as_ref() == Some(id))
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
                self.new_thread(window, cx);
            }
            let coding = &mut self.coding;
            coding.threads[coding.selected]
                .set_folder(folder.clone(), &coding.preferences.defaults);
            self.coding.remember(&folder);
            self.coding.send(Action::List(folder));
            if let Some(id) = saved.as_ref().and_then(|d| d.id.as_ref()) {
                self.resume_thread(id, window, cx);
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
            self.coding.preferences.drafts.remove(draft.unwrap());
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

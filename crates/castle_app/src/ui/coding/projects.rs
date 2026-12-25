//! Projects on this device and the checkouts agents work in. New threads start
//! in the default folder. Git says which worktrees belong together.
use super::*;
use castle_runtime::coding::git;
use gpui::{App, PromptLevel};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};

/// Belongs to this device, not to an agent's account.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Saved {
    /// The default folder, which holds the user's projects.
    pub folder: Option<PathBuf>,
    pub collapsed: BTreeSet<PathBuf>,
    /// Checkouts left out of the sidebar. Nothing on disk changes.
    pub archived: BTreeSet<PathBuf>,
}

#[derive(Default)]
pub(super) struct Projects {
    pub saved: Saved,
    /// The default folder's repositories and the projects of open threads.
    pub list: Vec<git::Project>,
    pub error: Option<String>,
    pub show_archived: bool,
    pub refresh: bool,
    pub loaded: bool,
    pub removing: HashSet<PathBuf>,
    scanning: bool,
}

pub(super) enum Entry<'a> {
    Thread(usize),
    /// A checkout without an open thread.
    Checkout(&'a git::Checkout),
}

pub(super) struct Group<'a> {
    pub path: &'a Path,
    pub entries: Vec<Entry<'a>>,
}

pub(super) fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

impl Projects {
    pub(super) fn checkout(&self, path: &Path) -> Option<&git::Checkout> {
        let mut checkouts = self.list.iter().flat_map(|project| &project.checkouts);
        checkouts.find(|checkout| checkout.path == path)
    }

    pub(super) fn linked(&self, path: &Path) -> bool {
        self.checkout(path).is_some_and(|checkout| checkout.linked)
    }

    pub(super) fn is_default(&self, path: &Path) -> bool {
        self.saved.folder.as_deref() == Some(path)
    }

    /// Opened again for each thread, as the folder can be moved or replaced.
    pub(super) fn open_default(&mut self) -> Option<Workspace> {
        let path = self.saved.folder.as_ref()?;
        match Workspace::open(path) {
            Ok(folder) => Some(folder),
            Err(error) => {
                self.error = Some(format!("Couldn’t open {}. {error}", path.display()));
                None
            }
        }
    }
}

impl Thread {
    pub(super) fn checkout(&self) -> Option<&Path> {
        self.place().map(Workspace::checkout)
    }
}

impl Coding {
    /// The sidebar's projects by name. Each lists its open threads, latest
    /// first, and then the checkouts nobody is working in.
    pub(super) fn groups(&self) -> Vec<Group<'_>> {
        let mut groups: Vec<Group> = vec![];
        let mut add = |path, entry| match groups.iter_mut().find(|g| g.path == path) {
            Some(group) => group.entries.push(entry),
            None => groups.push(Group {
                path,
                entries: vec![entry],
            }),
        };
        for (index, thread) in self.threads.iter().enumerate().rev() {
            if let Some(folder) = &thread.folder
                && !self.pinned(thread)
            {
                add(folder.project(), Entry::Thread(index));
            }
        }
        let recent = self.projects();
        for project in &self.projects.list {
            // A repository nobody has used here stays in the project list.
            let known = project.checkouts.iter().any(|checkout| {
                checkout.linked
                    || recent.iter().any(|path| path.starts_with(&checkout.path))
                    || self
                        .threads
                        .iter()
                        .any(|t| t.checkout() == Some(&checkout.path))
            });
            for checkout in project.checkouts.iter().filter(|_| known) {
                if !self.projects.saved.archived.contains(&checkout.path)
                    && !self
                        .threads
                        .iter()
                        .any(|t| t.checkout() == Some(&checkout.path))
                {
                    add(&project.path, Entry::Checkout(checkout));
                }
            }
        }
        groups.sort_by_key(|group| (name(group.path).to_lowercase(), group.path));
        groups
    }

    /// Someone removed the worktree a thread's agent worked in. The thread goes
    /// back to its folder, unless there is a new one in the same place.
    pub(super) fn renew_worktree(&mut self, index: usize) {
        let thread = &mut self.threads[index];
        let backend = match thread.agent {
            Agent::Codex => &mut self.codex,
            Agent::Claude => &mut self.claude,
        };
        let folder = thread.folder.as_ref();
        let saved = thread.id.as_ref().zip(folder);
        thread.worktree = saved.and_then(|(id, folder)| backend.saved_worktree(id, folder));
        thread.repo.moved();
        backend.remember_worktree(thread);
        let (idle, key) = (!thread.busy(), thread.key());
        if idle {
            // The CLI can still be in the folder that is gone.
            self.send(Action::Close(key));
        }
        self.projects.refresh = true;
        self.dirty = true;
    }

    /// Why this checkout's threads can't be closed yet.
    fn checkout_in_use(&self, path: &Path, cx: &App) -> Option<String> {
        let name = name(path);
        let threads = self.threads.iter();
        for thread in threads.filter(|t| t.checkout() == Some(path)) {
            if thread.busy() || thread.repo.action {
                return Some(format!("An agent is working in {name}. Stop it first."));
            }
            if thread.has_draft(cx) {
                return Some(format!(
                    "{name} has an unsent message. Send it or clear it first."
                ));
            }
        }
        None
    }

    /// Keeps threads from starting work in a checkout while it is removed.
    fn lock_checkout(&mut self, path: &Path, locked: bool) {
        if locked {
            self.projects.removing.insert(path.to_owned());
        } else {
            self.projects.removing.remove(path);
        }
        for thread in &mut self.threads {
            if thread.checkout() == Some(path) {
                thread.repo.action = locked;
            }
        }
    }
}

impl Backend {
    pub(super) fn archive_thread(&mut self, id: &str, path: &Path, title: String) {
        self.forget_thread(id);
        let archived = &mut self.preferences.archived;
        archived.retain(|saved| saved.id != id);
        archived.insert(
            0,
            recovery::SavedThread {
                id: id.into(),
                path: path.to_owned(),
                title,
            },
        );
        archived.truncate(500);
    }

    /// Drops what Castle remembers about a deleted folder. The CLI keeps its
    /// conversations.
    fn forget_folder(&mut self, folder: &Path) {
        let inside = |path: &Path| path.starts_with(folder);
        let threads = self.preferences.threads.iter();
        let ids: Vec<_> = threads
            .filter(|saved| inside(&saved.path))
            .map(|saved| saved.id.clone())
            .collect();
        for id in ids {
            self.forget_thread(&id);
        }
        self.preferences.archived.retain(|t| !inside(&t.path));
        self.preferences.worktrees.retain(|_, path| !inside(path));
        self.preferences.projects.retain(|path| !inside(path));
        self.preferences.favorites.retain(|path| !inside(path));
        self.recent.retain(|path, _| !inside(path));
        self.cursors.retain(|path, _| !inside(path));
    }
}

impl CastleApp {
    fn code_projects_file(&self) -> PathBuf {
        self.launcher.cache_root().join("code/projects.json")
    }

    /// Reads the saved choices again, as another window may have changed them.
    pub(super) fn load_code_projects(&mut self) {
        if let Ok(data) = std::fs::read(self.code_projects_file())
            && let Ok(saved) = serde_json::from_slice(&data)
        {
            self.coding.projects.saved = saved;
        }
        self.coding.projects.loaded = true;
        self.coding.projects.refresh = true;
        self.use_default_folder(None);
    }

    /// Moves unsent threads without a project, or still in the `old` default
    /// folder, to the current one.
    fn use_default_folder(&mut self, old: Option<&Path>) {
        let coding = &mut self.coding;
        let waiting = |t: &Thread| {
            let path = t.folder.as_ref().map(Workspace::path);
            t.unsent() && t.review.comments.is_empty() && (path.is_none() || path == old)
        };
        if !coding.threads.iter().any(waiting) {
            return;
        }
        if let Some(folder) = coding.projects.open_default() {
            let mut moved = vec![];
            for thread in coding.threads.iter_mut().filter(|t| waiting(t)) {
                thread.move_to(folder.clone());
                moved.push(thread.key());
            }
            // An agent may have started in the old folder for its files.
            for key in moved {
                coding.send(Action::Close(key));
            }
            coding.list_threads(&folder);
        }
    }

    /// Changes the project of a thread that hasn't started, with its message.
    /// Comments on a diff stay with the project they are about.
    pub(super) fn use_code_workspace(
        &mut self,
        folder: Workspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = self.coding.current();
        let removing = self.coding.projects.removing.contains(folder.checkout());
        if removing || !t.unsent() || !t.review.is_empty(cx) || !t.queue.is_empty() {
            return self.open_code_workspace(folder, None, window, cx);
        }
        // The agent may have started in the old project for its skills or files.
        self.coding.send(Action::Close(t.key()));
        self.restore_checkout(folder.checkout(), cx);
        self.coding.projects.refresh = true;
        self.coding.current_mut().move_to(folder.clone());
        if !self.coding.projects.is_default(folder.path()) {
            self.coding.remember(&folder);
        }
        self.coding.list_threads(&folder);
        self.coding.dirty = true;
        window.focus(&self.coding.current().draft.focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn save_code_projects(&mut self) {
        if let Err(error) = recovery::save(&self.code_projects_file(), &self.coding.projects.saved)
        {
            self.coding.projects.error = Some(format!("Couldn’t save projects. {error}"));
        }
    }

    pub(super) fn scan_code_projects(&mut self, cx: &mut Context<Self>) {
        let projects = &mut self.coding.projects;
        if !projects.refresh || projects.scanning {
            return;
        }
        projects.refresh = false;
        projects.scanning = true;
        let folder = projects.saved.folder.clone();
        let archived = projects.saved.archived.clone();
        let open = self.coding.threads.iter().filter_map(|t| t.folder.as_ref());
        let mut paths: Vec<_> = open.map(|folder| folder.project().to_owned()).collect();
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let (list, error, gone) = background
                .spawn(async move {
                    let mut error = None;
                    if let Some(folder) = &folder {
                        match git::projects(folder) {
                            Ok(found) => paths.extend(found),
                            Err(e) => error = Some(format!("Couldn’t read this folder. {e}")),
                        }
                    }
                    paths.sort();
                    paths.dedup();
                    let list = paths.iter().map(|path| git::project(path)).collect();
                    // A missing parent can be a disk that isn't connected.
                    let gone: Vec<_> = archived
                        .into_iter()
                        .filter(|path| !path.exists() && path.parent().is_some_and(Path::exists))
                        .collect();
                    (list, error, gone)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let projects = &mut app.coding.projects;
                projects.scanning = false;
                projects.list = list;
                projects.error = error;
                if !gone.is_empty() {
                    projects.saved.archived.retain(|path| !gone.contains(path));
                    app.save_code_projects();
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn set_default_folder(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        let projects = &mut self.coding.projects;
        let old = std::mem::replace(&mut projects.saved.folder, folder);
        projects.error = None;
        projects.refresh = true;
        self.save_code_projects();
        self.use_default_folder(old.as_deref());
        cx.notify();
    }

    pub(super) fn choose_default_folder(&mut self, cx: &mut Context<Self>) {
        if self.chooser_open {
            return;
        }
        self.chooser_open = true;
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Use folder".into()),
        });
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result: anyhow::Result<Option<Workspace>> = async {
                let Some(path) = selection.await??.and_then(|mut paths| paths.pop()) else {
                    return Ok(None);
                };
                background
                    .spawn(async move { Workspace::open(&path).map(Some) })
                    .await
            }
            .await;
            let _ = this.update(cx, |app, cx| {
                app.chooser_open = false;
                match result {
                    Ok(Some(folder)) => {
                        app.set_default_folder(Some(folder.path().to_owned()), cx);
                    }
                    Ok(None) => {}
                    Err(error) => app.coding.projects.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn toggle_code_project(&mut self, path: &Path, cx: &mut Context<Self>) {
        let collapsed = &mut self.coding.projects.saved.collapsed;
        if !collapsed.remove(path) {
            collapsed.insert(path.to_owned());
        }
        self.save_code_projects();
        cx.notify();
    }

    /// Hides a checkout and lets go of its threads, which stay in its history.
    pub(super) fn archive_checkout(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(reason) = self.coding.checkout_in_use(path, cx) {
            self.coding.current_mut().notice = Some(reason);
        } else {
            self.leave_checkout(path, window, cx);
            let archived = &mut self.coding.projects.saved.archived;
            archived.insert(path.to_owned());
            self.save_code_projects();
        }
        cx.notify();
    }

    pub(super) fn restore_checkout(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.coding.projects.saved.archived.remove(path) {
            self.save_code_projects();
            cx.notify();
        }
    }

    pub(super) fn archive_thread(&mut self, key: Key, cx: &mut Context<Self>) {
        let mut threads = self.coding.threads.iter();
        if let Some(index) = threads.position(|t| t.key() == key)
            && self.coding.threads[index].can_archive(cx)
            && self.coding.send(Action::Archive(key))
        {
            self.coding.threads[index].activity = Activity::Archiving;
            cx.notify();
        }
    }

    /// Opens the thread's project. The thread follows once its CLI has it back.
    pub(super) fn restore_thread(
        &mut self,
        agent: Agent,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let archived = &self.coding.backend(agent).preferences.archived;
        let Some(saved) = archived.iter().find(|saved| saved.id == id) else {
            return;
        };
        match Workspace::open(&saved.path) {
            Ok(folder) => {
                self.open_code_workspace(folder.clone(), None, window, cx);
                if !self.coding.send_to(agent, Action::Unarchive { folder, id }) {
                    let name = agent.name();
                    self.coding.current_mut().notice =
                        Some(format!("Reconnect {name} to restore this thread."));
                }
            }
            Err(error) => {
                self.coding.current_mut().notice =
                    Some(format!("Couldn’t restore this thread. {error}"));
            }
        }
        cx.notify();
    }

    /// Closes a checkout's threads and shows another one, from the same project
    /// if there is one.
    fn leave_checkout(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let coding = &mut self.coding;
        let current = coding.current();
        let (selected, agent) = (current.key(), current.agent);
        let project = current.folder.as_ref().map(|f| f.project().to_owned());
        let threads = std::mem::take(&mut coding.threads);
        for mut thread in threads {
            if thread.checkout() != Some(path) {
                coding.threads.push(thread);
                continue;
            }
            coding.send_to(thread.agent, Action::Close(thread.key()));
            // Text typed since the check has nowhere else to go.
            if thread.has_draft(cx) {
                thread.folder = coding.projects.open_default();
                thread.id = None;
                thread.title = None;
                thread.turns.clear();
                thread.repo = Default::default();
                coding.threads.push(thread);
            }
        }
        coding.dirty = true;
        if coding.threads.is_empty() {
            let thread = coding.new_chat(agent, None, window, cx);
            coding.threads.push(thread);
        }
        let threads = &coding.threads;
        if let Some(index) = threads.iter().position(|t| t.key() == selected) {
            coding.selected = index;
        } else {
            let index = threads
                .iter()
                .rposition(|t| t.folder.as_ref().map(Workspace::project) == project.as_deref())
                .unwrap_or(threads.len() - 1);
            self.select_thread(index, window, cx);
        }
    }

    /// Deletes a linked worktree after showing what goes with it.
    pub(super) fn remove_checkout(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.coding.projects.removing.contains(&path) {
            return;
        }
        if let Some(reason) = self.coding.checkout_in_use(&path, cx) {
            self.coding.current_mut().notice = Some(reason);
            cx.notify();
            return;
        }
        self.coding.lock_checkout(&path, true);
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let target = path.clone();
            let result: anyhow::Result<bool> = async {
                let (worktree, contents) = background
                    .spawn(async move {
                        let worktree = Workspace::open(&target)?;
                        let contents = git::contents(&worktree)?;
                        anyhow::Ok((worktree, contents))
                    })
                    .await?;
                let answer = this.update_in(cx, |_, window, cx| {
                    confirm_removal(&worktree, &contents, window, cx)
                })?;
                if !answer.await {
                    return Ok(false);
                }
                background
                    .spawn(async move { git::remove(&worktree, &contents) })
                    .await?;
                Ok(true)
            }
            .await;
            let _ = this.update_in(cx, |app, window, cx| {
                if app.coding.threads.is_empty() {
                    return; // Castle is quitting.
                }
                app.coding.lock_checkout(&path, false);
                match result {
                    Ok(true) => {
                        app.leave_checkout(&path, window, cx);
                        for agent in Agent::ALL {
                            app.coding.backend_mut(agent).forget_folder(&path);
                        }
                        let projects = &mut app.coding.projects;
                        projects.saved.archived.remove(&path);
                        for project in &mut projects.list {
                            project.checkouts.retain(|c| c.path != path);
                        }
                        projects.refresh = true;
                        app.save_code_projects();
                    }
                    Ok(false) => {}
                    Err(error) => {
                        app.coding.current_mut().notice =
                            Some(format!("Couldn’t remove {}. {error}", name(&path)));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

fn confirm_removal(
    worktree: &Workspace,
    contents: &git::Contents,
    window: &mut Window,
    cx: &mut Context<CastleApp>,
) -> impl Future<Output = bool> + use<> {
    let status = &contents.status;
    let changes = status.changes.len();
    let mut detail = String::new();
    if changes > 0 {
        let noun = if changes == 1 { "change" } else { "changes" };
        detail = format!("{changes} uncommitted {noun} will be lost. ");
    }
    if contents.unreferenced {
        detail += "Its latest commits are on no branch and will be lost too. ";
    }
    detail += &format!(
        "This deletes {}, including files Git ignores.",
        worktree.path().display()
    );
    if status.branches.contains(&status.branch) {
        detail += &format!(" The branch {} stays.", status.branch);
    }
    let remove = if changes > 0 || contents.unreferenced {
        "Discard work and remove"
    } else {
        "Remove worktree"
    };
    let answer = window.prompt(
        PromptLevel::Warning,
        &format!("Remove the worktree {}?", name(worktree.path())),
        Some(&detail),
        &["Cancel", remove],
        cx,
    );
    async move { answer.await.ok() == Some(1) }
}

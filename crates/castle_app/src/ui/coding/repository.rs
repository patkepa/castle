//! The checkout behind a thread: what changed in it, and the few ways Castle
//! touches it.
use super::*;
use castle_runtime::coding::git;
use gpui::{ScrollStrategy, SharedString, UniformListScrollHandle};
use gpui_kit::component::diff::DiffFile;
use std::sync::Arc;

pub(super) struct Repository {
    pub refresh: bool,
    pub loading: bool,
    pub status: Option<git::Status>,
    pub baseline: Option<git::Status>,
    /// Git's patch for each changed file, read while Changes is open.
    pub patches: Vec<Arc<Patch>>,
    /// A file opened from the conversation, in place of the changes.
    pub source: Option<Source>,
    /// The file whose edits are about to be undone.
    pub undo: Option<String>,
    pub action: bool,
    revision: u64,
}

pub(super) struct Patch {
    pub path: String,
    /// Exactly as Git gives it, since undo compares it. Or why there is none.
    pub text: Result<String, String>,
    pub file: DiffFile,
}

impl PartialEq for Patch {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other) || (self.path == other.path && self.text == other.text)
    }
}

pub(super) struct Source {
    pub path: SharedString,
    pub lines: Arc<[SharedString]>,
    pub widest: Option<usize>,
    /// The line a link named, from 1.
    pub line: Option<usize>,
    pub scroll: UniformListScrollHandle,
}

impl Source {
    fn new(path: String, lines: Arc<[SharedString]>, line: Option<usize>) -> Self {
        let scroll = UniformListScrollHandle::new();
        if let Some(line) = line {
            scroll.scroll_to_item(line.saturating_sub(1), ScrollStrategy::Center);
        }
        Self {
            path: path.into(),
            widest: (0..lines.len()).max_by_key(|&i| lines[i].len()),
            lines,
            line,
            scroll,
        }
    }
}

impl Default for Repository {
    fn default() -> Self {
        Self {
            refresh: true,
            loading: false,
            status: None,
            baseline: None,
            patches: vec![],
            source: None,
            undo: None,
            action: false,
            revision: 0,
        }
    }
}

impl Repository {
    /// Starts over in another checkout. The patches stay until the new ones
    /// replace them, as comments are placed by them.
    pub(super) fn moved(&mut self) {
        *self = Self {
            patches: std::mem::take(&mut self.patches),
            action: self.action,
            // A file that is still loading belongs to the other checkout.
            revision: self.revision + 1,
            ..Self::default()
        };
    }
}

/// One entry for each changed file, even when its patch can't be shown.
fn read_patches(
    folder: &Workspace,
    status: &git::Status,
    previous: &[Arc<Patch>],
) -> Vec<Arc<Patch>> {
    let texts = git::patches(folder, status, &status.changes);
    // A turn often changes just one file between refreshes. Compare Git's
    // exact output on the worker, including when the line counts stayed equal.
    let previous: HashMap<_, _> = previous.iter().map(|p| (p.path.as_str(), p)).collect();
    status
        .changes
        .iter()
        .zip(texts)
        .filter_map(|(change, text)| {
            let path = change.path.as_str();
            let text = text.map_err(|error| error.to_string());
            if let Some(old) = previous.get(path)
                && old.text == text
            {
                return Some(Arc::clone(old));
            }
            let only = |text: &str| match DiffFile::parse(text) {
                Ok(files) => match <[DiffFile; 1]>::try_from(files) {
                    Ok([file]) if file.path().as_str() == path => Some(file),
                    _ => None,
                },
                Err(_) => None,
            };
            let (text, file) = match text.as_deref().ok().and_then(only) {
                Some(file) => (text, file),
                None => {
                    let text = text.and(Err("This change can’t be shown here.".to_owned()));
                    (text, only(&git::unreadable(path))?)
                }
            };
            Some(Arc::new(Patch {
                path: path.to_owned(),
                text,
                file,
            }))
        })
        .collect()
}

impl Thread {
    /// Undo needs an exact, unstaged edit to a file that was clean before the
    /// latest turn.
    pub(super) fn can_undo(&self, path: &str) -> bool {
        let repo = &self.repo;
        let text = repo.patches.iter().find(|patch| patch.path == path);
        !self.busy()
            && !repo.action
            && self
                .place()
                .is_some_and(|f| f.git_root.as_deref() == Some(f.path()))
            && repo.baseline.is_some()
            && !repo.changed_before(path)
            && repo.status.as_ref().is_some_and(|s| {
                let mut changes = s.changes.iter();
                changes.any(|c| c.path == path && c.status == " M")
            })
            && text
                .and_then(|patch| patch.text.as_ref().ok())
                .zip(self.turns.last())
                .is_some_and(|(text, turn)| git::matches_turn(path, text, &turn.diff))
    }
}

impl Repository {
    /// Whether the file already had edits when the latest turn began.
    pub(super) fn changed_before(&self, path: &str) -> bool {
        self.baseline
            .as_ref()
            .is_some_and(|s| s.changes.iter().any(|c| c.path == path))
    }
}

impl CastleApp {
    pub(super) fn refresh_code_git(&mut self, key: Key, folder: Workspace, cx: &mut Context<Self>) {
        let Some(t) = self.coding.threads.iter_mut().find(|t| t.key() == key) else {
            return;
        };
        t.repo.loading = true;
        let previous = (t.panel == Panel::Changes).then(|| t.repo.patches.clone());
        let worker = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let path = folder.path().to_owned();
            let result = worker
                .spawn(async move {
                    let status = git::work(&folder)?;
                    let patches = previous.map(|previous| {
                        let status = status.as_ref();
                        status.map_or_else(Vec::new, |status| {
                            read_patches(&folder, status, &previous)
                        })
                    });
                    anyhow::Ok((status, patches))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let mut threads = app.coding.threads.iter();
                let Some(index) = threads
                    .position(|t| t.key() == key && t.place().is_some_and(|f| f.path() == path))
                else {
                    return;
                };
                app.coding.threads[index].repo.loading = false;
                if app.coding.left_worktree(index) {
                    cx.notify();
                    return;
                }
                let t = &mut app.coding.threads[index];
                match result {
                    Ok((status, patches)) => {
                        t.repo.status = status;
                        if let Some(patches) = patches {
                            t.show_patches(patches, cx);
                        }
                    }
                    Err(e) => t.notice = Some(format!("Git status unavailable. {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn code_worktree(
        &mut self,
        base: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = self.coding.current_mut();
        let Some(folder) = t.place().cloned() else {
            return;
        };
        if t.repo.action {
            return;
        }
        let key = t.key();
        t.repo.action = true;
        let background = cx.background_executor().clone();
        const CREATED: &str = "Isolated checkout created from committed files. Local edits were left in the original folder.";
        cx.spawn_in(window, async move |this, cx| {
            let result = background
                .spawn(async move { git::worktree(&folder, base.as_deref()) })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                let Some(t) = app.coding.threads.iter_mut().find(|t| t.key() == key) else {
                    return;
                };
                t.repo.action = false;
                let agent = t.agent;
                match result {
                    Ok(folder) => {
                        let focused = app.coding.current().key() == key;
                        let mut thread =
                            app.coding
                                .new_thread_for(agent, Some(folder.clone()), window, cx);
                        thread.notice = Some(CREATED.into());
                        app.coding.remember(&folder);
                        app.coding.projects.refresh = true;
                        app.coding.threads.push(thread);
                        app.coding.send_to(agent, Action::List(folder));
                        if focused {
                            app.select_thread(app.coding.threads.len() - 1, window, cx);
                        }
                    }
                    Err(e) => t.notice = Some(format!("Couldn’t create worktree. {e}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Shows a project file in place of the changes.
    pub(super) fn open_code_source(
        &mut self,
        path: String,
        line: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let t = self.coding.current_mut();
        let (Some(place), Some(folder)) = (t.place().cloned(), t.folder.clone()) else {
            return;
        };
        let key = t.key();
        t.repo.revision += 1;
        let revision = t.repo.revision;
        if t.panel != Panel::Changes {
            t.panel = Panel::Changes;
            t.repo.refresh = true;
        }
        t.repo.source = None;
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let (path, result) = background
                .spawn(async move {
                    // The conversation names files by their path in the folder.
                    let file = std::path::Path::new(&path);
                    let result = git::source(&place, file)
                        .or_else(|error| git::source(&folder, file).map_err(|_| error))
                        .map(|text| text.lines().map(|line| line.to_owned().into()).collect());
                    (path, result)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(t) = app
                    .coding
                    .threads
                    .iter_mut()
                    .find(|t| t.key() == key && t.repo.revision == revision)
                {
                    match result {
                        Ok(lines) => t.repo.source = Some(Source::new(path, lines, line)),
                        Err(e) => t.notice = Some(format!("Couldn’t load file. {e}")),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Undoes the latest turn's edits to one file, once they are confirmed.
    pub(super) fn undo_code(&mut self, path: String, cx: &mut Context<Self>) {
        let t = self.coding.current();
        if self.coding.occupied(t) || !t.can_undo(&path) {
            return;
        }
        let t = self.coding.current_mut();
        let key = t.key();
        let patch = t.repo.patches.iter().find(|patch| patch.path == path);
        let (Some(folder), Some(before), Some(patch), Some(turn)) = (
            t.place().cloned(),
            t.repo.baseline.clone(),
            patch.and_then(|patch| patch.text.clone().ok()),
            t.turns.last().map(|turn| turn.diff.clone()),
        ) else {
            return;
        };
        t.repo.undo = None;
        t.repo.action = true;
        let worker = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = worker
                .spawn(async move { git::undo(&folder, &before, &path, &patch, &turn) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(t) = app.coding.threads.iter_mut().find(|t| t.key() == key) {
                    t.repo.action = false;
                    t.repo.refresh = true;
                    t.notice = Some(match result {
                        Ok(()) => {
                            "File restored. The transcript still shows the original turn.".into()
                        }
                        Err(e) => e.to_string(),
                    });
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}

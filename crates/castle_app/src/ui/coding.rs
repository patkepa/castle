//! Window-scoped coding threads. No Castle connection, note context or library
//! persistence participates in a coding request.
mod transcript;
mod view;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
};

use castle_runtime::coding::{
    Action, Approval, Client, Event, Key, Recent, Turn, Update, Workspace,
};
use gpui::{Context, Entity, Focusable, PathPromptOptions, ScrollHandle, Window, prelude::*, px};
use gpui_kit::component::input::{InputEvent, TextareaState};

use super::CastleApp;
use crate::route::Route;

#[derive(Default)]
pub(super) struct Coding {
    client: Option<Client>,
    generation: u64,
    connection: Connection,
    owner: Option<String>,
    threads: Vec<Thread>,
    selected: usize,
    recent: HashMap<PathBuf, Vec<Recent>>,
    notice: Option<String>,
    #[cfg(test)]
    commands: Vec<Action>,
}

#[derive(Default)]
enum Connection {
    #[default]
    Checking,
    Missing,
    SignedOut,
    SigningIn,
    Failed,
    Ready(String),
}

struct Thread {
    draft: Entity<TextareaState>,
    folder: Option<Workspace>,
    id: Option<String>,
    model: String,
    turns: Vec<Turn>,
    expanded: HashSet<(usize, usize)>,
    scroll: ScrollHandle,
    activity: Activity,
    approvals: VecDeque<Approval>,
    notice: Option<String>,
}

#[derive(PartialEq)]
enum Activity {
    Idle,
    Resuming,
    Working,
    Stopping,
}

impl Thread {
    fn new(folder: Option<Workspace>, window: &mut Window, cx: &mut Context<CastleApp>) -> Self {
        let draft = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .soft_wrap(true)
                .submit_on_enter(true)
                .placeholder("Ask Codex to make a change or explain the code…")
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
            draft,
            folder,
            id: None,
            model: String::new(),
            turns: vec![],
            expanded: HashSet::new(),
            scroll: ScrollHandle::new(),
            activity: Activity::Idle,
            approvals: VecDeque::new(),
            notice: None,
        }
    }

    fn key(&self) -> Key {
        self.draft.entity_id().as_u64()
    }

    fn title(&self) -> String {
        self.turns
            .first()
            .and_then(|turn| turn.prompt.lines().next())
            .map(|s| s.chars().take(80).collect())
            .unwrap_or_else(|| "New thread".into())
    }

    fn folder_name(&self) -> Option<String> {
        Some(
            self.folder
                .as_ref()?
                .path()
                .file_name()?
                .to_string_lossy()
                .into_owned(),
        )
    }

    fn busy(&self) -> bool {
        self.activity != Activity::Idle
    }

    fn update(&mut self, update: Update) {
        let follow = self.scroll.max_offset().y + self.scroll.offset().y < px(60.);
        match update {
            Update::Opened { id, model, history } => {
                self.id = Some(id);
                self.model = model;
                if let Some(history) = history {
                    self.turns = history;
                    self.activity = Activity::Idle;
                    self.scroll.scroll_to_bottom();
                }
            }
            Update::Approval(approval) => self.approvals.push_back(approval),
            Update::Resolved(request) => self.approvals.retain(|a| a.request != request),
            Update::Finished(error) => {
                self.approvals.clear();
                if self.activity == Activity::Resuming {
                    self.id = None;
                    self.notice = error;
                } else if let Some(turn) = self.turns.last_mut() {
                    turn.error = error;
                }
                self.activity = Activity::Idle;
            }
            other => {
                let Some(turn) = self.turns.last_mut() else {
                    return;
                };
                match other {
                    Update::Text { id, delta } => turn.text(id, delta),
                    Update::Output { id, delta } => turn.output(&id, &delta),
                    Update::Item(item) => turn.put(item),
                    Update::Diff(diff) => turn.diff = diff,
                    _ => unreachable!(),
                }
            }
        }
        if follow {
            self.scroll.scroll_to_bottom();
        }
    }
}

impl Coding {
    fn current(&self) -> &Thread {
        &self.threads[self.selected]
    }

    fn current_mut(&mut self) -> &mut Thread {
        &mut self.threads[self.selected]
    }

    fn send(&mut self, action: Action) -> bool {
        #[cfg(test)]
        if self.client.is_none() {
            self.commands.push(action);
            return true;
        }
        self.client
            .as_ref()
            .is_some_and(|client| client.send(action))
    }

    fn event(&mut self, event: Event, cx: &mut Context<CastleApp>) {
        match event {
            Event::MissingCli => self.connection = Connection::Missing,
            Event::SignedOut(message) => {
                if self.owner.take().is_some() {
                    self.recent.clear();
                    self.threads.clear();
                    self.selected = 0;
                }
                self.notice = message;
                self.connection = Connection::SignedOut;
            }
            Event::Disconnected(error) => {
                self.client = None;
                self.notice = Some(error);
                self.connection = Connection::Failed;
                for thread in self.threads.iter_mut().filter(|t| t.busy()) {
                    thread.update(Update::Finished(Some(
                        "Connection lost. Check the folder before retrying.".into(),
                    )));
                }
            }
            Event::OpenBrowser(url) => cx.open_url(&url),
            Event::Ready { plan, owner } => {
                if self
                    .owner
                    .as_ref()
                    .is_some_and(|previous| *previous != owner)
                {
                    // A reconnect may have picked up a different CLI login.
                    // Never attach a previous account's threads to it.
                    self.recent.clear();
                    self.threads.clear();
                    self.selected = 0;
                }
                self.owner = Some(owner);
                let first = !matches!(self.connection, Connection::Ready(_));
                self.connection = Connection::Ready(plan);
                if first
                    && let Some(folder) = self
                        .threads
                        .get(self.selected)
                        .and_then(|t| t.folder.clone())
                {
                    self.send(Action::List(folder));
                }
            }
            Event::Recent(path, threads) => {
                self.recent.insert(path, threads);
            }
            Event::Notice(message) => self.notice = Some(message),
            Event::Thread(key, update) => {
                if let Some(thread) = self.threads.iter_mut().find(|t| t.key() == key) {
                    thread.update(update);
                }
            }
        }
        cx.notify();
    }
}

impl CastleApp {
    pub(super) fn ensure_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.route == Route::Code
            && self.coding.threads.is_empty()
            && self.library_state.snapshot().is_some()
        {
            self.coding.threads.push(Thread::new(None, window, cx));
            // Headless shell navigation tests must never launch a real CLI.
            if self.coding.generation == 0 && !cfg!(test) {
                self.connect_code(cx);
            }
        }
    }

    fn connect_code(&mut self, cx: &mut Context<Self>) {
        self.coding.connection = Connection::Checking;
        self.coding.notice = None;
        self.coding.generation += 1;
        let generation = self.coding.generation;
        let (send, receive) = async_channel::bounded(256);
        self.coding.client = Some(Client::connect(move |event| {
            let _ = send.send_blocking(event);
        }));
        cx.spawn(async move |this, cx| {
            while let Ok(event) = receive.recv().await {
                let result = this.update(cx, |this, cx| {
                    if this.coding.generation != generation {
                        return false;
                    }
                    this.coding.event(event, cx);
                    while let Ok(event) = receive.try_recv() {
                        this.coding.event(event, cx);
                    }
                    true
                });
                if !matches!(result, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
        cx.notify();
    }

    pub(super) fn code_activity(&self) -> Option<(&'static str, u32)> {
        if self.coding.threads.iter().any(|t| !t.approvals.is_empty()) {
            Some(("Approval needed", crate::theme::WAITING))
        } else if self.coding.threads.iter().any(Thread::busy) {
            Some(("Working", crate::theme::ACCENT))
        } else {
            None
        }
    }

    fn select_thread(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.coding.selected = index;
        window.focus(&self.coding.current().draft.focus_handle(cx), cx);
        self.close_sidebar_overlay(cx);
        cx.notify();
    }

    fn new_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.coding.current().folder.clone();
        let thread = Thread::new(folder, window, cx);
        self.coding.threads.push(thread);
        self.select_thread(self.coding.threads.len() - 1, window, cx);
    }

    fn close_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let thread = self.coding.current();
        if thread.busy() || !thread.draft.read(cx).value().is_empty() {
            return;
        }
        let key = thread.key();
        let folder = thread.folder.clone();
        self.coding.send(Action::Close(key));
        self.coding.threads.remove(self.coding.selected);
        if self.coding.threads.is_empty() {
            self.coding
                .threads
                .push(Thread::new(folder.clone(), window, cx));
        }
        if let Some(folder) = folder {
            self.coding.send(Action::List(folder));
        }
        self.select_thread(self.coding.threads.len() - 1, window, cx);
    }

    fn resume_thread(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.coding.current().folder.clone() else {
            return;
        };
        if let Some(index) = self
            .coding
            .threads
            .iter()
            .position(|t| t.id.as_deref() == Some(id))
        {
            return self.select_thread(index, window, cx);
        }
        let current = self.coding.current();
        if current.busy()
            || current.id.is_some()
            || !current.turns.is_empty()
            || !current.draft.read(cx).value().is_empty()
        {
            self.new_thread(window, cx);
        }
        let key = self.coding.current().key();
        if self.coding.send(Action::Resume {
            key,
            folder,
            id: id.to_owned(),
        }) {
            let thread = self.coding.current_mut();
            thread.id = Some(id.to_owned());
            thread.activity = Activity::Resuming;
            thread.notice = None;
            self.select_thread(self.coding.selected, window, cx);
        }
    }

    fn choose_code_folder(&mut self, checkout: bool, window: &mut Window, cx: &mut Context<Self>) {
        let thread = self.coding.current();
        if self.chooser_open || thread.id.is_some() || thread.busy() || !thread.turns.is_empty() {
            return;
        }
        let key = thread.key();
        self.chooser_open = true;
        let selection = (!checkout).then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some("Open project".into()),
            })
        });
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result: anyhow::Result<Option<Workspace>> = async {
                let path = if let Some(selection) = selection {
                    let Some(path) = selection.await??.and_then(|mut paths| paths.pop()) else {
                        return Ok(None);
                    };
                    path
                } else {
                    std::env::current_dir()?
                };
                executor
                    .spawn(async move { Workspace::open(&path).map(Some) })
                    .await
            }
            .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.chooser_open = false;
                cx.notify();
                let Some(thread) = this
                    .coding
                    .threads
                    .iter_mut()
                    .find(|t| t.key() == key && t.id.is_none() && !t.busy())
                else {
                    return;
                };
                match result {
                    Ok(Some(folder)) => {
                        thread.folder = Some(folder.clone());
                        thread.notice = None;
                        this.coding.send(Action::List(folder));
                        if this.route == Route::Code && this.coding.current().key() == key {
                            window.focus(&this.coding.current().draft.focus_handle(cx), cx);
                        }
                    }
                    Ok(None) => {}
                    Err(error) => thread.notice = Some(format!("Couldn’t open project. {error}")),
                }
            });
        })
        .detach();
    }

    fn send_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let thread = self.coding.current();
        if thread.busy()
            || self.chat_visible()
            || self.chooser_open
            || self.search_palette.is_some()
            || !matches!(self.coding.connection, Connection::Ready(_))
        {
            return;
        }
        let Some(folder) = thread.folder.clone() else {
            return;
        };
        let prompt = thread.draft.read(cx).value().trim().to_owned();
        if prompt.is_empty() {
            return;
        }
        let action = Action::Send {
            key: thread.key(),
            folder,
            id: thread.id.clone(),
            prompt: prompt.clone(),
        };
        if !self.coding.send(action) {
            return;
        }
        let thread = self.coding.current_mut();
        thread.notice = None;
        thread.activity = Activity::Working;
        thread.turns.push(Turn {
            prompt,
            ..Turn::default()
        });
        thread.scroll.scroll_to_bottom();
        thread
            .draft
            .update(cx, |draft, cx| draft.set_value("", window, cx));
        window.focus(&thread.draft.focus_handle(cx), cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests;

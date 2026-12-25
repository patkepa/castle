//! Window-scoped coding threads. Library content enters a draft only through
//! an explicit action. The local Codex CLI owns the conversation history.
mod actions;
mod library;
mod panels;
mod recovery;
mod repository;
mod review;
mod settings;
mod suggestions;
mod transcript;
mod usage;
mod view;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
};

use castle_runtime::coding::{
    AccountUsage, Action, Approval, Attachment, Client, Content, Event, Item, Key, Model, Options,
    Question, Recent, Turn, Update, Workspace,
};
use gpui::{Context, Entity, Focusable, PathPromptOptions, ScrollHandle, Window, prelude::*, px};
use gpui_kit::component::input::{InputEvent, TextareaState};

use super::CastleApp;
use crate::route::Route;

#[derive(Default)]
pub(super) struct Coding {
    client: Option<Client>,
    generation: u64,
    cursors: HashMap<PathBuf, String>,
    models: Vec<Model>,
    models_loading: bool,
    model_error: Option<String>,
    account_usage: Option<AccountUsage>,
    preferences: recovery::Preferences,
    cache: Option<PathBuf>,
    close_confirmed: bool,
    journal: Option<gpui::Task<()>>,
    ticker: Option<gpui::Task<()>>,
    dirty: bool,
    visible: bool,
    pending_prompt: Option<String>,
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

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Message {
    prompt: String,
    options: Options,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Panel {
    #[default]
    None,
    Changes,
    Settings,
    Manage,
    Find,
    Projects,
}

struct Questions {
    request: u64,
    questions: Vec<Question>,
    answers: Vec<(String, String)>,
}

struct Thread {
    page_focus: gpui::FocusHandle,
    draft: Entity<TextareaState>,
    field: Entity<TextareaState>,
    answer: Entity<TextareaState>,
    panel: Panel,
    title: Option<String>,
    options: Options,
    repo: repository::Repository,
    review: review::Review,
    queue: VecDeque<Message>,
    steering: Option<Message>,
    dispatch: bool,
    queue_paused: bool,
    last_question: Option<u64>,
    started: Option<std::time::Instant>,
    unread: bool,
    older: Option<String>,
    usage: String,
    questions: VecDeque<Questions>,
    skills: Vec<(String, PathBuf)>,
    files: Vec<PathBuf>,
    query: Option<String>,
    suggestions: suggestions::Suggestions,
    history: Option<usize>,
    images: Vec<tempfile::TempPath>,
    archived: bool,
    collapsed_plan: bool,
    last_result: Option<&'static str>,
    recovered: Option<Message>,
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
    Preparing,
    Compacting,
    Archiving,
    Working,
    Stopping,
}

impl Thread {
    fn new(
        folder: Option<Workspace>,
        prefs: &recovery::Preferences,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) -> Self {
        let draft = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 5)
                .soft_wrap(true)
                .submit_on_enter(!prefs.newline_on_enter)
                .placeholder("Ask Codex to make a change or explain the code…")
        });
        let field = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 2)
                .submit_on_enter(true)
        });
        let answer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 3)
                .placeholder("Type an answer…")
        });
        for input in [&field, &answer] {
            cx.subscribe(input, |_, _, _: &InputEvent, cx| cx.notify())
                .detach();
        }
        cx.subscribe(&draft, |this, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.coding.dirty = true;
                this.code_suggest(input, cx);
            }
            if matches!(
                event,
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur
            ) {
                cx.notify();
            }
        })
        .detach();
        Self {
            page_focus: cx.focus_handle(),
            draft,
            field,
            answer,
            panel: Panel::None,
            title: None,
            options: prefs.defaults.options(),
            repo: Default::default(),
            review: review::Review::new(window, cx),
            queue: VecDeque::new(),
            steering: None,
            dispatch: false,
            queue_paused: false,
            last_question: None,
            started: None,
            unread: false,
            older: None,
            usage: String::new(),
            questions: VecDeque::new(),
            skills: vec![],
            files: vec![],
            query: None,
            suggestions: Default::default(),
            history: None,
            images: vec![],
            archived: false,
            collapsed_plan: false,
            last_result: None,
            recovered: None,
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

    fn set_folder(&mut self, folder: Workspace, defaults: &settings::Selection) {
        self.folder = Some(folder);
        self.repo = Default::default();
        self.review.clear();
        self.options = defaults.options();
        self.panel = Panel::None;
        self.notice = None;
        self.query = None;
        self.files.clear();
        self.skills.clear();
        self.images.clear();
    }

    fn key(&self) -> Key {
        self.draft.entity_id().as_u64()
    }

    fn title(&self) -> String {
        if let Some(title) = &self.title {
            return title.clone();
        }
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

    fn waiting(&self) -> bool {
        !self.approvals.is_empty() || !self.questions.is_empty()
    }
    fn has_draft(&self, cx: &gpui::App) -> bool {
        !self.draft.read(cx).value().is_empty()
            || !self.options.attachments.is_empty()
            || !self.review.is_empty(cx)
            || !self.queue.is_empty()
            || self.steering.is_some()
    }
    fn same_checkout(&self, other: &Thread) -> bool {
        if let (Some(a), Some(b)) = (&self.folder, &other.folder) {
            let path = a.git_root.as_deref().unwrap_or(a.path());
            let other = b.git_root.as_deref().unwrap_or(b.path());
            return path.starts_with(other) || other.starts_with(path);
        }
        false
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
            Update::Restored(mut history) => {
                if let Some(pending) = self.turns.pop() {
                    history.push(pending);
                }
                self.turns = history;
                self.expanded.clear();
            }
            Update::Earlier(mut turns) => {
                turns.retain(|t| t.id.is_none() || !self.turns.iter().any(|old| old.id == t.id));
                turns.append(&mut self.turns);
                self.turns = turns;
                self.expanded.clear();
                return;
            }
            Update::OlderCursor(cursor) => self.older = cursor,
            Update::Model(model) => {
                self.model = model;
                self.options.model = None;
                self.options.effort = None;
            }
            Update::Usage(label) => self.usage = label,
            Update::Skills(path, skills) => {
                if self.folder.as_ref().is_some_and(|f| f.path() == path) {
                    self.skills = skills;
                }
            }
            Update::Files(query, mut files) => {
                if self.query.as_ref() == Some(&query)
                    && let Some(folder) = &self.folder
                {
                    files.retain(|p| p.starts_with(folder.path()));
                    self.files = files;
                }
            }
            Update::Renamed(name) => self.title = Some(name),
            Update::Archived => {
                self.archived = true;
                self.activity = Activity::Idle;
            }
            Update::Notice(message) => {
                if self.activity == Activity::Archiving {
                    self.activity = Activity::Idle;
                }
                self.notice = Some(message);
            }
            Update::StopFailed(message) => {
                self.activity = if self.started.is_some() {
                    Activity::Working
                } else {
                    Activity::Compacting
                };
                self.notice = Some(message);
            }
            Update::SteerFailed(message) => {
                if let Some(pending) = self.steering.take() {
                    self.queue.push_front(pending);
                }
                self.dispatch = false;
                self.queue_paused = true;
                self.notice = Some(message);
            }
            Update::Steered(prompt) => {
                self.steering = None;
                if let Some(turn) = self.turns.last_mut() {
                    turn.items.push(Item {
                        id: format!("steer-{}", turn.items.len()),
                        content: Content::User(prompt),
                    });
                }
            }
            Update::Question { request, questions } => self.questions.push_back(Questions {
                request,
                questions,
                answers: vec![],
            }),
            Update::Approval(approval) => self.approvals.push_back(approval),
            Update::Resolved(request) => {
                self.approvals.retain(|a| a.request != request);
                self.questions.retain(|a| a.request != request);
            }
            Update::Finished(error) => {
                self.approvals.clear();
                self.questions.clear();
                if (error.is_some() || self.activity == Activity::Stopping)
                    && !self.queue.is_empty()
                {
                    self.queue_paused = true;
                }
                self.dispatch = !self.queue_paused
                    && error.is_none()
                    && self.activity == Activity::Working
                    && !self.queue.is_empty();
                self.last_result = Some(if self.activity == Activity::Stopping {
                    "Stopped"
                } else if error.is_some() {
                    "Failed"
                } else {
                    "Done"
                });
                self.repo.refresh = true;
                if let Some(pending) = self.steering.take() {
                    self.queue.push_front(pending);
                    self.queue_paused = true;
                    self.dispatch = false;
                }
                if self.activity == Activity::Resuming {
                    self.id = None;
                    self.notice = error;
                } else if matches!(
                    self.activity,
                    Activity::Compacting | Activity::Archiving | Activity::Preparing
                ) || (self.activity == Activity::Stopping && self.started.is_none())
                {
                    if let Some(msg) = self.recovered.take() {
                        self.queue_paused = true;
                        self.queue.push_front(msg);
                    }
                    self.notice = error;
                } else if let Some(turn) = self.turns.last_mut() {
                    turn.duration_ms = self.started.take().map(|t| t.elapsed().as_millis() as u64);
                    turn.rebuild_diff();
                    turn.error = error;
                }
                self.activity = Activity::Idle;
            }
            other => {
                if self.activity == Activity::Compacting
                    || (self.activity == Activity::Stopping && self.started.is_none())
                {
                    return;
                }
                let Some(turn) = self.turns.last_mut() else {
                    return;
                };
                match other {
                    Update::TurnId(id) => turn.id = Some(id),
                    Update::Plan(plan) => turn.plan = plan,
                    Update::Text { id, delta } => turn.text(id, delta),
                    Update::Output { id, delta } => turn.output(&id, &delta),
                    Update::Item(item) => {
                        // Keep an open diff in step with edits as they land.
                        self.repo.refresh |= matches!(
                            &item.content,
                            Content::Activity { label, diff: true, .. } if label.starts_with("Done")
                        );
                        turn.put(item);
                    }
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
                    self.reset_account(cx);
                    self.recent.clear();
                    self.threads.clear();
                    self.selected = 0;
                }
                self.notice = message;
                self.connection = Connection::SignedOut;
            }
            Event::Disconnected(error) => {
                self.client = None;
                self.models_loading = false;
                self.account_usage = None;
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
                let changed = self
                    .owner
                    .as_ref()
                    .is_some_and(|previous| *previous != owner);
                if changed {
                    // A reconnect may have picked up a different CLI login.
                    // Never attach a previous account's threads to it.
                    self.reset_account(cx);
                    self.recent.clear();
                    self.threads.clear();
                    self.selected = 0;
                }
                self.owner = Some(owner);
                let first = changed || !matches!(self.connection, Connection::Ready(_));
                self.connection = Connection::Ready(plan);
                if first {
                    self.refresh_models();
                }
                if first
                    && let Some(folder) = self
                        .threads
                        .get(self.selected)
                        .and_then(|t| t.folder.clone())
                {
                    self.send(Action::List(folder));
                }
            }
            Event::Models(models) => {
                self.models_loading = false;
                self.model_error = None;
                self.models = models;
            }
            Event::ModelsFailed(error) => {
                self.models_loading = false;
                self.model_error = Some(error);
            }
            Event::Limits(usage) => self.account_usage = Some(usage),
            Event::More(path, threads) => self.recent.entry(path).or_default().extend(threads),
            Event::Cursor(path, cursor) => {
                self.cursors.remove(&path);
                if let Some(c) = cursor {
                    self.cursors.insert(path, c);
                }
            }
            Event::Recent(path, threads) => {
                self.recent.insert(path, threads);
            }
            Event::Notice(message) => self.notice = Some(message),
            Event::Thread(key, update) => {
                if let Some(index) = self.threads.iter().position(|t| t.key() == key) {
                    let thread = &mut self.threads[index];
                    if let Update::Renamed(name) = &update
                        && let Some(id) = &thread.id
                    {
                        self.preferences.names.insert(id.clone(), name.clone());
                    }
                    if let Update::Opened { id, .. } = &update
                        && let Some(name) = self.preferences.names.get(id)
                    {
                        thread.title = Some(name.clone());
                    }
                    if matches!(
                        update,
                        Update::Finished(_) | Update::Approval(_) | Update::Question { .. }
                    ) && thread.activity != Activity::Resuming
                        && (!self.visible || index != self.selected)
                    {
                        thread.unread = true;
                        if self.preferences.notify {
                            recovery::notify(match update {
                                Update::Finished(None) => 0,
                                Update::Finished(Some(_)) => 1,
                                _ => 2,
                            });
                        }
                    }
                    if matches!(
                        update,
                        Update::Opened { .. }
                            | Update::Finished(_)
                            | Update::Renamed(_)
                            | Update::Steered(_)
                            | Update::SteerFailed(_)
                            | Update::Archived
                    ) {
                        self.dirty = true;
                    }
                    if matches!(update, Update::Archived)
                        && let Some(id) = &thread.id
                    {
                        self.preferences.pins.remove(id);
                        self.preferences.names.remove(id);
                        for recent in self.recent.values_mut() {
                            recent.retain(|r| r.id != *id);
                        }
                    }
                    let model_changed = matches!(
                        update,
                        Update::Opened { .. } | Update::Model(_) | Update::Archived
                    );
                    thread.update(update);
                    if model_changed {
                        self.remember_model(index);
                    }
                }
            }
        }
        cx.notify();
    }
}

impl CastleApp {
    pub(super) fn ensure_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.coding.visible = self.route == Route::Code && window.is_window_active();
        if self.route == Route::Code
            && self.coding.threads.is_empty()
            && self.library_state.snapshot().is_some()
        {
            self.coding
                .threads
                .push(Thread::new(None, &self.coding.preferences, window, cx));
            // Headless shell navigation tests must never launch a real CLI.
            if self.coding.generation == 0 && !cfg!(test) {
                self.connect_code(cx);
            }
        }
        if self.coding.threads.is_empty() {
            return;
        }
        self.sync_code(window, cx);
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
        if self.coding.threads.iter().any(Thread::waiting) {
            Some(("Input needed", crate::theme::WAITING))
        } else if self.coding.threads.iter().any(Thread::busy) {
            Some(("Working", crate::theme::ACCENT))
        } else if self.coding.threads.iter().any(|t| t.unread) {
            Some(("New result", crate::theme::ACCENT))
        } else {
            None
        }
    }

    pub(super) fn search_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.coding.connection, Connection::Ready(_))
            && let Some(t) = self.coding.threads.get(self.coding.selected)
            && t.folder.is_some()
            && !t.waiting()
        {
            if t.panel == Panel::Find {
                window.focus(&t.field.focus_handle(cx), cx);
            } else {
                self.set_code_panel(Panel::Find, window, cx);
            }
        }
    }

    pub(super) fn focus_code_activity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.route != Route::Code || self.coding.threads.is_empty() {
            return;
        }
        let threads = &self.coding.threads;
        let next = (1..=threads.len()).map(|n| (self.coding.selected + n) % threads.len());
        let index = next
            .clone()
            .find(|&i| threads[i].waiting())
            .or_else(|| next.clone().find(|&i| threads[i].unread));
        if let Some(index) = index {
            self.select_thread(index, window, cx);
        } else if self.coding.current().folder.is_some()
            && matches!(self.coding.connection, Connection::Ready(_))
        {
            self.set_code_panel(Panel::None, window, cx);
        }
    }

    fn select_thread(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.coding.selected = index;
        self.coding.current_mut().unread = false;
        self.coding.current_mut().panel = Panel::None;
        window.focus(&self.coding.current().draft.focus_handle(cx), cx);
        self.close_sidebar_overlay(cx);
        cx.notify();
    }

    fn new_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.coding.current().folder.clone();
        let thread = Thread::new(folder, &self.coding.preferences, window, cx);
        self.coding.threads.push(thread);
        self.select_thread(self.coding.threads.len() - 1, window, cx);
    }

    fn close_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let thread = self.coding.current();
        if thread.busy() || thread.repo.action || thread.has_draft(cx) {
            return;
        }
        let key = thread.key();
        let folder = thread.folder.clone();
        self.coding.send(Action::Close(key));
        self.coding.threads.remove(self.coding.selected);
        self.coding.dirty = true;
        if self.coding.threads.is_empty() {
            self.coding.threads.push(Thread::new(
                folder.clone(),
                &self.coding.preferences,
                window,
                cx,
            ));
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
            || current.has_draft(cx)
        {
            self.new_thread(window, cx);
        }
        let key = self.coding.current().key();
        if self.coding.send(Action::Resume {
            key,
            folder,
            id: id.to_owned(),
        }) {
            let title = self
                .coding
                .recent
                .values()
                .flatten()
                .find(|r| r.id == id)
                .map(|r| r.title.clone());
            let selection = self
                .coding
                .preferences
                .selections
                .get(id)
                .cloned()
                .unwrap_or_default();
            let thread = self.coding.current_mut();
            thread.options = selection.options();
            thread.id = Some(id.to_owned());
            thread.activity = Activity::Resuming;
            thread.title = title;
            thread.notice = None;
            self.select_thread(self.coding.selected, window, cx);
        }
    }

    fn choose_code_folder(&mut self, checkout: bool, window: &mut Window, cx: &mut Context<Self>) {
        let thread = self.coding.current();
        if self.chooser_open || !matches!(self.coding.connection, Connection::Ready(_)) {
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
                if this.route != Route::Code
                    || !matches!(this.coding.connection, Connection::Ready(_))
                    || this
                        .coding
                        .threads
                        .get(this.coding.selected)
                        .is_none_or(|t| t.key() != key)
                {
                    return;
                }
                match result {
                    Ok(Some(folder)) => this.open_code_workspace(folder, None, window, cx),
                    Ok(None) => {}
                    Err(error) => {
                        this.coding.current_mut().notice =
                            Some(format!("Couldn’t open project. {error}"))
                    }
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests;

//! Window-scoped coding threads. Library content enters a draft only through
//! an explicit action. Each thread belongs to one local CLI, which owns its
//! conversation history.
mod actions;
mod asks;
mod attachments;
pub(super) use attachments::Preview;
mod changes;
pub(super) mod commands;
pub(super) mod composer;
mod header;
mod library;
pub(super) use library::add_item;
mod media_preview;
#[cfg(target_os = "macos")]
mod open_in;
mod panels;
pub(super) mod patch;
mod permissions;
mod project_files;
mod project_menu;
mod projects;
mod queue;
mod recovery;
#[cfg(not(target_os = "ios"))]
mod remote;
mod repository;
mod resume;
mod review;
pub(super) use review::Review;
pub(super) mod settings;
mod sidebar;
mod source;
mod steps;
mod suggestions;
pub(super) use suggestions::Category;
#[cfg(not(target_os = "ios"))]
pub(super) mod terminal;
mod thread_menu;
mod titles;
pub(super) mod transcript;
mod usage;
pub(super) mod view;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
};

use castle_runtime::coding::{
    AccountUsage, Action, Agent, Approval, Attachment, CastleContext, Client, Content, ContextKind,
    Event, Item, Key, Model, Options, Permissions, Question, Recent, Turn, Update, Workspace,
};
use gpui::{Context, Entity, Focusable, PathPromptOptions, ScrollHandle, Window, prelude::*, px};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};

use super::{CastleApp, document_tabs::Document};
use crate::{route::Route, theme::StatusTone};

/// Local turn results and the status strings sent to remote Agents.
pub(super) fn agent_tone(status: &str) -> StatusTone {
    match status {
        "Needs input" => StatusTone::Waiting,
        "Working" | "Busy" | "Stopping" => StatusTone::Progress,
        "Done" => StatusTone::Success,
        "Failed" => StatusTone::Danger,
        "Stopped" => StatusTone::Inactive,
        _ => StatusTone::Neutral,
    }
}

/// One CLI's connection, and what belongs to the account it is signed in to.
#[derive(Default)]
struct Backend {
    client: Option<Client>,
    generation: u64,
    connection: Connection,
    owner: Option<String>,
    models: Vec<Model>,
    models_loading: bool,
    model_error: Option<String>,
    account_usage: Option<AccountUsage>,
    preferences: recovery::Preferences,
    cache: Option<PathBuf>,
    recent: HashMap<PathBuf, Vec<Recent>>,
    cursors: HashMap<PathBuf, String>,
    notice: Option<String>,
}

#[derive(Default)]
pub(super) struct Coding {
    #[cfg(not(target_os = "ios"))]
    shares: HashMap<String, remote::Share>,
    #[cfg(not(target_os = "ios"))]
    agent_listener: Option<gpui::Task<()>>,
    codex: Backend,
    claude: Backend,
    /// For a new thread when no other thread is open.
    agent: Agent,
    agent_chosen: bool,
    close_confirmed: bool,
    journal: Option<gpui::Task<()>>,
    ticker: Option<gpui::Task<()>>,
    resume_timer: Option<(i64, gpui::Task<()>)>,
    ai: Option<castle_runtime::ai::Ai>,
    #[cfg(test)]
    title_requests: Vec<titles::Request>,
    dirty: bool,
    visible: bool,
    pending_task: Option<CastleContext>,
    startup: recovery::Startup,
    /// A restored thread to open once its project is.
    reopen: Option<(Agent, recovery::SavedThread)>,
    projects: projects::Projects,
    media: Option<media_preview::Preview>,
    #[cfg(not(target_os = "ios"))]
    terminals: terminal::Terminals,
    threads: Vec<Thread>,
    selected: usize,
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
    /// Ephemeral (device grant, queue item). These messages must never
    /// become local drafts or inherit local permissions after a restart.
    #[serde(skip)]
    remote: Option<(String, String)>,
    /// Only an explicit submission can start a Git command. Restored drafts
    /// contain its editable text and must be submitted again.
    #[serde(skip)]
    command: Option<commands::GitCommand>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Panel {
    #[default]
    None,
    Changes,
    Settings,
    Find,
    Projects,
}

struct Questions {
    request: u64,
    questions: Vec<Question>,
    answers: Vec<(String, String)>,
}

struct Thread {
    #[cfg(not(target_os = "ios"))]
    remote_id: String,
    #[cfg(not(target_os = "ios"))]
    remote_turn: String,
    agent: Agent,
    page_focus: gpui::FocusHandle,
    draft: Entity<TextareaState>,
    field: Entity<TextareaState>,
    answer: Entity<TextareaState>,
    panel: Panel,
    title: Option<String>,
    /// Only the first local submission, without review comments or attachments.
    title_prompt: Option<String>,
    title_task: Option<gpui::Task<()>>,
    /// The title being typed.
    renaming: Option<Entity<InputState>>,
    options: Options,
    permissions: Permissions,
    repo: repository::Repository,
    review: review::Review,
    queue: VecDeque<Message>,
    steering: Option<Message>,
    dispatch: bool,
    local_turn: Option<Options>,
    resume: Option<resume::Pending>,
    queue_paused: bool,
    last_question: Option<u64>,
    started: Option<std::time::Instant>,
    unread: bool,
    older: Option<String>,
    /// Earlier messages exist that aren't here, even while they load.
    partial: bool,
    usage: String,
    questions: VecDeque<Questions>,
    skills: Vec<(String, PathBuf)>,
    files: Vec<PathBuf>,
    query: Option<String>,
    suggestions: suggestions::Suggestions,
    /// Canvas diagrams are rendered off the UI thread, before Send is available.
    loading_context: usize,
    preview: Option<attachments::Preview>,
    history: Option<usize>,
    images: Vec<tempfile::TempPath>,
    archived: bool,
    last_result: Option<&'static str>,
    /// Taken from the composer while the thread is `Preparing`.
    recovered: Option<Message>,
    /// That message waits for the agent to connect and name its models.
    held: bool,
    /// Where the conversation started. Its CLI finds it by this folder.
    folder: Option<Workspace>,
    /// Another checkout of the project, once the agent works there.
    worktree: Option<Workspace>,
    id: Option<String>,
    model: String,
    turns: Vec<Turn>,
    transcript: transcript::Transcript,
    /// The message box had the focus before a request took its place.
    typing: bool,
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

fn placeholder(agent: Agent) -> String {
    format!("Ask {} to make a change or explain the code…", agent.name())
}

impl Thread {
    fn new(
        agent: Agent,
        folder: Option<Workspace>,
        options: Options,
        send_on_enter: bool,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) -> Self {
        let draft = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .soft_wrap(true)
                .submit_on_enter(send_on_enter)
                .placeholder(placeholder(agent))
        });
        let field = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 2)
                .submit_on_enter(true)
                .placeholder("Search loaded messages and thread titles…")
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
                this.coding.startup.focus = None;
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
            agent,
            #[cfg(not(target_os = "ios"))]
            remote_id: remote::id(),
            #[cfg(not(target_os = "ios"))]
            remote_turn: remote::id(),
            page_focus: cx.focus_handle(),
            draft,
            field,
            answer,
            panel: Panel::None,
            title: None,
            title_prompt: None,
            title_task: None,
            renaming: None,
            options,
            permissions: Permissions::Workspace,
            repo: Default::default(),
            review: review::Review::new(window, cx),
            queue: VecDeque::new(),
            steering: None,
            dispatch: false,
            local_turn: None,
            resume: None,
            queue_paused: false,
            last_question: None,
            started: None,
            unread: false,
            older: None,
            partial: false,
            usage: String::new(),
            questions: VecDeque::new(),
            skills: vec![],
            files: vec![],
            query: None,
            suggestions: Default::default(),
            loading_context: 0,
            preview: None,
            history: None,
            images: vec![],
            archived: false,
            last_result: None,
            recovered: None,
            held: false,
            folder,
            worktree: None,
            id: None,
            model: String::new(),
            turns: vec![],
            transcript: Default::default(),
            typing: false,
            activity: Activity::Idle,
            approvals: VecDeque::new(),
            notice: None,
        }
    }

    /// Starts over in another project.
    fn set_folder(&mut self, folder: Workspace, defaults: &settings::Selection) {
        let first = self.folder.is_none();
        self.move_to(folder);
        self.permissions = Permissions::Workspace;
        let mut options = defaults.options();
        if first {
            // Implement with an agent can attach a task before setup.
            self.options
                .attachments
                .retain(|a| matches!(a, Attachment::Castle(_)));
            options.attachments = std::mem::take(&mut self.options.attachments);
        }
        self.options = options;
        self.images.clear();
    }

    /// Changes the project and keeps the message, except what belongs to the
    /// project before.
    fn move_to(&mut self, folder: Workspace) {
        self.resume = None;
        let old = self.folder.replace(folder);
        self.worktree = None;
        let old = old.as_ref().map(Workspace::path);
        let new = self.folder.as_ref().map(Workspace::path);
        if old != new {
            self.permissions = Permissions::Workspace;
        }
        let attachments = &mut self.options.attachments;
        attachments.retain(|attachment| match attachment {
            Attachment::Path(path) => new.is_some_and(|new| path.starts_with(new)),
            Attachment::Skill { path, .. } => old.is_none_or(|old| !path.starts_with(old)),
            Attachment::Image(_) | Attachment::Castle(_) => true,
        });
        self.repo = Default::default();
        self.review.clear();
        self.renaming = None;
        self.panel = Panel::None;
        self.notice = None;
        self.query = None;
        self.suggestions.close();
        self.preview = None;
        self.files.clear();
        self.skills.clear();
    }

    /// Where the agent works.
    fn place(&self) -> Option<&Workspace> {
        self.worktree.as_ref().or(self.folder.as_ref())
    }

    /// Follows the agent to another checkout, or back to its folder. Gives
    /// false if it is there already.
    fn work_in(&mut self, worktree: Option<Workspace>) -> bool {
        let path = worktree.as_ref().or(self.folder.as_ref());
        if path.map(Workspace::path) == self.place().map(Workspace::path) {
            return false;
        }
        self.worktree = worktree;
        self.repo.moved();
        true
    }

    fn set_agent(&mut self, agent: Agent, window: &mut Window, cx: &mut Context<CastleApp>) {
        self.agent = agent;
        self.permissions = Permissions::Workspace;
        self.model.clear();
        // Skills belong to one agent.
        let attachments = &mut self.options.attachments;
        attachments.retain(|a| !matches!(a, Attachment::Skill { .. }));
        self.preview = None;
        self.skills.clear();
        self.files.clear();
        self.query = None;
        self.suggestions.close();
        self.notice = None;
        self.panel = Panel::None;
        self.sync_placeholder(window, cx);
    }

    /// Suggests what to ask until the first message, then leaves the field empty.
    fn sync_placeholder(&self, window: &mut Window, cx: &mut Context<CastleApp>) {
        let text = if self.blank() {
            placeholder(self.agent)
        } else {
            String::new()
        };
        // Setting it always notifies, and this runs before every render.
        if *self.draft.read(cx).presentation().placeholder() != text {
            self.draft
                .update(cx, |draft, cx| draft.set_placeholder(text, window, cx));
        }
    }

    /// On the first visit there is no folder to work in, so there is no chat yet.
    fn needs_folder(&self, projects: &projects::Projects) -> bool {
        self.folder.is_none() && self.turns.is_empty() && projects.saved.folder.is_none()
    }

    /// Whether the agent's question or request is in the message box's place.
    fn asking(&self) -> bool {
        self.waiting() && self.activity != Activity::Stopping
    }

    /// The page's shortcuts need the focus while the message box is `hidden`.
    /// Typing carries on in the box when it is back.
    fn sync_focus(&mut self, hidden: bool, window: &mut Window, cx: &mut Context<CastleApp>) {
        let draft = self.draft.focus_handle(cx);
        if hidden {
            if draft.is_focused(window) {
                self.typing = true;
                window.focus(&self.page_focus, cx);
            }
        } else if (std::mem::take(&mut self.typing) && self.page_focus.is_focused(window))
            || self.answer.focus_handle(cx).is_focused(window)
        {
            window.focus(&draft, cx);
        }
    }

    /// No message has been sent or is on its way.
    fn blank(&self) -> bool {
        self.id.is_none() && self.turns.is_empty() && !self.busy()
    }

    /// Nothing has been sent, so the agent can still change.
    fn unsent(&self) -> bool {
        self.blank() && !self.repo.action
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

    fn blocked(&self) -> bool {
        self.waiting() || matches!(self.activity, Activity::Resuming | Activity::Archiving)
    }

    fn has_composer_draft(&self, cx: &gpui::App) -> bool {
        self.loading_context != 0
            || !self.draft.read(cx).value().is_empty()
            || !self.options.attachments.is_empty()
            || !self.review.is_empty(cx)
    }

    fn has_draft(&self, cx: &gpui::App) -> bool {
        self.has_composer_draft(cx) || !self.queue.is_empty() || self.steering.is_some()
    }

    fn interrupted_draft(&self, cx: &gpui::App) -> bool {
        self.typing && self.has_composer_draft(cx)
    }

    fn can_change(&self) -> bool {
        self.id.is_some() && !self.busy() && !self.repo.action
    }

    fn can_archive(&self, cx: &gpui::App) -> bool {
        self.can_change() && !self.has_draft(cx)
    }

    fn busy(&self) -> bool {
        self.activity != Activity::Idle
    }

    fn update(&mut self, update: Update) {
        let follow = !self.transcript.list.is_following_tail()
            && self.transcript.distance_to_end() < px(60.);
        match update {
            Update::Opened { id, model, history } => {
                self.id = Some(id);
                self.model = model;
                if let Some(history) = history {
                    self.transcript.replace(history.len());
                    self.turns = history;
                    self.activity = Activity::Idle;
                }
            }
            Update::Restored(mut history) => {
                if let Some(pending) = self.turns.pop() {
                    history.push(pending);
                }
                self.transcript.replace(history.len());
                self.turns = history;
            }
            Update::Earlier(mut turns) => {
                let loaded: HashSet<_> =
                    self.turns.iter().filter_map(|t| t.id.as_deref()).collect();
                turns.retain(|t| t.id.as_deref().is_none_or(|id| !loaded.contains(id)));
                let added = turns.len();
                self.transcript.prepend(added);
                turns.append(&mut self.turns);
                self.turns = turns;
                return;
            }
            Update::OlderCursor(cursor) => {
                self.partial = cursor.is_some();
                self.older = cursor;
                return;
            }
            Update::Model(model) => {
                self.model = model;
                self.options.model = None;
                self.options.effort = None;
            }
            Update::Usage(label) => self.usage = label,
            Update::Worktree(worktree) => {
                self.work_in(worktree);
            }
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
            Update::Renamed(name) => {
                self.title_task = None;
                self.title = Some(name);
            }
            Update::Archived => {
                self.title_task = None;
                self.archived = true;
                self.activity = Activity::Idle;
            }
            Update::Missing(message) => {
                self.resume = None;
                self.title_task = None;
                self.id = None;
                self.permissions = Permissions::Workspace;
                self.title = None;
                self.activity = Activity::Idle;
                self.notice = Some(message);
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
                    self.permissions = Permissions::Workspace;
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
                    Update::Diff(diff) => {
                        self.transcript.diff_changed();
                        turn.diff = diff;
                    }
                    _ => unreachable!(),
                }
            }
        }
        if follow {
            self.transcript.follow();
        }
    }
}

impl Coding {
    // iOS uses remote agents and has no local terminal session.
    #[cfg(target_os = "ios")]
    fn terminal_open(&self) -> bool {
        false
    }

    pub(super) fn chat_index(&self, key: Key) -> Option<usize> {
        self.threads.iter().position(|t| t.key() == key)
    }

    pub(super) fn chat_title(&self, key: Key, cx: &gpui::App) -> String {
        self.chat_index(key)
            .map(|i| self.threads[i].list_title(cx))
            .unwrap_or_default()
    }

    pub(super) fn selected_thread_key(&self) -> Option<Key> {
        self.threads.get(self.selected).map(Thread::key)
    }

    pub(super) fn is_agent_draft(&self, focus: &gpui::FocusHandle, cx: &gpui::App) -> bool {
        self.threads
            .get(self.selected)
            .is_some_and(|thread| thread.draft.focus_handle(cx) == *focus)
    }

    fn current(&self) -> &Thread {
        &self.threads[self.selected]
    }

    fn current_mut(&mut self) -> &mut Thread {
        &mut self.threads[self.selected]
    }

    /// The agent of the selected thread.
    fn agent(&self) -> Agent {
        let thread = self.threads.get(self.selected);
        thread.map_or(self.agent, |thread| thread.agent)
    }

    fn backend(&self, agent: Agent) -> &Backend {
        match agent {
            Agent::Codex => &self.codex,
            Agent::Claude => &self.claude,
        }
    }

    fn backend_mut(&mut self, agent: Agent) -> &mut Backend {
        match agent {
            Agent::Codex => &mut self.codex,
            Agent::Claude => &mut self.claude,
        }
    }

    /// The backend of the selected thread.
    fn active(&self) -> &Backend {
        self.backend(self.agent())
    }

    fn active_mut(&mut self) -> &mut Backend {
        self.backend_mut(self.agent())
    }

    fn ready(&self) -> bool {
        self.active().ready()
    }

    fn open(&self) -> bool {
        self.active().open()
    }

    /// Whether another thread is changing the files this one would. A folder
    /// of projects isn't one set of files.
    fn occupied(&self, thread: &Thread) -> bool {
        let Some(folder) = thread.place() else {
            return false;
        };
        if folder.git_root.is_none() && self.projects.is_default(folder.path()) {
            return false;
        }
        self.threads.iter().any(|other| {
            other.key() != thread.key()
                && (other.writing() || other.repo.action)
                && other.checkout() == Some(folder.checkout())
        })
    }

    fn send(&mut self, action: Action) -> bool {
        let agent = match action.key() {
            Some(key) => match self.threads.iter().find(|t| t.key() == key) {
                Some(thread) => thread.agent,
                None => return false,
            },
            None => self.agent(),
        };
        self.send_to(agent, action)
    }

    fn send_to(&mut self, agent: Agent, action: Action) -> bool {
        #[cfg(test)]
        if self.backend(agent).client.is_none() {
            self.commands.push(action);
            return true;
        }
        self.backend(agent)
            .client
            .as_ref()
            .is_some_and(|client| client.send(action))
    }

    /// Lets go of every thread. GPUI waits briefly for the result on quit.
    pub(super) fn close(&mut self) -> impl Future<Output = ()> + use<> {
        let clients = Agent::ALL.map(|agent| self.backend_mut(agent).client.take());
        *self = Self::default();
        let ends = clients.map(|client| client.map(Client::close));
        async move {
            for end in ends.into_iter().flatten() {
                end.await;
            }
        }
    }

    fn pinned(&self, thread: &Thread) -> bool {
        let pins = &self.backend(thread.agent).preferences.pins;
        thread.id.as_ref().is_some_and(|id| pins.contains(id))
    }

    /// Stored threads in this project that aren't open, from every agent that
    /// is connected.
    fn recent_threads(&self, folder: &Workspace) -> Vec<(Agent, &Recent)> {
        let mut recent = vec![];
        for agent in Agent::ALL {
            let backend = self.backend(agent);
            if backend.ready()
                && let Some(threads) = backend.recent.get(folder.path())
            {
                recent.extend(threads.iter().map(|r| (agent, r)));
            }
        }
        recent.retain(|(agent, r)| {
            !self
                .threads
                .iter()
                .any(|t| t.agent == *agent && t.id.as_ref() == Some(&r.id))
        });
        recent
    }

    #[cfg(test)]
    fn event(&mut self, event: Event, cx: &mut Context<CastleApp>) {
        self.receive(Agent::Codex, event, cx);
    }

    /// Asks every connected agent for its threads in this project.
    fn list_threads(&mut self, folder: &Workspace) {
        for agent in Agent::ALL {
            if self.backend(agent).ready() {
                self.send_to(agent, Action::List(folder.clone()));
            }
        }
    }

    /// Ask for history only. Manual and startup resumes use the same project,
    /// account, worktree and permission checks, independently of selection.
    fn resume_chat(&mut self, index: usize, id: &str) -> bool {
        let thread = &self.threads[index];
        let Some(folder) = thread.folder.clone() else {
            return false;
        };
        let agent = thread.agent;
        let permissions = if self
            .backend(agent)
            .preferences
            .full_access
            .get(id)
            .is_some_and(|path| path == folder.path())
        {
            Permissions::FullAccess
        } else {
            Permissions::Workspace
        };
        let action = Action::Resume {
            key: thread.key(),
            folder: folder.clone(),
            id: id.to_owned(),
            permissions,
        };
        if !self.send_to(agent, action) {
            return false;
        }
        let backend = self.backend(agent);
        let worktree = backend.saved_worktree(id, &folder);
        let title = backend.preferences.names.get(id).cloned().or_else(|| {
            backend
                .recent
                .get(folder.path())?
                .iter()
                .find(|r| r.id == id)
                .map(|r| r.title.clone())
        });
        let options = backend
            .preferences
            .selections
            .get(id)
            .map(settings::Selection::options)
            .unwrap_or_default();
        let thread = &mut self.threads[index];
        thread.options = options;
        thread.permissions = permissions;
        thread.id = Some(id.to_owned());
        thread.work_in(worktree);
        thread.activity = Activity::Resuming;
        thread.title = title;
        thread.notice = None;
        self.dirty = true;
        true
    }

    fn new_thread_for(
        &self,
        agent: Agent,
        folder: Option<Workspace>,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) -> Thread {
        let options = self.backend(agent).default_choice().options();
        Thread::new(agent, folder, options, !self.newline_on_enter(), window, cx)
    }

    /// An empty thread in the default folder, or in `fallback` if none is set.
    /// One that can't be opened leaves the thread without a project, as working
    /// in another by surprise would be worse.
    fn new_chat(
        &mut self,
        agent: Agent,
        fallback: Option<Workspace>,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) -> Thread {
        let folder = if self.projects.saved.folder.is_some() {
            self.projects.open_default()
        } else {
            fallback
        };
        self.new_thread_for(agent, folder, window, cx)
    }

    /// Another account must never see this one's threads.
    fn leave_account(&mut self, agent: Agent, cx: &mut Context<CastleApp>) {
        let current = self.agent();
        let selected = self.threads.get(self.selected).map(Thread::key);
        #[cfg(not(target_os = "ios"))]
        self.shares.clear();
        self.reset_account(agent, cx);
        self.threads.retain(|t| t.agent != agent);
        let position = self.threads.iter().position(|t| Some(t.key()) == selected);
        // Past the end, `ensure_code` adds an empty thread for this agent, so
        // the page says what happened instead of showing unrelated work.
        self.selected = position.unwrap_or(self.threads.len());
        self.agent = current;
    }

    fn receive(&mut self, agent: Agent, event: Event, cx: &mut Context<CastleApp>) {
        match event {
            Event::MissingCli => self.backend_mut(agent).connection = Connection::Missing,
            Event::SignedOut(message) => {
                if self.backend_mut(agent).owner.take().is_some() {
                    self.leave_account(agent, cx);
                }
                let backend = self.backend_mut(agent);
                backend.notice = message;
                backend.connection = Connection::SignedOut;
            }
            Event::Disconnected(error) => {
                let backend = self.backend_mut(agent);
                backend.client = None;
                backend.models_loading = false;
                backend.account_usage = None;
                backend.notice = Some(error);
                backend.connection = Connection::Failed;
                let threads = self.threads.iter_mut().filter(|t| t.agent == agent);
                // A held message was never sent. `sync_code` gives it back.
                for thread in threads {
                    thread.title_task = None;
                    thread.title_prompt = None;
                    if !thread.busy() || thread.held {
                        continue;
                    }
                    thread.update(Update::Finished(Some(
                        "Connection lost. Check the folder before retrying.".into(),
                    )));
                }
            }
            Event::OpenBrowser(url) => cx.open_url(&url),
            Event::Ready { plan, owner } => {
                let backend = self.backend(agent);
                let changed = backend.owner.as_ref().is_some_and(|old| *old != owner);
                let first = changed || !backend.ready();
                if changed {
                    // A reconnect may have picked up a different CLI login.
                    self.leave_account(agent, cx);
                }
                let backend = self.backend_mut(agent);
                backend.owner = Some(owner);
                backend.connection = Connection::Ready(plan);
                if first {
                    self.refresh_models(agent);
                    // The other agent may already have restored several projects.
                    let mut paths = HashSet::new();
                    let folders: Vec<_> = self
                        .threads
                        .iter()
                        .filter_map(|t| t.folder.as_ref())
                        .filter(|f| paths.insert(f.path()))
                        .cloned()
                        .collect();
                    for folder in folders {
                        self.send_to(agent, Action::List(folder));
                    }
                }
            }
            Event::Models(models) => {
                let backend = self.backend_mut(agent);
                backend.models_loading = false;
                backend.model_error = None;
                backend.models = models;
            }
            Event::ModelsFailed(error) => {
                let backend = self.backend_mut(agent);
                backend.models_loading = false;
                backend.model_error = Some(error);
            }
            Event::Limits(usage) => self.backend_mut(agent).account_usage = Some(usage),
            Event::More(path, mut threads) => {
                let backend = self.backend_mut(agent);
                backend.apply_titles(&mut threads);
                backend.recent.entry(path).or_default().extend(threads);
            }
            Event::Cursor(path, cursor) => {
                let cursors = &mut self.backend_mut(agent).cursors;
                cursors.remove(&path);
                if let Some(c) = cursor {
                    cursors.insert(path, c);
                }
            }
            Event::Recent(path, mut threads) => {
                let backend = self.backend_mut(agent);
                backend.apply_titles(&mut threads);
                // The CLI can bring a thread back without Castle.
                let archived = &mut backend.preferences.archived;
                archived.retain(|saved| !threads.iter().any(|t| t.id == saved.id));
                backend.recent.insert(path, threads);
            }
            Event::Unarchived(id) => {
                let backend = self.backend_mut(agent);
                let archived = &mut backend.preferences.archived;
                if let Some(index) = archived.iter().position(|saved| saved.id == id) {
                    let saved = archived.remove(index);
                    if agent == Agent::Claude {
                        backend.remember_thread(&id, &saved.path, saved.title.clone());
                    }
                    backend.remember_title(&id, &saved.title);
                    self.reopen = Some((agent, saved));
                    self.dirty = true;
                }
            }
            Event::Notice(message) => self.backend_mut(agent).notice = Some(message),
            Event::Thread(key, update) => {
                // Background streams don't change the sidebar or document tabs.
                // Still apply every delta so the thread is current when selected.
                let background = self.selected_thread_key() != Some(key)
                    && matches!(
                        update,
                        Update::Text { .. }
                            | Update::Output { .. }
                            | Update::Plan(_)
                            | Update::Diff(_)
                            | Update::Usage(_)
                    );
                self.receive_update(agent, key, update, cx);
                if background {
                    return;
                }
            }
        }
        cx.notify();
    }

    fn receive_update(
        &mut self,
        agent: Agent,
        key: Key,
        mut update: Update,
        cx: &mut Context<CastleApp>,
    ) {
        // A thread can change agents before its first message.
        let mut threads = self.threads.iter();
        let Some(index) = threads.position(|t| t.key() == key && t.agent == agent) else {
            return;
        };
        let notify = self.notify();
        let backend = match agent {
            Agent::Codex => &mut self.codex,
            Agent::Claude => &mut self.claude,
        };
        let thread = &mut self.threads[index];
        // Settings are unavailable until the chat opens. A CLI that no longer
        // allows full access must not lock the user out of their conversation.
        if let Update::Finished(Some(error)) = &mut update
            && thread.activity == Activity::Resuming
            && thread.permissions == Permissions::FullAccess
            && let Some(id) = &thread.id
        {
            backend.preferences.full_access.remove(id);
            error.push_str(
                " Full access was reset. Reopen this thread to try again with default permissions.",
            );
        }
        let title_prompt = match &update {
            Update::Finished(None) if thread.activity == Activity::Working => {
                thread.title_prompt.take()
            }
            Update::Finished(_)
            | Update::Restored(_)
            | Update::Missing(_)
            | Update::Archived
            | Update::Renamed(_) => {
                thread.title_prompt = None;
                None
            }
            _ => None,
        };
        match &update {
            Update::Renamed(name) => {
                if let Some(id) = &thread.id {
                    backend.remember_title(id, name);
                }
            }
            Update::Opened { id, history, .. } => {
                if let Some(name) = backend.preferences.names.get(id) {
                    thread.title = Some(name.clone());
                }
                // Claude has no list of threads to ask for, so keep one here.
                if agent == Agent::Claude
                    && history.is_none()
                    && let Some(folder) = &thread.folder
                {
                    backend.remember_thread(id, folder.path(), thread.title());
                }
            }
            Update::Archived => {
                if let (Some(id), Some(folder)) = (&thread.id, &thread.folder) {
                    backend.archive_thread(id, folder.path(), thread.title());
                }
            }
            Update::Missing(_) => {
                if let Some(id) = &thread.id {
                    backend.forget_thread(id);
                }
            }
            // The agent may have switched branches or added a worktree.
            Update::Finished(_) | Update::Worktree(_) => self.projects.refresh = true,
            _ => {}
        }
        if matches!(
            update,
            Update::Finished(_) | Update::Approval(_) | Update::Question { .. }
        ) && thread.activity != Activity::Resuming
            && (!self.visible || index != self.selected)
        {
            thread.unread = true;
            if notify {
                recovery::notify(match update {
                    Update::Finished(None) => 0,
                    Update::Finished(Some(_)) => 1,
                    _ => 2,
                });
            }
        }
        self.dirty |= matches!(
            update,
            Update::Opened { .. }
                | Update::Finished(_)
                | Update::Renamed(_)
                | Update::Steered(_)
                | Update::SteerFailed(_)
                | Update::Archived
                | Update::Missing(_)
                | Update::Worktree(_)
        );
        // A fork starts in a worktree before it has an ID to save that under.
        let placed = matches!(update, Update::Opened { .. } | Update::Worktree(_));
        let settings_changed = matches!(
            update,
            Update::Opened { .. } | Update::Model(_) | Update::Archived
        );
        let refresh_limits = thread.check_limit(&update, backend.account_usage.as_ref());
        thread.update(update);
        if placed {
            backend.remember_worktree(thread);
        }
        if refresh_limits {
            self.send_to(agent, Action::Limits);
        }
        if settings_changed {
            self.remember_settings(index);
        }
        if let Some(prompt) = title_prompt {
            self.request_title(index, prompt, cx);
        }
    }
}

impl Backend {
    fn ready(&self) -> bool {
        matches!(self.connection, Connection::Ready(_))
    }

    /// Whether to show the chat. It is there before the CLI has connected, and
    /// setup is only for one that can't run.
    fn open(&self) -> bool {
        self.ready() || matches!(self.connection, Connection::Checking)
    }

    // A fresh CLI listing knows nothing about locally generated titles.
    fn apply_titles(&self, threads: &mut [Recent]) {
        for thread in threads {
            if let Some(title) = self.preferences.names.get(&thread.id) {
                thread.title.clone_from(title);
            }
        }
    }

    fn remember_title(&mut self, id: &str, name: &str) {
        self.preferences.names.insert(id.into(), name.into());
        for saved in &mut self.preferences.threads {
            if saved.id == id {
                saved.title = name.into();
            }
        }
        for recent in self.recent.values_mut().flatten() {
            if recent.id == id {
                recent.title = name.into();
            }
        }
    }

    fn remember_thread(&mut self, id: &str, path: &std::path::Path, title: String) {
        let threads = &mut self.preferences.threads;
        threads.retain(|saved| saved.id != id);
        threads.insert(
            0,
            recovery::SavedThread {
                id: id.into(),
                path: path.to_owned(),
                title,
            },
        );
        threads.truncate(500);
        self.show_saved_threads();
    }

    /// Saves where a thread's agent works, so that it still shows later.
    fn remember_worktree(&mut self, thread: &Thread) {
        let Some(id) = &thread.id else { return };
        let worktrees = &mut self.preferences.worktrees;
        match &thread.worktree {
            Some(place) => worktrees.insert(id.clone(), place.path().to_owned()),
            None => worktrees.remove(id),
        };
    }

    /// Where a thread's agent worked, if that is still part of its project.
    fn saved_worktree(&self, id: &str, folder: &Workspace) -> Option<Workspace> {
        let place = Workspace::open(self.preferences.worktrees.get(id)?).ok()?;
        (place.project() == folder.project()).then_some(place)
    }

    fn show_saved_threads(&mut self) {
        self.recent.clear();
        for saved in &self.preferences.threads {
            let recent = self.recent.entry(saved.path.clone()).or_default();
            recent.push(Recent {
                id: saved.id.clone(),
                title: saved.title.clone(),
            });
        }
    }

    fn forget_thread(&mut self, id: &str) {
        self.preferences.pins.remove(id);
        self.preferences.names.remove(id);
        self.preferences.selections.remove(id);
        self.preferences.full_access.remove(id);
        self.preferences.worktrees.remove(id);
        self.preferences.threads.retain(|saved| saved.id != id);
        for recent in self.recent.values_mut() {
            recent.retain(|r| r.id != id);
        }
    }
}

impl CastleApp {
    pub(super) fn ensure_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(not(target_os = "ios"))]
        self.listen_for_agents(window, cx);
        self.sync_chat_preview(window, cx);
        let visible = self.route == Route::Code && window.is_window_active();
        let shown = visible && !self.coding.visible;
        self.coding.visible = visible;
        // A window can also open on this page without becoming active.
        if shown || (self.route == Route::Code && !self.coding.projects.loaded) {
            self.load_code_projects();
        }
        if shown {
            // Anything can have happened to the files meanwhile.
            for thread in &mut self.coding.threads {
                thread.repo.refresh = true;
            }
        }
        let first = self.coding.threads.is_empty();
        if self.coding.threads.get(self.coding.selected).is_none()
            && (!first || (self.route == Route::Code && self.library_state.snapshot().is_some()))
        {
            self.open_initial_chat(window, cx);
        }
        if !self.coding.threads.is_empty() {
            #[cfg(not(target_os = "ios"))]
            if self.coding.dirty && !self.coding.shares.is_empty() {
                self.launcher.host.agents_changed();
            }
            self.sync_code(window, cx);
            self.scan_code_projects(cx);
        }
        self.document_tabs.retain_chats(&self.coding);
    }

    /// A paired device can open the first chat while the Mac is on another tab.
    fn open_initial_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.coding.threads.is_empty();
        if first && !self.coding.agent_chosen {
            self.restore_code_agent();
        }
        let agent = self.coding.agent;
        let thread = self.coding.new_chat(agent, None, window, cx);
        if first {
            self.coding.startup.focus = Some(thread.key());
            if self.route == Route::Code {
                window.focus(&thread.draft.focus_handle(cx), cx);
            }
        }
        self.coding.threads.push(thread);
        self.coding.selected = self.coding.threads.len() - 1;
        for agent in Agent::ALL {
            // Headless shell navigation tests must never launch a real CLI.
            if self.coding.backend(agent).generation == 0 && !cfg!(test) {
                self.connect_code(agent, cx);
            }
        }
    }

    fn connect_code(&mut self, agent: Agent, cx: &mut Context<Self>) {
        let backend = self.coding.backend_mut(agent);
        backend.connection = Connection::Checking;
        backend.notice = None;
        backend.generation += 1;
        let generation = backend.generation;
        let (send, receive) = async_channel::bounded(256);
        backend.client = Some(Client::connect(agent, move |event| {
            let _ = send.send_blocking(event);
        }));
        cx.spawn(async move |this, cx| {
            while let Ok(event) = receive.recv().await {
                let result = this.update(cx, |this, cx| {
                    if this.coding.backend(agent).generation != generation {
                        return false;
                    }
                    this.coding.receive(agent, event, cx);
                    while let Ok(event) = receive.try_recv() {
                        this.coding.receive(agent, event, cx);
                    }
                    #[cfg(not(target_os = "ios"))]
                    if !this.coding.shares.is_empty() {
                        this.launcher.host.agents_changed();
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

    /// How many chats need an answer.
    pub(super) fn agents_waiting(&self) -> usize {
        let threads = self.coding.threads.iter();
        threads.filter(|thread| thread.waiting()).count()
    }

    pub(super) fn code_activity(&self) -> Option<(&'static str, StatusTone)> {
        let threads = &self.coding.threads;
        if threads.iter().any(Thread::waiting) {
            return Some(("Input needed", StatusTone::Waiting));
        }
        if threads.iter().any(Thread::busy) {
            return Some(("Working", StatusTone::Progress));
        }
        let unread = threads
            .iter()
            .filter(|t| t.unread)
            .min_by_key(|t| t.last_result != Some("Failed"))?;
        Some(("New result", agent_tone(unread.last_result.unwrap_or(""))))
    }

    pub(super) fn search_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.policy().remote_agents {
            return self.remote_search(window, cx);
        }
        if self.coding.ready()
            && let Some(t) = self.coding.threads.get(self.coding.selected)
            && t.folder.is_some()
            && !t.blocked()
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
        } else if self.coding.current().folder.is_some() && self.coding.ready() {
            self.set_code_panel(Panel::None, window, cx);
        }
    }

    fn select_thread(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_thread(index, cx);
        self.focus_thread_draft(window, cx);
    }

    pub(super) fn activate_thread(&mut self, index: usize, cx: &mut Context<Self>) {
        let previous = self.coding.selected;
        let thread = self.coding.current();
        let index = if previous != index
            && thread.unsent()
            && !thread.has_draft(cx)
            && !thread.waiting()
            && self
                .document_tabs
                .index(&Document::AgentChat(thread.key()))
                .is_none()
        {
            self.remove_current_thread();
            index - usize::from(previous < index)
        } else {
            index
        };
        self.mark_thread_active(index, cx);
    }

    fn remove_current_thread(&mut self) {
        self.coding.send(Action::Close(self.coding.current().key()));
        self.coding.threads.remove(self.coding.selected);
        self.coding.dirty = true;
        self.coding.projects.refresh = true;
    }

    /// The caller has already handled the previous thread.
    fn focus_thread(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.mark_thread_active(index, cx);
        self.focus_thread_draft(window, cx);
    }

    fn mark_thread_active(&mut self, index: usize, cx: &mut Context<Self>) {
        self.coding.startup.focus = None;
        self.coding.dirty |= self.coding.selected != index;
        self.coding.selected = index;
        self.coding.current_mut().unread = false;
        self.coding.current_mut().panel = Panel::None;
        self.track_current_document();
        self.close_sidebar_overlay(cx);
        cx.notify();
    }

    pub(super) fn focus_thread_draft(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.coding.current().draft.focus_handle(cx), cx);
    }

    /// Start in the selected chat's original folder, even if its agent has
    /// moved to a worktree. Reopen the default folder when starting there.
    pub(super) fn new_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.coding.threads.get(self.coding.selected) else {
            return;
        };
        if let Some(folder) = &current.folder
            && !self.coding.projects.is_default(folder.path())
        {
            return self.new_thread_here(window, cx);
        }
        let missing = current.folder.is_none();
        let thread = self.coding.new_chat(current.agent, None, window, cx);
        if missing && let Some(folder) = &thread.folder {
            self.coding.list_threads(folder);
        }
        self.coding.threads.push(thread);
        self.select_thread(self.coding.threads.len() - 1, window, cx);
    }

    /// A new thread in the selected thread's project.
    fn new_thread_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.coding.current();
        let (agent, folder) = (current.agent, current.folder.clone());
        let thread = self.coding.new_thread_for(agent, folder, window, cx);
        self.coding.threads.push(thread);
        self.select_thread(self.coding.threads.len() - 1, window, cx);
    }

    fn close_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let thread = self.coding.current();
        if thread.busy() || thread.repo.action || thread.has_draft(cx) {
            return;
        }
        let (agent, folder) = (thread.agent, thread.folder.clone());
        self.remove_current_thread();
        if self.coding.threads.is_empty() {
            let thread = self.coding.new_chat(agent, folder.clone(), window, cx);
            self.coding.threads.push(thread);
        }
        if let Some(folder) = folder {
            self.coding.list_threads(&folder);
        }
        self.focus_thread(self.coding.threads.len() - 1, window, cx);
    }

    /// Picks who works on a thread. Its draft stays, and so do open settings.
    fn choose_agent(&mut self, agent: Agent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.coding.current().unsent() {
            return;
        }
        self.coding.startup.focus = None;
        let settings = self.coding.current().panel == Panel::Settings;
        if self.coding.agent() != agent {
            self.switch_agent(agent, window, cx);
            let defaults = self.coding.backend(agent).default_choice().options();
            let thread = self.coding.current_mut();
            thread.options.model = defaults.model;
            thread.options.effort = defaults.effort;
            if let Some(folder) = thread.folder.clone()
                && self.coding.backend(agent).ready()
            {
                self.coding.send_to(agent, Action::List(folder));
            }
        }
        self.coding.agent = agent;
        self.coding.agent_chosen = true;
        self.coding.dirty = true;
        if settings {
            self.coding.current_mut().panel = Panel::Settings;
        } else if self.route == Route::Code {
            window.focus(&self.coding.current().draft.focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn switch_agent(&mut self, agent: Agent, window: &mut Window, cx: &mut Context<Self>) {
        if self.coding.agent() != agent {
            // The other agent may have started for its skills or files.
            let key = self.coding.current().key();
            self.coding.send(Action::Close(key));
            self.coding.current_mut().set_agent(agent, window, cx);
        }
    }

    fn resume_thread(
        &mut self,
        agent: Agent,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.coding.current().folder.is_none() {
            return;
        }
        if let Some(index) = self
            .coding
            .threads
            .iter()
            .position(|t| t.agent == agent && t.id.as_deref() == Some(id))
        {
            return self.select_thread(index, window, cx);
        }
        let current = self.coding.current();
        if current.busy()
            || current.id.is_some()
            || !current.turns.is_empty()
            || current.has_draft(cx)
        {
            self.new_thread_here(window, cx);
        }
        self.switch_agent(agent, window, cx);
        if self.coding.resume_chat(self.coding.selected, id) {
            self.select_thread(self.coding.selected, window, cx);
        }
    }

    fn choose_code_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chooser_open {
            return;
        }
        let key = self.coding.current().key();
        self.chooser_open = true;
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open project".into()),
        });
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result: anyhow::Result<Option<Workspace>> = async {
                let Some(path) = selection.await??.and_then(|mut paths| paths.pop()) else {
                    return Ok(None);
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
                    || this
                        .coding
                        .threads
                        .get(this.coding.selected)
                        .is_none_or(|t| t.key() != key)
                {
                    return;
                }
                match result {
                    Ok(Some(folder)) => this.use_code_workspace(folder, window, cx),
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
pub(super) mod tests;

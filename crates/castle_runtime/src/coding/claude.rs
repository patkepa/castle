//! Claude through the user's own, unmodified `claude` CLI, over stdio. Each
//! thread has its own process, started when it is first needed. The CLI signs
//! in, stores conversations and runs tools. Castle never handles credentials.
mod account;
mod history;
mod items;
mod session;

use std::{
    collections::HashMap,
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use serde_json::Value;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::{
        mpsc::{Receiver, Sender, UnboundedReceiver, UnboundedSender, channel, unbounded_channel},
        oneshot,
    },
    time::{interval, sleep_until, timeout},
};
use uuid::Uuid;

use super::{
    AccountUsage, Action, Event, Key, Model, Permissions, SUPPORTED, Turn, Update, UsageLimit,
    Workspace, process,
};
use account::Refused;
use history::Conversation;
use session::Session;

const PAGE: usize = 30;

impl Permissions {
    fn claude_mode(self) -> &'static str {
        match self {
            Self::Workspace => "acceptEdits",
            Self::FullAccess => "bypassPermissions",
        }
    }

    fn claude_settings(self) -> &'static str {
        match self {
            Self::Workspace => {
                r#"{"sandbox":{"enabled":true,"autoAllowBashIfSandboxed":true,"failIfUnavailable":true}}"#
            }
            Self::FullAccess => r#"{"sandbox":{"enabled":false}}"#,
        }
    }
}

pub(super) fn run(receive: UnboundedReceiver<Action>, emit: &dyn Fn(Event)) -> Result<()> {
    ensure!(SUPPORTED, "Local coding requires a desktop computer.");
    let Some((executable, path)) = process::find("claude")? else {
        emit(Event::MissingCli);
        return Ok(());
    };
    let home = env::home_dir().context("Could not locate your home folder.")?;
    let config = env::var_os("CLAUDE_CONFIG_DIR").map_or_else(|| home.join(".claude"), Into::into);
    let cli = Cli {
        executable,
        path,
        projects: config.join("projects"),
        home,
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(Host::new(cli, emit).serve(receive))
}

struct Cli {
    executable: PathBuf,
    path: OsString,
    home: PathBuf,
    projects: PathBuf,
}

impl Cli {
    fn command(&self, folder: &Path) -> Command {
        let mut command = Command::new(&self.executable);
        command
            .args(["--print", "--verbose"])
            .args(["--input-format", "stream-json"])
            .args(["--output-format", "stream-json"])
            .current_dir(folder);
        // A key or another provider in Castle's own environment must not pay
        // for a turn. Keep only where the CLI looks for its sign-in.
        for (name, _) in env::vars_os() {
            let text = name.to_string_lossy();
            if (text.starts_with("ANTHROPIC_") || text.starts_with("CLAUDE"))
                && !matches!(&*text, "CLAUDE_CONFIG_DIR" | "CLAUDE_CODE_OAUTH_TOKEN")
            {
                command.env_remove(&name);
            }
        }
        command
            .env("PATH", &self.path)
            // Either could start a turn after Castle shows the last one ended.
            .env("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1")
            .env("CLAUDE_CODE_DISABLE_CRON", "1");
        command
    }

    fn probe(&self) -> Command {
        let mut command = self.command(&self.home);
        command.args(["--safe-mode", "--no-session-persistence"]);
        command
    }

    fn thread(&self, thread: &Thread, launch: &Launch) -> Command {
        let mut command = self.command(thread.folder.path());
        command
            .arg("--include-partial-messages")
            .args(["--permission-prompt-tool", "stdio"])
            .args(["--permission-mode", launch.permissions.claude_mode()])
            .args(["--settings", launch.permissions.claude_settings()]);
        match &thread.origin {
            Origin::New => {
                command.args(["--session-id", &thread.id]);
            }
            Origin::Stored => {
                command.args(["--resume", &thread.id]);
            }
            Origin::Fork(parent, last) => {
                command
                    .args(["--resume", parent, "--fork-session"])
                    .args(["--session-id", &thread.id]);
                if let Some(last) = last {
                    command.args(["--resume-session-at", last]);
                }
            }
        }
        if let Some(model) = &launch.model {
            command.args(["--model", model]);
        }
        if let Some(effort) = &launch.effort {
            command.args(["--effort", effort]);
        }
        command
    }
}

/// Fixed when a process starts. A change needs a new process.
#[derive(Clone, Debug, Default, PartialEq)]
struct Launch {
    model: Option<String>,
    effort: Option<String>,
    permissions: Permissions,
}

enum Origin {
    New,
    Stored,
    Fork(String, Option<String>),
}

struct Thread {
    folder: Workspace,
    id: String,
    origin: Origin,
}

struct Child<'a> {
    serial: u64,
    session: Session<'a>,
    input: UnboundedSender<Value>,
    launch: Launch,
    gone: oneshot::Receiver<()>,
}

enum Read {
    Resume,
    Older(usize),
    Fork {
        parent: String,
        last: Option<String>,
    },
}

enum Incoming {
    Line(Key, u64, String),
    Exited(Key, u64, String),
    Account(Result<account::Reply>),
    History(Key, Workspace, String, Read, Result<Option<Conversation>>),
}

struct Host<'a> {
    cli: Cli,
    emit: &'a dyn Fn(Event),
    inbox: Receiver<Incoming>,
    post: Sender<Incoming>,
    owner: Option<String>,
    models: Vec<Model>,
    limits: Vec<UsageLimit>,
    probing: bool,
    probed: Option<Instant>,
    serial: u64,
    threads: HashMap<Key, Thread>,
    children: HashMap<Key, Child<'a>>,
}

impl<'a> Host<'a> {
    fn new(cli: Cli, emit: &'a dyn Fn(Event)) -> Self {
        let (post, inbox) = channel(256);
        Self {
            cli,
            emit,
            inbox,
            post,
            owner: None,
            models: vec![],
            limits: vec![],
            probing: false,
            probed: None,
            serial: 0,
            threads: HashMap::new(),
            children: HashMap::new(),
        }
    }

    async fn serve(mut self, mut receive: UnboundedReceiver<Action>) -> Result<()> {
        self.probe();
        let mut timer = interval(Duration::from_secs(1));
        loop {
            tokio::select! {
                action = receive.recv() => match action {
                    Some(action) => self.action(action),
                    None => break,
                },
                Some(incoming) = self.inbox.recv() => self.incoming(incoming)?,
                _ = timer.tick() => self.end_overdue(),
            }
            self.flush();
        }
        for child in self.children.values_mut() {
            child.session.stop();
        }
        self.flush();
        // Closing stdin lets each CLI save its conversation and exit.
        let gone: Vec<_> = self.children.drain().map(|(_, child)| child.gone).collect();
        let _ = timeout(Duration::from_secs(4), async {
            for gone in gone {
                tokio::pin!(gone);
                loop {
                    tokio::select! {
                        _ = &mut gone => break,
                        // Keep reading, or a full pipe would block the exit.
                        _ = self.inbox.recv() => {}
                    }
                }
            }
        })
        .await;
        Ok(())
    }

    fn update(&self, key: Key, update: Update) {
        (self.emit)(Event::Thread(key, update));
    }

    fn flush(&mut self) {
        for child in self.children.values_mut() {
            for message in child.session.outbox.drain(..) {
                let _ = child.input.send(message);
            }
        }
    }

    fn end_overdue(&mut self) {
        let overdue: Vec<_> = self
            .children
            .iter()
            .filter_map(|(&key, child)| Some((key, child.session.overdue()?)))
            .collect();
        for (key, reason) in overdue {
            if let Some(mut child) = self.children.remove(&key) {
                child.session.ended(reason);
            }
        }
    }

    fn probe(&mut self) {
        if self.probing {
            return;
        }
        self.probing = true;
        let command = self.cli.probe();
        let post = self.post.clone();
        tokio::spawn(async move {
            let _ = post
                .send(Incoming::Account(account::probe(command).await))
                .await;
        });
    }

    fn report(&self) {
        (self.emit)(Event::Models(self.models.clone()));
        self.report_limits();
    }

    fn report_limits(&self) {
        (self.emit)(Event::Limits(AccountUsage {
            groups: self.limits.clone(),
            resets: None,
        }));
    }

    fn probed_within(&self, seconds: u64) -> bool {
        self.probed
            .is_some_and(|at| at.elapsed() < Duration::from_secs(seconds))
    }

    fn account(&mut self, result: Result<account::Reply>) -> Result<()> {
        self.probing = false;
        let account::Reply {
            initialized,
            settings,
            usage,
        } = match result {
            Ok(reply) => reply,
            // Losing a refresh must not end the turns that are running.
            Err(error) if self.owner.is_some() => {
                (self.emit)(Event::ModelsFailed(error.to_string()));
                self.report_limits();
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        self.probed = Some(Instant::now());
        let account = account::read(&initialized["account"]);
        let owner = account.as_ref().ok().map(|a| a.owner.clone());
        if self.owner.is_some() && self.owner != owner {
            for child in self.children.values_mut() {
                child.session.stop();
            }
            self.flush();
            self.children.clear();
            self.threads.clear();
        }
        let changed = self.owner != owner;
        self.owner = owner;
        match account {
            Ok(account) => {
                self.models = account::models(&initialized, &settings);
                self.limits = account::limits(&usage);
                if changed {
                    (self.emit)(Event::Ready {
                        plan: account.plan,
                        owner: account.owner,
                    });
                }
                self.report();
            }
            Err(refused) => (self.emit)(Event::SignedOut(match refused {
                Refused::SignedOut => None,
                Refused::NotSubscription => Some(
                    "Claude is set up to use an API key or a cloud provider. Castle only uses a Claude subscription here. Remove that setup, then check again.".into(),
                ),
            })),
        }
        Ok(())
    }

    fn read_history(&self, key: Key, folder: Workspace, id: String, purpose: Read) {
        let projects = self.cli.projects.clone();
        let post = self.post.clone();
        // Long conversations are large files. Other threads must keep moving.
        tokio::task::spawn_blocking(move || {
            let result = history::read(&projects, &id, folder.path());
            let _ = post.blocking_send(Incoming::History(key, folder, id, purpose, result));
        });
    }

    fn action(&mut self, action: Action) {
        match action {
            // Signing in belongs to the CLI. The app keeps the list of threads.
            Action::SignIn | Action::List(_) | Action::More { .. } => {}
            // Archiving only changes Castle's own list.
            Action::Unarchive { id, .. } => (self.emit)(Event::Unarchived(id)),
            Action::Models if self.probed_within(5) && self.owner.is_some() => self.report(),
            Action::Models => self.probe(),
            Action::Limits => {
                if !self.probed_within(60) {
                    self.probe();
                }
            }
            Action::Resume {
                key, folder, id, ..
            } => {
                if let Err(error) = folder.verify() {
                    self.update(key, Update::Finished(Some(error.to_string())));
                } else {
                    self.read_history(key, folder, id, Read::Resume);
                }
            }
            Action::Fork {
                key,
                folder,
                id,
                last_turn,
            } => {
                let purpose = Read::Fork {
                    parent: id.clone(),
                    last: last_turn,
                };
                self.read_history(key, folder, id, purpose);
            }
            Action::Older { key, before } => {
                if let Some(thread) = self.threads.get(&key)
                    && let Ok(before) = before.parse()
                {
                    let (folder, id) = (thread.folder.clone(), thread.stored_id());
                    self.read_history(key, folder, id, Read::Older(before));
                }
            }
            Action::Review {
                key,
                folder,
                id,
                target,
                options,
                permissions,
            } => {
                if let Err(error) = target.checkout.verify() {
                    self.update(key, Update::Finished(Some(error.to_string())));
                    return;
                }
                self.action(Action::Send {
                    key,
                    folder,
                    id,
                    prompt: target.instructions(),
                    options,
                    permissions,
                });
            }
            Action::Send {
                key,
                folder,
                id,
                prompt,
                options,
                permissions,
            } => {
                let launch = Launch {
                    model: options.model,
                    effort: options.effort,
                    permissions,
                };
                if let Some(session) = self.session(key, folder, id, Some(launch)) {
                    session.send(&prompt, &options.attachments);
                }
            }
            Action::Compact {
                key,
                folder,
                permissions,
            } => {
                if !self.threads.contains_key(&key) {
                    let error = "Reopen the thread to compact it.";
                    self.update(key, Update::Finished(Some(error.into())));
                    return;
                }
                let mut launch = self
                    .children
                    .get(&key)
                    .map(|child| child.launch.clone())
                    .unwrap_or_default();
                launch.permissions = permissions;
                if let Some(session) = self.session(key, folder, None, Some(launch)) {
                    session.compact();
                }
            }
            Action::Skills { key, folder } => {
                if let Some(session) = self.session(key, folder, None, None) {
                    session.list_skills();
                }
            }
            Action::Files { key, folder, query } => {
                if let Some(session) = self.session(key, folder, None, None) {
                    session.find_files(query);
                }
            }
            Action::Rename { key, name } => {
                if let Some(child) = self.children.get_mut(&key) {
                    child.session.rename(&name);
                }
                self.update(key, Update::Renamed(name));
            }
            Action::Archive(key) => {
                self.children.remove(&key);
                self.threads.remove(&key);
                self.update(key, Update::Archived);
            }
            Action::Close(key) => {
                self.children.remove(&key);
                self.threads.remove(&key);
            }
            Action::Steer {
                key,
                prompt,
                attachments,
            } => match self.children.get_mut(&key) {
                Some(child) => child.session.steer(prompt, &attachments),
                None => self.update(
                    key,
                    Update::SteerFailed("This turn is no longer available.".into()),
                ),
            },
            Action::Stop(key) => {
                if let Some(child) = self.children.get_mut(&key) {
                    child.session.stop();
                }
            }
            Action::Decide {
                key,
                request,
                allow,
            } => {
                if let Some(child) = self.children.get_mut(&key) {
                    child.session.decide(request, allow);
                }
            }
            Action::Answer {
                key,
                request,
                answers,
            } => {
                if let Some(child) = self.children.get_mut(&key) {
                    child.session.answer(request, answers);
                }
            }
        }
    }

    /// The thread's running session, started or restarted if needed.
    fn session(
        &mut self,
        key: Key,
        folder: Workspace,
        id: Option<String>,
        launch: Option<Launch>,
    ) -> Option<&mut Session<'a>> {
        let problem = if self.owner.is_none() {
            Some("Sign in to Claude to continue.".into())
        } else {
            folder.verify().err().map(|error| error.to_string())
        };
        if let Some(problem) = problem {
            // Suggestions need no error. A turn that was sent does.
            if launch.is_some() {
                self.update(key, Update::Finished(Some(problem)));
            }
            return None;
        }
        let mut after = None;
        if let Some(child) = self.children.get(&key) {
            let same = launch.as_ref().is_none_or(|launch| *launch == child.launch);
            if same || child.session.busy() {
                return self.children.get_mut(&key).map(|c| &mut c.session);
            }
            after = self.children.remove(&key).map(|child| child.gone);
        }
        let thread = self.threads.entry(key).or_insert_with(|| Thread {
            folder: folder.clone(),
            origin: id.as_ref().map_or(Origin::New, |_| Origin::Stored),
            id: id.unwrap_or_default(),
        });
        if matches!(thread.origin, Origin::New) {
            // The folder can still change, and an ID can be used only once.
            thread.folder = folder.clone();
            thread.id = Uuid::new_v4().to_string();
        }
        let launch = launch.unwrap_or_default();
        self.serial += 1;
        let (input, messages) = unbounded_channel();
        let (alive, gone) = oneshot::channel();
        tokio::spawn(drive(
            self.cli.thread(thread, &launch),
            after,
            messages,
            self.post.clone(),
            (key, self.serial),
            alive,
        ));
        let session = Session::new(
            self.emit,
            key,
            folder,
            thread.id.clone(),
            self.owner.clone().unwrap_or_default(),
            launch.permissions,
        );
        let child = Child {
            serial: self.serial,
            session,
            input,
            launch,
            gone,
        };
        Some(
            &mut self
                .children
                .entry(key)
                .insert_entry(child)
                .into_mut()
                .session,
        )
    }

    fn incoming(&mut self, incoming: Incoming) -> Result<()> {
        match incoming {
            Incoming::Account(result) => return self.account(result),
            Incoming::History(key, folder, id, purpose, result) => {
                self.history(key, folder, id, purpose, result);
            }
            Incoming::Exited(key, serial, error) => {
                if self.children.get(&key).is_some_and(|c| c.serial == serial)
                    && let Some(mut child) = self.children.remove(&key)
                {
                    child.session.ended(&error);
                }
            }
            Incoming::Line(key, serial, line) => {
                let Ok(message) = serde_json::from_str::<Value>(&line) else {
                    return Ok(());
                };
                let Some(child) = self.children.get_mut(&key).filter(|c| c.serial == serial) else {
                    return Ok(());
                };
                if message["type"] == "rate_limit_event" {
                    if account::update_limits(&mut self.limits, &message["rate_limit_info"]) {
                        self.report_limits();
                    }
                    return Ok(());
                }
                if let Err(error) = child.session.message(&message) {
                    let changed = child.session.account_changed;
                    child.session.ended(&error.to_string());
                    self.children.remove(&key);
                    if changed {
                        self.probe();
                    }
                } else if message["subtype"] == "init"
                    && let Some(thread) = self.threads.get_mut(&key)
                {
                    thread.origin = Origin::Stored;
                }
            }
        }
        Ok(())
    }

    fn history(
        &mut self,
        key: Key,
        folder: Workspace,
        id: String,
        purpose: Read,
        result: Result<Option<Conversation>>,
    ) {
        let missing = "Claude no longer has this conversation. It may have been cleaned up.";
        let mut conversation = match (result, &purpose) {
            (Ok(Some(conversation)), _) => conversation,
            (Ok(None), Read::Resume) => {
                return self.update(key, Update::Missing(missing.into()));
            }
            (result, purpose) => {
                let error = match result {
                    Err(error) => format!("Couldn’t read this conversation. {error}"),
                    Ok(_) => missing.into(),
                };
                return self.update(
                    key,
                    if matches!(purpose, Read::Older(_)) {
                        Update::Notice(error)
                    } else {
                        Update::Finished(Some(error))
                    },
                );
            }
        };
        let turns = &mut conversation.turns;
        let thread = match purpose {
            Read::Older(before) => {
                turns.truncate(before);
                let (turns, older) = page(conversation.turns);
                self.update(key, Update::Earlier(turns));
                self.update(key, Update::OlderCursor(older));
                return;
            }
            Read::Resume => Thread {
                folder,
                id,
                origin: Origin::Stored,
            },
            Read::Fork { parent, last } => {
                if let Some(last) = &last {
                    let Some(index) = turns
                        .iter()
                        .position(|t| t.id.as_deref() == Some(last.as_str()))
                    else {
                        let error = "Couldn’t find that turn in Claude’s history.";
                        return self.update(key, Update::Finished(Some(error.into())));
                    };
                    turns.truncate(index + 1);
                }
                Thread {
                    folder,
                    id: Uuid::new_v4().to_string(),
                    origin: Origin::Fork(parent, last),
                }
            }
        };
        let (turns, older) = page(conversation.turns);
        self.update(key, Update::OlderCursor(older));
        self.update(
            key,
            Update::Opened {
                id: thread.id.clone(),
                model: conversation.model,
                history: Some(turns),
            },
        );
        self.threads.insert(key, thread);
    }
}

impl Thread {
    /// A fork has no conversation of its own until its first message.
    fn stored_id(&self) -> String {
        match &self.origin {
            Origin::Fork(parent, _) => parent.clone(),
            _ => self.id.clone(),
        }
    }
}

/// The last page of turns, and where the one before it ends.
fn page(mut turns: Vec<Turn>) -> (Vec<Turn>, Option<String>) {
    let start = turns.len().saturating_sub(PAGE);
    let page = turns.split_off(start);
    (page, (start > 0).then(|| start.to_string()))
}

/// Runs one process until it exits, or until its session is dropped.
async fn drive(
    mut command: Command,
    after: Option<oneshot::Receiver<()>>,
    mut messages: UnboundedReceiver<Value>,
    post: Sender<Incoming>,
    (key, serial): (Key, u64),
    _alive: oneshot::Sender<()>,
) {
    if let Some(after) = after {
        // Two processes must not write to the same conversation.
        let _ = timeout(Duration::from_secs(5), after).await;
    }
    let child = command
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) => {
            let error = format!("Could not launch the Claude CLI. {error}");
            let _ = post.send(Incoming::Exited(key, serial, error)).await;
            return;
        }
    };
    let mut input = child.stdin.take();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut stderr = child.stderr.take().unwrap();
    let errors = tokio::spawn(async move {
        let mut tail = vec![];
        let mut buffer = [0; 1024];
        while let Ok(n @ 1..) = stderr.read(&mut buffer).await {
            tail.extend_from_slice(&buffer[..n]);
            let extra = tail.len().saturating_sub(4096);
            tail.drain(..extra);
        }
        String::from_utf8_lossy(&tail).into_owned()
    });
    let mut deadline = None;
    loop {
        tokio::select! {
            message = messages.recv(), if input.is_some() => match message {
                Some(message) => {
                    let line = format!("{message}\n");
                    let write = input.as_mut().unwrap().write_all(line.as_bytes());
                    if !matches!(timeout(Duration::from_secs(30), write).await, Ok(Ok(()))) {
                        break;
                    }
                }
                None => {
                    input = None;
                    deadline = Some(tokio::time::Instant::now() + Duration::from_secs(3));
                }
            },
            line = lines.next_line() => match line {
                Ok(Some(line)) => {
                    if post.send(Incoming::Line(key, serial, line)).await.is_err() {
                        break;
                    }
                }
                _ => break,
            },
            _ = async { sleep_until(deadline.unwrap()).await }, if deadline.is_some() => break,
        }
    }
    drop(input);
    if timeout(Duration::from_secs(1), child.wait()).await.is_err() {
        let _ = child.kill().await;
    }
    let errors = timeout(Duration::from_secs(1), errors).await;
    let detail = errors.ok().and_then(Result::ok).unwrap_or_default();
    let detail = detail.lines().rfind(|line| !line.trim().is_empty());
    let error = match detail {
        Some(detail) => format!("Claude closed the connection. {}", detail.trim()),
        None => "Claude closed the connection. Check the folder before retrying.".into(),
    };
    let _ = post.send(Incoming::Exited(key, serial, error)).await;
}

#[cfg(all(test, unix))]
mod tests;

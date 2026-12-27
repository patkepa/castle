//! Codex app-server v2 over stdio. Request IDs, UI keys and Codex
//! thread/turn IDs have different lifetimes; never route by the selected tab.
mod events;
mod limits;
mod requests;
#[cfg(test)]
mod tests;

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

use super::{
    Action, BranchReview, Event, Key, Options, Permissions, Recent, Turn, Update, Workspace,
    place::Place,
};

enum Input {
    Prompt(String, Options),
    Review(BranchReview, Options),
    Compact,
}

impl Permissions {
    fn codex_sandbox(self) -> &'static str {
        match self {
            Self::Workspace => "workspace-write",
            Self::FullAccess => "danger-full-access",
        }
    }

    fn codex_approval(self) -> &'static str {
        match self {
            Self::Workspace => "on-request",
            Self::FullAccess => "never",
        }
    }

    fn confirmed_by_codex(self, result: &Value) -> bool {
        let sandbox = &result["sandbox"];
        result["approvalPolicy"] == self.codex_approval()
            && result["approvalsReviewer"] == "user"
            && match self {
                Self::Workspace => {
                    sandbox["type"] == "workspaceWrite" && sandbox["networkAccess"] != true
                }
                Self::FullAccess => sandbox["type"] == "dangerFullAccess",
            }
    }
}

enum Pending {
    Initialize,
    Account,
    SignIn,
    List(Workspace, bool),
    Steer(Key, String),
    Config,
    /// The model and effort from the CLI's configuration, if set.
    Models(Option<String>, Option<String>),
    Limits,
    Skills(Key, std::path::PathBuf),
    Files(Key, String),
    Rename(Key, String),
    Archive(Key),
    Unarchive(Workspace, String),
    Compact(Key),
    Older(Key, Option<String>),
    History(Key, String, String),

    Reload(Key, Value),
    Open(Key),
    Start(Key),
    Stop(Key),
    Close,
}

struct Run {
    folder: Workspace,
    place: Place,
    thread: Option<String>,
    turn: Option<String>,
    // None for a history-only resume, or once the turn has started.
    input: Option<Input>,
    permissions: Permissions,
    resuming: bool,
    compacting: bool,
    questions: HashMap<u64, (Value, Vec<String>)>,
    stopping: bool,
    patches: HashMap<String, String>,
    approvals: HashMap<u64, Value>,
}

struct Loaded {
    id: String,
    permissions: Permissions,
}

pub(super) struct Server<'a> {
    emit: &'a dyn Fn(Event),
    pub(super) outbox: Vec<Value>,
    sequence: u64,
    pending: HashMap<u64, (Instant, Pending)>,
    login: Option<String>,
    account: Option<String>,
    limits: limits::Limits,
    loaded: HashMap<Key, Loaded>,
    runs: HashMap<Key, Run>,
}

impl<'a> Server<'a> {
    pub(super) fn new(emit: &'a dyn Fn(Event)) -> Self {
        let mut server = Self {
            emit,
            outbox: vec![],
            sequence: 0,
            pending: HashMap::new(),
            login: None,
            account: None,
            limits: Default::default(),
            loaded: HashMap::new(),
            runs: HashMap::new(),
        };
        server.call(
            Pending::Initialize,
            "initialize",
            json!({
                "clientInfo":{"name":"castle","title":"Castle","version":env!("CARGO_PKG_VERSION")}
            }),
        );
        server
    }

    fn call(&mut self, pending: Pending, method: &str, params: Value) {
        self.sequence += 1;
        let id = self.sequence;
        self.pending.insert(id, (Instant::now(), pending));
        self.outbox
            .push(json!({"id":id,"method":method,"params":params}));
    }

    pub(super) fn check_timeout(&mut self) -> Result<()> {
        // Only time out unanswered RPCs. A turn, including builds or time
        // waiting for human approval, has no arbitrary wall clock limit.
        let expired: Vec<_> = self
            .pending
            .iter()
            .filter_map(|(&id, (at, _))| (at.elapsed() >= Duration::from_secs(60)).then_some(id))
            .collect();
        for id in expired {
            if let Some((_, pending)) = self.pending.remove(&id) {
                self.failed(pending, "Codex did not respond within 60 seconds.")?;
            }
        }
        Ok(())
    }

    fn update(&self, key: Key, event: Update) {
        (self.emit)(Event::Thread(key, event));
    }

    fn finish(&mut self, key: Key, error: Option<String>) {
        if self.runs.remove(&key).is_some() {
            self.pending.retain(
                |_, (_, op)| !matches!(op, Pending::Start(k) | Pending::Stop(k) | Pending::Compact(k) | Pending::Steer(k,_) if *k == key),
            );
            self.update(key, Update::Finished(error));
        }
    }

    pub(super) fn action(&mut self, action: Action) {
        match action {
            Action::SignIn if self.login.is_none() => {
                self.call(
                    Pending::SignIn,
                    "account/login/start",
                    json!({"type":"chatgpt"}),
                );
            }
            Action::SignIn => {}
            Action::List(folder) => self.list(folder, None),
            Action::More { folder, cursor } => self.list(folder, Some(cursor)),
            Action::Resume {
                key,
                folder,
                id,
                permissions,
            } => self.open(key, folder, Some(id), None, permissions, None),
            Action::Fork {
                key,
                folder,
                id,
                last_turn,
            } => self.open(
                key,
                folder,
                None,
                None,
                Permissions::Workspace,
                Some((id, last_turn)),
            ),
            Action::Send {
                key,
                folder,
                id,
                prompt,
                options,
                permissions,
            } => self.open(
                key,
                folder,
                id,
                Some(Input::Prompt(prompt, options)),
                permissions,
                None,
            ),
            Action::Review {
                key,
                folder,
                id,
                target,
                options,
                permissions,
            } => self.open(
                key,
                folder,
                id,
                Some(Input::Review(target, options)),
                permissions,
                None,
            ),
            Action::Compact {
                key,
                folder,
                permissions,
            } => {
                if let Some(thread) = self.loaded.get(&key) {
                    self.open(
                        key,
                        folder,
                        Some(thread.id.clone()),
                        Some(Input::Compact),
                        permissions,
                        None,
                    );
                } else {
                    self.update(
                        key,
                        Update::Finished(Some("Reopen the thread to compact it.".into())),
                    );
                }
            }
            Action::Stop(key) => self.stop(key),
            Action::Decide {
                key,
                request,
                allow,
            } => {
                if let Some(run) = self.runs.get_mut(&key)
                    && let Some(id) = run.approvals.remove(&request)
                {
                    let decision = if allow && !run.stopping {
                        "accept"
                    } else {
                        "decline"
                    };
                    self.outbox
                        .push(json!({"id":id,"result":{"decision":decision}}));
                    self.update(key, Update::Resolved(request));
                }
            }
            Action::Close(key) => {
                if !self.runs.contains_key(&key)
                    && let Some(thread) = self.loaded.remove(&key)
                {
                    self.call(
                        Pending::Close,
                        "thread/unsubscribe",
                        json!({"threadId":thread.id}),
                    );
                }
            }
            other => self.extra_action(other),
        }
    }

    fn open(
        &mut self,
        key: Key,
        folder: Workspace,
        id: Option<String>,
        input: Option<Input>,
        permissions: Permissions,
        fork: Option<(String, Option<String>)>,
    ) {
        if self.runs.contains_key(&key) {
            return;
        }
        if self.account.is_none() {
            self.update(
                key,
                Update::Finished(Some("Sign in with ChatGPT to continue.".into())),
            );
            return;
        }
        if let Err(error) = folder.verify() {
            self.update(key, Update::Finished(Some(error.to_string())));
            return;
        }
        let mut params = json!({"cwd":folder.path(), "modelProvider":"openai",
            "sandbox":permissions.codex_sandbox(), "approvalPolicy":permissions.codex_approval(), "approvalsReviewer":"user"});
        if let Some(Input::Prompt(_, options) | Input::Review(_, options)) = &input
            && let Some(model) = &options.model
        {
            params["model"] = json!(model);
        }
        let method = if let Some((parent, last_turn)) = &fork {
            params["threadId"] = json!(parent);
            params["threadSource"] = json!("castle");
            if let Some(last) = last_turn {
                params["lastTurnId"] = json!(last);
            }
            "thread/fork"
        } else if let Some(id) = &id {
            params["threadId"] = json!(id);
            "thread/resume"
        } else {
            params["threadSource"] = json!("castle");
            "thread/start"
        };
        if id.is_some() || fork.is_some() {
            params["excludeTurns"] = json!(true);
        }
        let mut place = Place::new(folder.clone());
        let compacting = matches!(input, Some(Input::Compact));
        if input.is_some() && !compacting {
            place.begin_turn();
        }
        let loaded = self
            .loaded
            .get(&key)
            .filter(|thread| Some(&thread.id) == id.as_ref());
        let resuming = (id.is_some() && (loaded.is_none() || input.is_none())) || fork.is_some();
        self.runs.insert(
            key,
            Run {
                place,
                folder,
                thread: id,
                turn: None,
                input,
                permissions,
                resuming,
                compacting,
                questions: HashMap::new(),
                stopping: false,
                patches: HashMap::new(),
                approvals: HashMap::new(),
            },
        );
        if let Some(thread) = loaded
            && thread.permissions != permissions
        {
            // Codex ignores resume overrides on loaded threads. Unsubscribe first
            // so even review/start, which has no policy fields, uses the new grant.
            let unsubscribe = json!({"threadId":thread.id});
            self.loaded.remove(&key);
            self.call(
                Pending::Reload(key, params),
                "thread/unsubscribe",
                unsubscribe,
            );
        } else if loaded.is_some() && !resuming {
            self.start(key);
        } else {
            self.call(Pending::Open(key), method, params);
        }
    }

    fn start(&mut self, key: Key) {
        let run = self.runs.get_mut(&key).unwrap();
        if run.stopping {
            self.finish(key, Some("Stopped before sending.".into()));
        } else if let Err(error) = run.folder.verify() {
            self.finish(key, Some(error.to_string()));
        } else if let Some(input) = run.input.take() {
            let (method, params) = match input {
                Input::Prompt(prompt, options) => {
                    ("turn/start", requests::turn(run, &prompt, &options))
                }
                Input::Review(review, _) => ("review/start", requests::review(run, &review)),
                Input::Compact => {
                    let params = json!({"threadId":run.thread});
                    return self.call(Pending::Compact(key), "thread/compact/start", params);
                }
            };
            match params {
                Ok(params) => self.call(Pending::Start(key), method, params),
                Err(error) => self.finish(key, Some(error.to_string())),
            }
        } else {
            self.runs.remove(&key);
        }
    }

    fn stop(&mut self, key: Key) {
        if let Some(run) = self.runs.get_mut(&key) {
            run.stopping = true;
            if let Some(turn) = &run.turn
                && !self
                    .pending
                    .values()
                    .any(|(_, op)| matches!(op, Pending::Start(k) | Pending::Stop(k) if *k == key))
            {
                let params = json!({"threadId":run.thread,"turnId":turn});
                self.call(Pending::Stop(key), "turn/interrupt", params);
            }
        }
    }

    pub(super) fn shutdown(&mut self) {
        if let Some(id) = self.login.take() {
            self.call(
                Pending::Close,
                "account/login/cancel",
                json!({"loginId":id}),
            );
        }
        for key in self.runs.keys().copied().collect::<Vec<_>>() {
            self.stop(key);
        }
    }

    pub(super) fn message(&mut self, message: Value) -> Result<()> {
        if let Some(method) = message["method"].as_str() {
            let params = &message["params"];
            if let Some(id) = message.get("id") {
                self.request(method, id, params);
            } else {
                self.notification(method, params)?;
            }
            return Ok(());
        }
        let Some((_, pending)) = message["id"]
            .as_u64()
            .and_then(|id| self.pending.remove(&id))
        else {
            return Ok(());
        };
        if let Some(error) = message["error"]["message"].as_str() {
            return self.failed(pending, error);
        }
        let result = &message["result"];
        match pending {
            Pending::Initialize => {
                self.outbox.push(json!({"method":"initialized"}));
                self.call(Pending::Account, "account/read", json!({}));
            }
            Pending::Account => {
                let account = &result["account"];
                if account["type"] == "chatgpt" {
                    let identity = json!([
                        result["userId"]
                            .as_str()
                            .or_else(|| account["email"].as_str()),
                        account["workspaceName"]
                    ])
                    .to_string();
                    ensure!(
                        self.account.as_ref().is_none_or(|old| *old == identity),
                        "Your Codex account changed. Reopen the project to continue."
                    );
                    self.account = Some(identity.clone());
                    let plan = account["planType"].as_str().unwrap_or_default().to_owned();
                    (self.emit)(Event::Ready {
                        plan,
                        owner: identity,
                    });
                } else {
                    ensure!(
                        self.account.is_none(),
                        "Codex signed out. Reconnect to continue."
                    );
                    (self.emit)(Event::SignedOut(None));
                }
            }
            Pending::SignIn => {
                let url = url::Url::parse(
                    result["authUrl"]
                        .as_str()
                        .context("No ChatGPT sign-in URL.")?,
                )?;
                ensure!(
                    url.scheme() == "https"
                        && matches!(url.host_str(), Some("auth.openai.com" | "chatgpt.com")),
                    "Unexpected Codex sign-in address."
                );
                self.login = Some(
                    result["loginId"]
                        .as_str()
                        .context("Missing login ID.")?
                        .into(),
                );
                (self.emit)(Event::OpenBrowser(url.into()));
            }
            Pending::List(folder, more) => {
                let recent = result["data"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|t| {
                        if t["cwd"].as_str()? != folder.path().to_str()?
                            || t["modelProvider"] != "openai"
                            || (t["originator"] != "castle" && t["threadSource"] != "castle")
                        {
                            return None;
                        }
                        Some(Recent {
                            id: t["id"].as_str()?.into(),
                            title: t["name"]
                                .as_str()
                                .or_else(|| t["preview"].as_str())?
                                .lines()
                                .next()?
                                .chars()
                                .take(80)
                                .collect(),
                        })
                    })
                    .collect();
                (self.emit)(Event::Cursor(
                    folder.path.clone(),
                    result["nextCursor"].as_str().map(String::from),
                ));
                (self.emit)(if more {
                    Event::More(folder.path, recent)
                } else {
                    Event::Recent(folder.path, recent)
                });
            }
            Pending::Reload(key, params) => {
                self.call(Pending::Open(key), "thread/resume", params);
            }
            Pending::Open(key) => {
                if let Err(error) = self.opened(key, result) {
                    self.finish(key, Some(error.to_string()));
                }
            }
            Pending::Start(key) => {
                if let Some(run) = self.runs.get_mut(&key) {
                    let id = result["turn"]["id"]
                        .as_str()
                        .context("Missing Codex turn ID.")?;
                    run.turn = Some(id.into());
                    let stopping = run.stopping;
                    self.update(key, Update::TurnId(id.into()));
                    if stopping {
                        self.stop(key);
                    }
                }
            }
            Pending::Stop(_) | Pending::Close => {}
            extra => self.extra_result(extra, result),
        }
        Ok(())
    }

    fn opened(&mut self, key: Key, result: &Value) -> Result<()> {
        let thread = &result["thread"];
        let id = thread["id"]
            .as_str()
            .context("Missing Codex thread ID.")?
            .to_owned();
        let run = self.runs.get_mut(&key).context("Unknown thread.")?;
        ensure!(
            run.thread.as_ref().is_none_or(|expected| expected == &id)
                && result["cwd"].as_str() == run.folder.path().to_str()
                && thread["cwd"].as_str() == run.folder.path().to_str()
                && result["modelProvider"] == "openai"
                && run.permissions.confirmed_by_codex(result),
            "Codex could not confirm the project, OpenAI provider or requested permissions."
        );
        ensure!(
            thread["status"]["type"] != "active",
            "This thread is already working."
        );
        self.loaded.insert(
            key,
            Loaded {
                id: id.clone(),
                permissions: run.permissions,
            },
        );
        if !run.resuming && run.thread.is_some() {
            // Only the permissions changed. Keep the existing transcript intact.
            self.start(key);
            return Ok(());
        }
        run.thread = Some(id.clone());
        let model = result["model"].as_str().unwrap_or("Codex").to_owned();
        if run.resuming && thread["turns"].as_array().is_none_or(Vec::is_empty) {
            let params = requests::page(&id, result["turnsBackwardsCursor"].as_str());
            self.call(
                Pending::History(key, id, model),
                "thread/turns/list",
                params,
            );
        } else {
            let turns = thread["turns"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            let start = turns.len().saturating_sub(30);
            let history = turns[start..].iter().map(Turn::read).collect();
            let older = (start > 0).then(String::new);
            self.ready(key, id, model, history, older);
        }
        Ok(())
    }

    fn ready(
        &mut self,
        key: Key,
        id: String,
        model: String,
        turns: Vec<Turn>,
        older: Option<String>,
    ) {
        let run = &self.runs[&key];
        let sending = run.input.is_some();
        if older.is_some() {
            self.update(key, Update::OlderCursor(older));
        }
        let history = if sending {
            if run.resuming {
                self.update(key, Update::Restored(turns));
            }
            None
        } else {
            Some(turns)
        };
        self.update(key, Update::Opened { id, model, history });
        self.start(key);
    }
}

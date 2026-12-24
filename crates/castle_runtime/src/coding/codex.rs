//! Codex app-server v2 over stdio. Request IDs, UI keys and Codex
//! thread/turn IDs have different lifetimes; never route by the selected tab.
mod events;
#[cfg(test)]
mod tests;

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

use super::{Action, Event, Key, Recent, Turn, Update, Workspace};

enum Pending {
    Initialize,
    Account,
    SignIn,
    List(Workspace),
    Open(Key),
    Start(Key),
    Stop(Key),
    Close,
}

struct Run {
    folder: Workspace,
    thread: Option<String>,
    turn: Option<String>,
    // None means a history-only resume until turn/start is dispatched.
    prompt: Option<String>,
    stopping: bool,
    patches: HashMap<String, String>,
    approvals: HashMap<u64, Value>,
}

pub(super) struct Server<'a> {
    emit: &'a dyn Fn(Event),
    pub(super) outbox: Vec<Value>,
    sequence: u64,
    pending: HashMap<u64, (Instant, Pending)>,
    login: Option<String>,
    account: Option<String>,
    loaded: HashMap<Key, String>,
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

    pub(super) fn check_timeout(&self) -> Result<()> {
        // Only time out unanswered RPCs. A turn, including builds or time
        // waiting for human approval, has no arbitrary wall clock limit.
        ensure!(
            self.pending
                .values()
                .all(|(at, _)| at.elapsed() < Duration::from_secs(60)),
            "Codex did not respond. Reconnect to continue."
        );
        Ok(())
    }

    fn update(&self, key: Key, event: Update) {
        (self.emit)(Event::Thread(key, event));
    }

    fn finish(&mut self, key: Key, error: Option<String>) {
        if self.runs.remove(&key).is_some() {
            self.pending.retain(
                |_, (_, op)| !matches!(op, Pending::Start(k) | Pending::Stop(k) if *k == key),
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
            Action::List(folder) => {
                if self.account.is_some() {
                    let params = json!({"cwd":folder.path(),"currentAccountOnly":true,
                        "sourceKinds":["appServer"],"modelProviders":["openai"],"limit":100,"sortKey":"updated_at"});
                    self.call(Pending::List(folder), "thread/list", params);
                }
            }
            Action::Resume { key, folder, id } => self.open(key, folder, Some(id), None),
            Action::Send {
                key,
                folder,
                id,
                prompt,
            } => self.open(key, folder, id, Some(prompt)),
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
                    && let Some(id) = self.loaded.remove(&key)
                {
                    self.call(Pending::Close, "thread/unsubscribe", json!({"threadId":id}));
                }
            }
        }
    }

    fn open(&mut self, key: Key, folder: Workspace, id: Option<String>, prompt: Option<String>) {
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
            "sandbox":"workspace-write", "approvalPolicy":"on-request", "approvalsReviewer":"user"});
        let method = if let Some(id) = &id {
            params["threadId"] = json!(id);
            "thread/resume"
        } else {
            params["threadSource"] = json!("castle");
            "thread/start"
        };
        let loaded = id.is_some() && self.loaded.get(&key) == id.as_ref();
        self.runs.insert(
            key,
            Run {
                folder,
                thread: id,
                turn: None,
                prompt,
                stopping: false,
                patches: HashMap::new(),
                approvals: HashMap::new(),
            },
        );
        if loaded {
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
        } else if let Some(prompt) = run.prompt.take() {
            let params = json!({
                "threadId":run.thread,
                "input":[{"type":"text","text":prompt,"text_elements":[]}],
                "sandboxPolicy":{"type":"workspaceWrite","writableRoots":[], "networkAccess":false,
                    "excludeTmpdirEnvVar":false, "excludeSlashTmp":false},
                "approvalPolicy":"on-request", "approvalsReviewer":"user"
            });
            self.call(Pending::Start(key), "turn/start", params);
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
            match pending {
                Pending::Start(key) | Pending::Open(key) => self.finish(key, Some(error.into())),
                Pending::Account if self.account.is_none() => {
                    // A stale local session can fail account/read entirely.
                    // Keep the connection available for managed browser login.
                    (self.emit)(Event::SignedOut(Some(format!(
                        "Couldn’t verify your Codex sign-in. {error}"
                    ))));
                }
                Pending::SignIn => (self.emit)(Event::SignedOut(Some(error.into()))),
                Pending::List(_) | Pending::Close => (self.emit)(Event::Notice(error.into())),
                _ => bail!("Codex reported an error. {error}"),
            }
            return Ok(());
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
            Pending::List(folder) => {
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
                    .take(20)
                    .collect();
                (self.emit)(Event::Recent(folder.path, recent));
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
                    if run.stopping {
                        self.stop(key);
                    }
                }
            }
            Pending::Stop(_) | Pending::Close => {}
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
                && result["sandbox"]["type"] == "workspaceWrite"
                && result["approvalPolicy"] == "on-request"
                && result["approvalsReviewer"] == "user",
            "Codex could not confirm the project, OpenAI provider or workspace permissions."
        );
        ensure!(
            thread["status"]["type"] != "active",
            "This thread is already working."
        );
        self.loaded.insert(key, id.clone());
        run.thread = Some(id.clone());
        let history = run.prompt.is_none().then(|| {
            let turns = thread["turns"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            turns[turns.len().saturating_sub(30)..]
                .iter()
                .map(Turn::read)
                .collect()
        });
        self.update(
            key,
            Update::Opened {
                id,
                model: result["model"].as_str().unwrap_or("Codex").into(),
                history,
            },
        );
        self.start(key);
        Ok(())
    }
}

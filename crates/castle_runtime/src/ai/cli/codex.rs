//! Codex app-server framing, sign-in and account operations. Consumer
//! requests share the same ID space and retain their own typed context.
mod limits;

use std::{
    collections::HashMap,
    env,
    process::Stdio,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use tokio::{process::Command, time::timeout};

use super::{Account, AccountUsage, Agent, Model, Process, Snapshot, mark_default};
use crate::ai::Error;

pub(crate) fn command() -> Result<Option<Command>> {
    let Some((executable, path)) = super::process::find("codex")? else {
        return Ok(None);
    };
    let mut command = Command::new(executable);
    command
        .args(["app-server", "--forced-login-method", "chatgpt"])
        .env("PATH", path)
        .env_remove("OPENAI_API_KEY")
        .env_remove("CODEX_API_KEY")
        .env_remove("OPENAI_BASE_URL")
        .current_dir(env::home_dir().context("Could not locate your home folder.")?);
    Ok(Some(command))
}

enum Pending<P> {
    Initialize,
    Account,
    SignIn,
    CancelLogin,
    Config,
    Models(Option<String>, Option<String>),
    Limits,
    Consumer(P),
}

pub(crate) enum Event<P> {
    Ready(Account),
    SignedOut(Option<String>),
    OpenBrowser(String),
    Models(Vec<Model>),
    ModelsFailed(String),
    Limits(AccountUsage),
    Reply(P, Value),
    Failed(P, String),
    /// A notification or server request outside the account protocol.
    Incoming(Value),
}

pub(crate) struct Connection<P> {
    pub outbox: Vec<Value>,
    sequence: u64,
    pending: HashMap<u64, (Instant, Pending<P>)>,
    login: Option<String>,
    owner: Option<String>,
    limits: limits::Limits,
}

impl<P> Connection<P> {
    pub fn new() -> Self {
        Self::initialize(false)
    }

    pub(super) fn initialize(experimental: bool) -> Self {
        let mut connection = Self {
            outbox: vec![],
            sequence: 0,
            pending: HashMap::new(),
            login: None,
            owner: None,
            limits: Default::default(),
        };
        let mut params = json!({"clientInfo":{"name":"castle","title":"Castle","version":env!("CARGO_PKG_VERSION")}});
        if experimental {
            params["capabilities"] = json!({"experimentalApi":true});
        }
        connection.request(Pending::Initialize, "initialize", params);
        connection
    }

    pub async fn flush(&mut self, process: &mut Process) -> Result<()> {
        for message in self.outbox.drain(..) {
            timeout(Duration::from_secs(5), process.send(&message))
                .await
                .context("Codex stopped reading requests.")??;
        }
        Ok(())
    }

    pub fn is_ready(&self) -> bool {
        self.owner.is_some()
    }

    pub fn sign_in(&mut self) {
        if self.login.is_none()
            && !self
                .pending
                .values()
                .any(|(_, op)| matches!(op, Pending::SignIn))
        {
            self.request(
                Pending::SignIn,
                "account/login/start",
                json!({"type":"chatgpt"}),
            );
        }
    }

    pub fn cancel_login(&mut self) {
        if let Some(id) = self.login.take() {
            self.request(
                Pending::CancelLogin,
                "account/login/cancel",
                json!({"loginId":id}),
            );
        }
    }

    pub fn read_models(&mut self) {
        // The list names Codex's own default, not the configured model.
        self.request(
            Pending::Config,
            "config/read",
            json!({"excludeOrigins":true}),
        );
        self.read_limits(true);
    }

    fn list_models(&mut self, model: Option<String>, effort: Option<String>) {
        self.request(Pending::Models(model, effort), "model/list", json!({}));
    }

    pub fn next_id(&mut self) -> u64 {
        self.sequence += 1;
        self.sequence
    }

    pub fn call(&mut self, pending: P, method: &str, params: Value) {
        self.request(Pending::Consumer(pending), method, params);
    }

    fn request(&mut self, pending: Pending<P>, method: &str, params: Value) {
        let id = self.next_id();
        self.pending.insert(id, (Instant::now(), pending));
        self.outbox
            .push(json!({"id":id,"method":method,"params":params}));
    }

    pub fn pending(&self) -> impl Iterator<Item = &P> {
        self.pending.values().filter_map(|(_, op)| match op {
            Pending::Consumer(p) => Some(p),
            _ => None,
        })
    }

    pub fn forget(&mut self, matches: impl Fn(&P) -> bool) {
        self.pending
            .retain(|_, (_, op)| !matches!(op, Pending::Consumer(p) if matches(p)));
    }

    /// Time out unanswered RPCs only. Work after a turn starts has its own lifecycle.
    pub fn expire(&mut self, now: Instant) -> Result<Vec<Event<P>>> {
        let expired: Vec<_> = self
            .pending
            .extract_if(|_, (at, _)| now.duration_since(*at) >= Duration::from_secs(60))
            .map(|(_, (_, op))| op)
            .collect();
        let mut events = Vec::new();
        for pending in expired {
            if let Some(event) = self.failed(pending, "Codex did not respond within 60 seconds.")? {
                events.push(event);
            }
        }
        Ok(events)
    }

    fn failed(&mut self, pending: Pending<P>, error: &str) -> Result<Option<Event<P>>> {
        let event = match pending {
            Pending::Account if !self.is_ready() => {
                Event::SignedOut(Some(format!("Couldn’t verify your Codex sign-in. {error}")))
            }
            Pending::SignIn => Event::SignedOut(Some(error.into())),
            Pending::Initialize | Pending::Account => bail!("Codex reported an error. {error}"),
            Pending::Limits => Event::Limits(self.replace_limits(&Value::Null)),
            // An older CLI has no config/read. Its own default still works.
            Pending::Config => {
                self.list_models(None, None);
                return Ok(None);
            }
            Pending::Models(..) => Event::ModelsFailed(error.into()),
            Pending::CancelLogin => return Ok(None),
            Pending::Consumer(op) => Event::Failed(op, error.into()),
        };
        Ok(Some(event))
    }

    pub fn message(&mut self, mut message: Value) -> Result<Option<Event<P>>> {
        if let Some(method) = message["method"].as_str() {
            if message.get("id").is_some() {
                return Ok(Some(Event::Incoming(message)));
            }
            let p = &message["params"];
            return Ok(match method {
                "account/login/completed"
                    if self.login.is_some() && self.login.as_deref() == p["loginId"].as_str() =>
                {
                    self.login = None;
                    if p["success"] == true {
                        self.request(Pending::Account, "account/read", json!({}));
                        None
                    } else {
                        Some(Event::SignedOut(Some(
                            "ChatGPT sign-in failed or was cancelled.".into(),
                        )))
                    }
                }
                "account/updated" if self.is_ready() => {
                    self.request(Pending::Account, "account/read", json!({}));
                    None
                }
                "account/rateLimits/updated" if self.is_ready() => {
                    Some(Event::Limits(self.update_limits(&p["rateLimits"])))
                }
                _ => Some(Event::Incoming(message)),
            });
        }
        let Some((_, pending)) = message["id"]
            .as_u64()
            .and_then(|id| self.pending.remove(&id))
        else {
            return Ok(None);
        };
        if let Some(error) = message["error"]["message"].as_str() {
            return self.failed(pending, error);
        }
        let result = &message["result"];
        let event = match pending {
            Pending::Initialize => {
                self.outbox.push(json!({"method":"initialized"}));
                self.request(Pending::Account, "account/read", json!({}));
                return Ok(None);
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
                        self.owner.as_ref().is_none_or(|old| *old == identity),
                        "Your Codex account changed. Reopen the project to continue."
                    );
                    self.owner = Some(identity.clone());
                    let plan = account["planType"].as_str().unwrap_or_default().to_owned();
                    Event::Ready(Account {
                        plan,
                        owner: identity,
                    })
                } else {
                    ensure!(
                        self.owner.is_none(),
                        "Codex signed out. Reconnect to continue."
                    );
                    Event::SignedOut(None)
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
                Event::OpenBrowser(url.into())
            }
            Pending::CancelLogin => return Ok(None),
            Pending::Config => {
                let text = |key: &str| result["config"][key].as_str().map(String::from);
                self.list_models(text("model"), text("model_reasoning_effort"));
                return Ok(None);
            }
            Pending::Models(model, effort) => Event::Models(models(result, model, effort)),
            Pending::Limits => Event::Limits(self.replace_limits(result)),
            Pending::Consumer(op) => Event::Reply(op, message["result"].take()),
        };
        Ok(Some(event))
    }
}

fn models(result: &Value, model: Option<String>, effort: Option<String>) -> Vec<Model> {
    let mut models: Vec<_> = result["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["hidden"] != true)
        .filter_map(|v| {
            Some(Model {
                id: v["model"].as_str().or_else(|| v["id"].as_str())?.into(),
                efforts: v["supportedReasoningEfforts"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|e| e["reasoningEffort"].as_str().map(String::from))
                    .collect(),
                default_effort: v["defaultReasoningEffort"]
                    .as_str()
                    .unwrap_or_default()
                    .into(),
                is_default: v["isDefault"] == true,
                is_obsolete: !v["upgrade"].is_null()
                    || Model::described_as_obsolete(v["description"].as_str()),
            })
        })
        .collect();
    if let Some(id) = model {
        mark_default(&mut models, &id);
        let default = models.iter_mut().find(|m| m.is_default);
        if let Some(model) = default
            && let Some(effort) = effort.filter(|e| model.efforts.contains(e))
        {
            model.default_effort = effort;
        }
    }
    models
}

/// Reuse the account protocol without a coding client or any thread requests.
pub(super) async fn inspect(command: Command) -> Result<Snapshot, Error> {
    let mut process = Process::spawn(command, Stdio::null()).map_err(|_| Error::Failed)?;
    let mut connection = Connection::<()>::new();
    let mut account = None;
    let mut models = None;
    let mut usage = AccountUsage::default();
    while !connection.pending.is_empty() {
        connection
            .flush(&mut process)
            .await
            .map_err(|_| Error::Failed)?;
        let line = process
            .next_line()
            .await
            .map_err(|_| Error::Failed)?
            .ok_or(Error::Failed)?;
        let message = serde_json::from_str(&line).map_err(|_| Error::Failed)?;
        match connection.message(message).map_err(|_| Error::Failed)? {
            Some(Event::Ready(identity)) => {
                if account.is_none() {
                    connection.read_models();
                }
                account = Some(identity);
            }
            Some(Event::Models(list)) => models = Some(list),
            Some(Event::Limits(limits)) => usage = limits,
            Some(Event::SignedOut(_)) => return Err(Error::AccountRequired),
            Some(Event::Incoming(message)) if message.get("id").is_none() => {}
            None => {}
            // There are no tools, login flows or other client requests in a probe.
            _ => return Err(Error::Failed),
        }
    }
    process.close_input();
    let _ = timeout(Duration::from_secs(2), process.child.wait()).await;
    Ok(Snapshot {
        agent: Agent::Codex,
        account: account.ok_or(Error::AccountRequired)?,
        models: models.ok_or(Error::ModelUnavailable)?,
        usage,
    })
}

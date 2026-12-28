//! Single-turn tasks run outside the conversation, in a disposable directory.
//! Only the task instructions are known at startup. The CLI must confirm the
//! original account and requested isolation before we send any user content.
use std::{path::Path, process::Stdio, time::Duration};

use serde_json::{Value, json};
use tokio::process::Command;

use super::{Agent, Model, Process, SUPPORTED, claude, codex};
use crate::ai::{self, Error, Request};

impl Agent {
    /// The title request uses the signed-in agent and a fixed model and effort.
    pub fn title_model(self) -> (&'static str, &'static str) {
        match self {
            Self::Codex => ("gpt-6-luna", "low"),
            Self::Claude => ("claude-haiku-5-5", "low"),
        }
    }
}

/// Run a single task with the CLI and account chosen by its caller.
/// The agent's working directory, history and permissions stay separate.
#[derive(Clone)]
pub struct TitleModel {
    agent: Agent,
    owner: String,
}

impl TitleModel {
    pub fn new(agent: Agent, owner: &str, catalog: &[Model]) -> Result<Self, Error> {
        if owner.is_empty() {
            return Err(Error::AccountRequired);
        }
        let model = Self {
            agent,
            owner: owner.to_owned(),
        };
        if !model.supported_by(catalog) {
            return Err(Error::ModelUnavailable);
        }
        Ok(model)
    }

    fn supported_by(&self, catalog: &[Model]) -> bool {
        let (id, effort) = self.agent.title_model();
        catalog.iter().any(|entry| {
            entry.id == id
                && !entry.is_obsolete
                && entry.efforts.iter().any(|level| level == effort)
        })
    }

    fn command(&self, cwd: &Path, request: &Request) -> Result<Command, Error> {
        match self.agent {
            Agent::Codex => {
                let mut command = codex::command()
                    .map_err(|_| Error::Failed)?
                    .ok_or(Error::CliUnavailable)?;
                command.current_dir(cwd);
                Ok(command)
            }
            Agent::Claude => {
                let (model_id, effort) = self.agent.title_model();
                let cli = claude::Cli::find()
                    .map_err(|_| Error::Failed)?
                    .ok_or(Error::CliUnavailable)?;
                let mut command = cli.command(cwd);
                command.args([
                    "--safe-mode",
                    "--no-session-persistence",
                    "--tools",
                    "",
                    "--strict-mcp-config",
                    "--disable-slash-commands",
                    "--permission-prompts",
                    "none",
                    "--permission-mode",
                    "dontAsk",
                    "--system-prompt",
                    &instructions(request),
                    "--system-prompt-snapshot",
                    "off",
                    "--model",
                    model_id,
                    "--effort",
                    effort,
                    "--max-turns",
                    "1",
                ]);
                Ok(command)
            }
        }
    }

    async fn run(&self, command: Command, cwd: &Path, request: Request) -> Result<String, Error> {
        let mut process = Process::spawn(command, Stdio::null()).map_err(|_| Error::Failed)?;
        let answer = match self.agent {
            Agent::Codex => self.codex(&mut process, cwd, request).await?,
            Agent::Claude => self.claude(&mut process, cwd, request).await?,
        };
        // Give the CLI time to exit on EOF. Drop kills it on timeout or cancellation.
        process.close_input();
        let _ = tokio::time::timeout(Duration::from_millis(250), process.child.wait()).await;
        Ok(answer)
    }
}

impl ai::Model for TitleModel {
    async fn complete(&self, request: Request) -> Result<String, Error> {
        if !SUPPORTED {
            return Err(Error::CliUnavailable);
        }
        let dir = tempfile::tempdir().map_err(|_| Error::Failed)?;
        let cwd = dir.path().canonicalize().map_err(|_| Error::Failed)?;
        let command = self.command(&cwd, &request)?;
        self.run(command, &cwd, request).await
    }
}

fn instructions(request: &Request) -> String {
    format!(
        "{} Stay within {} output tokens.",
        request.instructions, request.max_output_tokens
    )
}

async fn read(process: &mut Process) -> Result<Value, Error> {
    let line = process
        .next_line()
        .await
        .map_err(|_| Error::Failed)?
        .ok_or(Error::Failed)?;
    serde_json::from_str(&line).map_err(|_| Error::InvalidOutput)
}

enum Rpc {
    Thread,
    Turn,
}

impl TitleModel {
    async fn codex(
        &self,
        process: &mut Process,
        cwd: &Path,
        request: Request,
    ) -> Result<String, Error> {
        let (model_id, effort) = self.agent.title_model();
        use codex::Event;
        // Only disposable calls opt into the experimental isolated thread.
        let mut connection = codex::Connection::initialize(true);
        let mut thread = None;
        let mut turn = None;
        let mut answer = None;
        loop {
            connection.flush(process).await.map_err(|_| Error::Failed)?;
            let message = read(process).await?;
            if message["method"] == "account/updated" && connection.is_ready() {
                return Err(Error::AccountRequired);
            }
            match connection.message(message).map_err(|_| Error::Failed)? {
                None | Some(Event::Limits(_)) => {}
                Some(Event::Ready(account)) if account.owner == self.owner => {
                    connection.call(
                        Rpc::Thread,
                        "thread/start",
                        json!({
                            "cwd":cwd, "model":model_id, "modelProvider":"openai",
                            "allowProviderModelFallback":false,
                            "ephemeral":true, "isolatedDynamicTools":true, "dynamicTools":[],
                            "environments":[], "sandbox":"read-only", "approvalPolicy":"never",
                            "baseInstructions":"Complete a single text task without tools.",
                            "developerInstructions":instructions(&request),
                        }),
                    );
                }
                Some(Event::SignedOut(_) | Event::Ready(_)) => return Err(Error::AccountRequired),
                Some(Event::Reply(Rpc::Thread, result)) => {
                    let info = &result["thread"];
                    if result["isolatedDynamicTools"] != true
                        || info["ephemeral"] != true
                        || info["environments"] != json!([])
                        || result["cwd"].as_str() != cwd.to_str()
                        || info["cwd"].as_str() != cwd.to_str()
                        || result["model"] != model_id
                        || result["modelProvider"] != "openai"
                        || result["sandbox"]["type"] != "readOnly"
                        || result["sandbox"]["networkAccess"] != false
                        || result["approvalPolicy"] != "never"
                    {
                        return Err(Error::ModelUnavailable);
                    }
                    let id = info["id"].as_str().ok_or(Error::Failed)?;
                    thread = Some(id.to_owned());
                    connection.call(
                        Rpc::Turn,
                        "turn/start",
                        json!({
                            "threadId": id, "effort":effort,
                            "input":[{"type":"text","text":request.input,"text_elements":[]}],
                        }),
                    );
                }
                Some(Event::Reply(Rpc::Turn, result)) => {
                    remember_turn(&mut turn, &result["turn"])?;
                }
                Some(Event::Incoming(message)) => {
                    if message.get("id").is_some() {
                        return Err(Error::Failed);
                    }
                    let p = &message["params"];
                    if thread.is_none() || p["threadId"].as_str() != thread.as_deref() {
                        continue;
                    }
                    match message["method"].as_str() {
                        Some("turn/started") => remember_turn(&mut turn, &p["turn"])?,
                        Some("model/rerouted" | "error") => return Err(Error::Failed),
                        Some("item/started" | "item/completed")
                            if turn.is_some() && p["turnId"].as_str() == turn.as_deref() =>
                        {
                            let item = &p["item"];
                            match item["type"].as_str() {
                                Some("agentMessage") => {
                                    if message["method"] == "item/completed"
                                        && item["phase"] != "commentary"
                                    {
                                        answer = item["text"].as_str().map(str::to_owned);
                                    }
                                }
                                Some("userMessage" | "reasoning") => {}
                                _ => return Err(Error::InvalidOutput),
                            }
                        }
                        Some("turn/completed") => {
                            let result = &p["turn"];
                            if turn.is_none()
                                || result["id"].as_str() != turn.as_deref()
                                || result["status"] != "completed"
                                || !result["error"].is_null()
                            {
                                return Err(Error::Failed);
                            }
                            return answer.ok_or(Error::InvalidOutput);
                        }
                        _ => {}
                    }
                }
                _ => return Err(Error::Failed),
            }
        }
    }

    async fn claude(
        &self,
        process: &mut Process,
        cwd: &Path,
        request: Request,
    ) -> Result<String, Error> {
        let (model_id, _) = self.agent.title_model();
        process
            .send(&claude::control("account", json!({"subtype":"initialize"})))
            .await
            .map_err(|_| Error::Failed)?;
        let mut sent = false;
        let mut initialized = false;
        loop {
            let message = read(process).await?;
            match message["type"].as_str() {
                Some("control_response") if !sent => {
                    let reply = &message["response"];
                    let result = &reply["response"];
                    if reply["request_id"] != "account"
                        || reply["subtype"] != "success"
                        || !claude::read(&result["account"]).is_ok_and(|a| a.owner == self.owner)
                    {
                        return Err(Error::AccountRequired);
                    }
                    let models = claude::models(result, &Value::Null);
                    if result["current_permission_mode"] != "dontAsk" || !self.supported_by(&models)
                    {
                        return Err(Error::ModelUnavailable);
                    }
                    let user = json!({
                        "type": "user",
                        "message": {"role":"user","content":request.input},
                        "parent_tool_use_id": null,
                    });
                    process.send(&user).await.map_err(|_| Error::Failed)?;
                    sent = true;
                }
                Some("system") if message["subtype"] == "init" => {
                    if !sent
                        || message["model"] != model_id
                        || message["apiKeySource"] != "none"
                        || message["cwd"].as_str() != cwd.to_str()
                        || message["tools"] != json!([])
                        || message["permissionMode"] != "dontAsk"
                    {
                        return Err(Error::ModelUnavailable);
                    }
                    initialized = true;
                }
                Some("control_request") => return Err(Error::Failed),
                Some("assistant") => {
                    let reply = &message["message"];
                    if reply["content"]
                        .as_array()
                        .is_some_and(|blocks| blocks.iter().any(|b| b["type"] == "tool_use"))
                    {
                        return Err(Error::InvalidOutput);
                    }
                }
                Some("result") => {
                    if !initialized
                        || message["subtype"] != "success"
                        || message["is_error"] != false
                        || !matches!(message["stop_reason"].as_str(), None | Some("end_turn"))
                    {
                        return Err(Error::Failed);
                    }
                    return message["result"]
                        .as_str()
                        .map(str::to_owned)
                        .ok_or(Error::InvalidOutput);
                }
                _ => {}
            }
        }
    }
}

// Codex may emit turn/started before replying to turn/start.
fn remember_turn(turn: &mut Option<String>, value: &Value) -> Result<(), Error> {
    let id = value["id"].as_str().ok_or(Error::Failed)?;
    if turn.as_deref().is_some_and(|old| old != id) {
        return Err(Error::Failed);
    }
    *turn = Some(id.into());
    Ok(())
}

#[cfg(all(test, unix))]
mod tests;

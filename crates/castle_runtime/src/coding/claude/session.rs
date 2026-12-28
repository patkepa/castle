//! One conversation with one `claude` process, as messages in and out.
//! The message shapes follow the types published with the Agent SDK. A turn
//! starts only when a person sends something, and ends with the CLI's result.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use super::{
    account,
    items::{self, DECLINED, Edits, Outcome, Plan},
};
use crate::coding::{
    Approval, Attachment, Content, Event, Item, Key, Permissions, Question, Update, Workspace,
    place::Place, transcript::STOPPED,
};

const IMAGE_LIMIT: u64 = 3_750_000;

enum Pending {
    Initialize,
    Interrupt,
    Files(String),
    Other,
}

struct Ask {
    id: String,
    input: Value,
    /// The question IDs, when Claude wants answers instead of a decision.
    questions: Option<Vec<String>>,
}

struct Run {
    // Kept until the account is confirmed, then sent once.
    content: Option<Value>,
    compacting: bool,
    opened: bool,
    stopping: Option<Instant>,
    last: Option<String>,
    edits: Edits,
    context: u64,
    error: Option<String>,
}

pub(super) struct Session<'a> {
    emit: &'a dyn Fn(Event),
    key: Key,
    id: String,
    owner: String,
    permissions: Permissions,
    folder: Workspace,
    place: Place,
    /// Where commands run.
    cwd: PathBuf,
    pub(super) outbox: Vec<Value>,
    started: Instant,
    ready: bool,
    /// The CLI reported another account. Nothing was sent with it.
    pub(super) account_changed: bool,
    pub(super) limited: bool,
    sequence: u64,
    pending: HashMap<String, Pending>,
    // Requests made before the CLI is ready.
    later: Vec<(Pending, Value)>,
    skills: Option<Vec<(String, PathBuf)>>,
    wants_skills: bool,
    asks: HashMap<u64, Ask>,
    tools: HashMap<String, (String, Value)>,
    block: Option<(String, u64)>,
    message: Option<String>,
    model: String,
    plan: Plan,
    run: Option<Run>,
}

/// Text from the CLI can carry terminal escapes, which must not reach a prompt
/// that someone reads before allowing something.
fn printable(text: &str) -> String {
    let mut clean = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else if !c.is_control() || matches!(c, '\n' | '\t') {
            clean.push(c);
        }
    }
    clean
}

fn content(folder: &Workspace, prompt: &str, attachments: &[Attachment]) -> Result<Value> {
    let mut text = prompt.to_owned();
    let mut parts = vec![];
    for attachment in attachments {
        match attachment {
            Attachment::Castle(item) => {
                if let Some(png) = &item.png {
                    parts.push(json!({"type":"image",
                        "source":{"type":"base64","media_type":"image/png","data":png}}));
                }
            }
            Attachment::Image(path) => {
                let size = path
                    .metadata()
                    .context("An image is no longer available.")?
                    .len();
                ensure!(size <= IMAGE_LIMIT, "Choose an image smaller than 3.75 MB.");
                let kind = match path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase)
                    .as_deref()
                {
                    Some("jpg" | "jpeg") => "image/jpeg",
                    Some("gif") => "image/gif",
                    Some("webp") => "image/webp",
                    Some("png") => "image/png",
                    _ => anyhow::bail!("Claude reads PNG, JPEG, GIF and WebP images."),
                };
                let data = STANDARD.encode(std::fs::read(path)?);
                parts.push(json!({"type":"image",
                    "source":{"type":"base64","media_type":kind,"data":data}}));
            }
            Attachment::Path(path) => {
                let path = path.canonicalize()?;
                let path = path
                    .strip_prefix(folder.path())
                    .context("Choose files inside the project.")?;
                text.push_str(&format!("\nProject path: {}", path.display()));
            }
            Attachment::Skill { name, .. } => {
                text.push_str(&format!("\nUse the {name} skill."));
            }
        }
    }
    crate::coding::context::append(&mut text, attachments);
    parts.push(json!({"type":"text","text":text}));
    Ok(Value::Array(parts))
}

impl<'a> Session<'a> {
    pub(super) fn new(
        emit: &'a dyn Fn(Event),
        key: Key,
        folder: Workspace,
        id: String,
        owner: String,
        permissions: Permissions,
    ) -> Self {
        let mut session = Self {
            emit,
            key,
            id,
            owner,
            permissions,
            place: Place::new(folder.clone()),
            cwd: folder.path().to_owned(),
            folder,
            outbox: vec![],
            started: Instant::now(),
            ready: false,
            account_changed: false,
            limited: false,
            sequence: 0,
            pending: HashMap::new(),
            later: vec![],
            skills: None,
            wants_skills: false,
            asks: HashMap::new(),
            tools: HashMap::new(),
            block: None,
            message: None,
            model: String::new(),
            plan: Plan::default(),
            run: None,
        };
        session.call(Pending::Initialize, json!({"subtype":"initialize"}));
        session
    }

    fn call(&mut self, pending: Pending, request: Value) {
        self.sequence += 1;
        let id = format!("castle-{}", self.sequence);
        self.outbox.push(account::control(&id, request));
        self.pending.insert(id, pending);
    }

    fn call_when_ready(&mut self, pending: Pending, request: Value) {
        if self.ready {
            self.call(pending, request);
        } else {
            self.later.push((pending, request));
        }
    }

    fn reply(&mut self, id: &str, response: Value) {
        self.outbox
            .push(json!({"type":"control_response","response":
            {"subtype":"success","request_id":id,"response":response}}));
    }

    fn update(&self, update: Update) {
        (self.emit)(Event::Thread(self.key, update));
    }

    pub(super) fn busy(&self) -> bool {
        self.run.is_some()
    }

    fn working(&self) -> Option<&Run> {
        self.run
            .as_ref()
            .filter(|run| run.content.is_none() && run.stopping.is_none())
    }

    fn begin(&mut self, content: Value, compacting: bool) {
        self.run = Some(Run {
            content: Some(content),
            compacting,
            opened: false,
            stopping: None,
            last: None,
            edits: Edits::default(),
            context: 0,
            error: None,
        });
        if self.ready {
            self.dispatch();
        }
    }

    pub(super) fn send(&mut self, prompt: &str, attachments: &[Attachment]) {
        if self.busy() {
            return;
        }
        if matches!(prompt.trim(), "/clear" | "/new" | "/reset") {
            self.update(Update::Finished(Some(
                "Start a new thread to clear the conversation.".into(),
            )));
            return;
        }
        match content(&self.folder, prompt, attachments) {
            Ok(content) => self.begin(content, false),
            Err(error) => self.update(Update::Finished(Some(error.to_string()))),
        }
    }

    pub(super) fn compact(&mut self) {
        if !self.busy() {
            self.begin(json!([{"type":"text","text":"/compact"}]), true);
        }
    }

    fn dispatch(&mut self) {
        let Some(content) = self.run.as_mut().and_then(|run| run.content.take()) else {
            return;
        };
        if let Err(error) = self.folder.verify() {
            self.finish(Some(error.to_string()));
            return;
        }
        self.place.begin_turn();
        if let Some(steps) = self.plan.next_turn() {
            self.update(Update::Plan(steps));
        }
        self.say(content);
    }

    fn say(&mut self, content: Value) {
        // Within a turn, "next" is read at the next step instead of after it.
        self.outbox.push(
            json!({"type":"user","message":{"role":"user","content":content},
            "parent_tool_use_id":null,"priority":"next"}),
        );
    }

    pub(super) fn steer(&mut self, prompt: String, attachments: &[Attachment]) {
        if self.working().is_none_or(|run| run.compacting) {
            self.update(Update::SteerFailed(
                "This turn is no longer available. Send your draft as a follow-up.".into(),
            ));
            return;
        }
        match content(&self.folder, &prompt, attachments) {
            Ok(content) => {
                self.say(content);
                self.update(Update::Steered(prompt));
            }
            Err(error) => self.update(Update::SteerFailed(error.to_string())),
        }
    }

    fn interrupt(&mut self) {
        // Also drop queued corrections, or they would start another turn.
        self.call(
            Pending::Interrupt,
            json!({"subtype":"interrupt","cancel_queued":true}),
        );
    }

    pub(super) fn stop(&mut self) {
        let Some(run) = &mut self.run else { return };
        if run.content.is_some() {
            self.finish(Some("Stopped before sending.".into()));
        } else if run.stopping.is_none() {
            run.stopping = Some(Instant::now());
            for (_, ask) in std::mem::take(&mut self.asks) {
                self.decline(&ask.id, "The user stopped this turn.");
            }
            self.interrupt();
        }
    }

    fn decline(&mut self, id: &str, message: &str) {
        self.reply(id, json!({"behavior":"deny","message":message}));
    }

    pub(super) fn decide(&mut self, request: u64, allow: bool) {
        if self
            .asks
            .get(&request)
            .is_none_or(|a| a.questions.is_some())
        {
            return;
        }
        let ask = self.asks.remove(&request).unwrap();
        if allow {
            // Leave out the suggested rules, so nothing is allowed for longer.
            self.reply(
                &ask.id,
                json!({"behavior":"allow","updatedInput":ask.input}),
            );
        } else {
            self.decline(&ask.id, DECLINED);
        }
        self.update(Update::Resolved(request));
    }

    pub(super) fn answer(&mut self, request: u64, answers: Vec<(String, String)>) {
        let Some(questions) = self.asks.get(&request).and_then(|a| a.questions.as_ref()) else {
            return;
        };
        let answers: HashMap<_, _> = answers.into_iter().collect();
        let complete = questions.len() == answers.len()
            && questions
                .iter()
                .all(|q| answers.get(q).is_some_and(|a| !a.trim().is_empty()));
        if !answers.is_empty() && !complete {
            return;
        }
        let mut ask = self.asks.remove(&request).unwrap();
        if answers.is_empty() {
            self.decline(&ask.id, "The user skipped this question.");
        } else {
            ask.input["answers"] = json!(answers);
            self.reply(
                &ask.id,
                json!({"behavior":"allow","updatedInput":ask.input}),
            );
        }
        self.update(Update::Resolved(request));
    }

    pub(super) fn rename(&mut self, name: &str) {
        self.call_when_ready(
            Pending::Other,
            json!({"subtype":"rename_session","title":name,"source":"host"}),
        );
    }

    pub(super) fn find_files(&mut self, query: String) {
        let request = json!({"subtype":"file_suggestions","query":query});
        self.call_when_ready(Pending::Files(query), request);
    }

    pub(super) fn list_skills(&mut self) {
        self.wants_skills = true;
        self.show_skills();
    }

    fn show_skills(&mut self) {
        if self.wants_skills
            && let Some(skills) = &self.skills
        {
            let path = self.folder.path().to_owned();
            self.update(Update::Skills(path, skills.clone()));
            self.wants_skills = false;
        }
    }

    fn finish(&mut self, error: Option<String>) {
        let Some(run) = self.run.take() else { return };
        self.asks.clear();
        self.tools.clear();
        self.block = None;
        if !run.compacting {
            let diff = run.edits.diff(self.place.current());
            if !diff.is_empty() {
                self.update(Update::Diff(diff));
            }
            if let Some(last) = run.last {
                self.update(Update::TurnId(last));
            }
        }
        self.limited = error.as_deref().is_some_and(crate::coding::is_usage_limit);
        self.update(Update::Finished(error));
    }

    /// The process has gone, or can't be used any more.
    pub(super) fn ended(&mut self, error: &str) {
        let stopping = self.run.as_ref().is_some_and(|r| r.stopping.is_some());
        self.finish(Some(if stopping { STOPPED } else { error }.into()));
    }

    /// Why the process should be ended. A turn itself has no time limit.
    pub(super) fn overdue(&self) -> Option<&'static str> {
        if !self.ready && self.started.elapsed() >= Duration::from_secs(60) {
            return Some("Claude did not start within 60 seconds.");
        }
        let stopping = self.run.as_ref()?.stopping?;
        (stopping.elapsed() >= Duration::from_secs(10)).then_some(STOPPED)
    }

    /// An error means the process must not be used again.
    pub(super) fn message(&mut self, m: &Value) -> Result<()> {
        match m["type"].as_str() {
            Some("control_response") => return self.response(&m["response"]),
            Some("control_request") => {
                let id = m["request_id"].as_str().unwrap_or_default();
                self.request(id, &m["request"]);
            }
            Some("control_cancel_request") => {
                let id = m["request_id"].as_str().unwrap_or_default();
                let ask = self.asks.iter().find(|(_, ask)| ask.id == id);
                if let Some((&request, _)) = ask {
                    self.asks.remove(&request);
                    self.update(Update::Resolved(request));
                }
            }
            // Subagents report back through their parent's tool result.
            _ if m["parent_tool_use_id"].is_string() => {}
            Some("system") => return self.system(m),
            Some("result") => self.result(m),
            Some("stream_event" | "assistant") if self.run.is_none() => {
                // Nobody asked for this turn, so nobody is watching it.
                if !self
                    .pending
                    .values()
                    .any(|p| matches!(p, Pending::Interrupt))
                {
                    self.interrupt();
                }
            }
            Some("stream_event") => self.stream(&m["event"]),
            Some("assistant") => self.assistant(m),
            Some("user") => self.tool_results(m),
            _ => {}
        }
        Ok(())
    }

    fn response(&mut self, response: &Value) -> Result<()> {
        let Some(pending) = response["request_id"]
            .as_str()
            .and_then(|id| self.pending.remove(id))
        else {
            return Ok(());
        };
        let error = (response["subtype"] == "error")
            .then(|| response["error"].as_str().unwrap_or("Unknown error."));
        let result = &response["response"];
        match pending {
            Pending::Initialize => {
                if let Some(error) = error {
                    anyhow::bail!("Claude reported an error. {}", printable(error));
                }
                let account = account::read(&result["account"]);
                self.account_changed = account.as_ref().ok().map(|a| &a.owner) != Some(&self.owner);
                ensure!(
                    !self.account_changed,
                    "Your Claude sign-in changed. Nothing was sent."
                );
                self.ready = true;
                self.skills = Some(
                    result["commands"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|c| c["name"].as_str())
                        .map(|name| (name.to_owned(), PathBuf::from(name)))
                        .collect(),
                );
                self.show_skills();
                for (pending, request) in std::mem::take(&mut self.later) {
                    self.call(pending, request);
                }
                self.dispatch();
            }
            Pending::Interrupt => {
                if let Some(error) = error
                    && let Some(run) = &mut self.run
                    && run.stopping.take().is_some()
                {
                    self.update(Update::StopFailed(format!(
                        "Couldn’t stop the turn. {}",
                        printable(error)
                    )));
                }
            }
            Pending::Files(query) => {
                let files = result["suggestions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s["path"].as_str())
                    .map(|path| self.folder.path().join(path))
                    .filter(|path| path.starts_with(self.folder.path()))
                    .take(6)
                    .collect();
                self.update(Update::Files(query, files));
            }
            Pending::Other => {}
        }
        Ok(())
    }

    fn request(&mut self, id: &str, request: &Value) {
        if request["subtype"] != "can_use_tool" {
            let response = if request["subtype"] == "elicitation" {
                json!({"subtype":"success","request_id":id,"response":{"action":"decline"}})
            } else {
                json!({"subtype":"error","request_id":id,"error":"Unsupported by Castle"})
            };
            self.outbox
                .push(json!({"type":"control_response","response":response}));
            return;
        }
        // Never invent an answer. Approvals belong to one live turn.
        if self.working().is_none_or(|run| run.compacting) {
            self.decline(id, "Castle has no active turn for this.");
            return;
        }
        let input = &request["input"];
        let tool = request["tool_name"].as_str().unwrap_or_default();
        self.sequence += 1;
        let number = self.sequence;
        let mut ask = Ask {
            id: id.into(),
            input: input.clone(),
            questions: None,
        };
        if tool == "AskUserQuestion" {
            let Some(questions) = questions(input) else {
                self.decline(id, "Castle can’t show this question.");
                return;
            };
            ask.questions = Some(questions.iter().map(|q| q.id.clone()).collect());
            self.asks.insert(number, ask);
            self.update(Update::Question {
                request: number,
                questions,
            });
            return;
        }
        let field = |key: &str| printable(input[key].as_str().unwrap_or_default());
        let (title, detail) = match tool {
            "Bash" => {
                let escape = if input["dangerouslyDisableSandbox"] == true {
                    "\n\nRuns outside the sandbox."
                } else {
                    ""
                };
                let folder = self.cwd.display();
                (
                    "Allow this command?",
                    format!("{folder}\n$ {}{escape}", field("command")),
                )
            }
            "SandboxNetworkAccess" => ("Allow network access?", field("host")),
            "WebFetch" => ("Allow network access?", field("url")),
            "ExitPlanMode" => ("Start on this plan?", field("plan")),
            _ if items::edits_files(tool) => (
                "Allow file changes?",
                printable(&items::proposal(tool, input, self.folder.path())),
            ),
            _ => {
                let input = serde_json::to_string_pretty(input).unwrap_or_default();
                (
                    "Allow this tool?",
                    format!("{}\n{}", printable(tool), printable(&input)),
                )
            }
        };
        let reason = request["decision_reason"]
            .as_str()
            .map(|reason| format!("{}\n\n", printable(reason)))
            .unwrap_or_default();
        self.asks.insert(number, ask);
        self.update(Update::Approval(Approval {
            request: number,
            title,
            detail: format!("{reason}{detail}"),
            diff: items::edits_files(tool),
        }));
    }

    /// The CLI says where it is when a turn starts. That is the project, or a
    /// worktree of it that Claude entered in an earlier turn.
    fn arrive(&mut self, cwd: &Path) -> bool {
        if cwd != self.folder.path() {
            let update = self.place.entered(cwd);
            if cwd.canonicalize().ok().as_deref() != Some(self.place.current().checkout()) {
                return false;
            }
            if let Some(update) = update {
                self.update(update);
            }
        }
        self.cwd = cwd.to_owned();
        true
    }

    fn system(&mut self, m: &Value) -> Result<()> {
        if self.run.is_none() {
            return Ok(());
        }
        let init = m["subtype"] == "init";
        let arrived = init
            && m["cwd"]
                .as_str()
                .is_some_and(|cwd| self.arrive(cwd.as_ref()));
        let run = self.run.as_mut().unwrap();
        match m["subtype"].as_str() {
            Some("init") => {
                ensure!(
                    m["session_id"] == self.id.as_str()
                        && arrived
                        && m["permissionMode"] == self.permissions.claude_mode()
                        && m["sandbox_enabled"] == (self.permissions == Permissions::Workspace)
                        && m["apiKeySource"] == "none",
                    "Claude could not confirm the project, your subscription or the requested permissions. Update the Claude CLI and check its settings."
                );
                if !run.opened {
                    run.opened = true;
                    self.model = m["model"].as_str().unwrap_or_default().into();
                    self.update(Update::Opened {
                        id: self.id.clone(),
                        model: self.model.clone(),
                        history: None,
                    });
                }
            }
            Some("compact_boundary") if !run.compacting => {
                self.update(Update::Item(Item {
                    id: m["uuid"].as_str().unwrap_or("compacted").into(),
                    content: Content::Progress("Context compacted".into()),
                }));
            }
            Some("status") if m["compact_result"].as_str().is_some_and(|r| r != "success") => {
                let error = m["compact_error"].as_str();
                run.error = Some(printable(
                    error.unwrap_or("Claude couldn’t compact this thread."),
                ));
            }
            _ => {}
        }
        Ok(())
    }

    fn stream(&mut self, event: &Value) {
        match event["type"].as_str() {
            Some("message_start") => {
                self.message = event["message"]["id"].as_str().map(String::from);
            }
            Some("content_block_start") => {
                self.block = self.message.clone().zip(event["index"].as_u64());
            }
            Some("content_block_delta") => {
                if let Some(delta) = event["delta"]["text"].as_str()
                    && let Some((message, index)) = &self.block
                {
                    self.update(Update::Text {
                        id: format!("{message}-{index}"),
                        delta: delta.into(),
                    });
                }
            }
            Some("message_delta") => {
                let usage = &event["usage"];
                let run = self.run.as_mut().unwrap();
                run.context = [
                    "input_tokens",
                    "cache_creation_input_tokens",
                    "cache_read_input_tokens",
                    "output_tokens",
                ]
                .iter()
                .filter_map(|key| usage[key].as_u64())
                .sum();
            }
            _ => {}
        }
    }

    fn assistant(&mut self, m: &Value) {
        let run = self.run.as_mut().unwrap();
        let uuid = m["uuid"].as_str().unwrap_or_default();
        run.last = Some(uuid.into());
        if m["error"].is_string() {
            // The result repeats this as the reason the turn failed.
            return;
        }
        let message = m["message"]["id"].as_str().unwrap_or_default();
        for part in m["message"]["content"].as_array().into_iter().flatten() {
            match part["type"].as_str() {
                Some("text") => {
                    let Some(text) = part["text"].as_str() else {
                        continue;
                    };
                    // The finished block replaces the text streamed for it.
                    let id = match &self.block {
                        Some((open, index)) if open == message => format!("{message}-{index}"),
                        _ => uuid.to_owned(),
                    };
                    self.update(Update::Item(Item {
                        id,
                        content: Content::Message(text.into()),
                    }));
                }
                Some("tool_use") => {
                    let (Some(id), Some(name)) = (part["id"].as_str(), part["name"].as_str())
                    else {
                        continue;
                    };
                    let input = &part["input"];
                    self.tools.insert(id.into(), (name.into(), input.clone()));
                    let root = self.folder.path();
                    if let Some(content) = items::tool(name, input, &Outcome::Running, root) {
                        self.update(Update::Item(Item {
                            id: id.into(),
                            content,
                        }));
                    }
                }
                _ => {}
            }
        }
    }

    fn tool_results(&mut self, m: &Value) {
        let Some(run) = &mut self.run else { return };
        if let Some(uuid) = m["uuid"].as_str() {
            run.last = Some(uuid.into());
        }
        let result = &m["tool_use_result"];
        for block in m["message"]["content"].as_array().into_iter().flatten() {
            let Some(id) = block["tool_use_id"].as_str() else {
                continue;
            };
            let Some((name, input)) = self.tools.remove(id) else {
                continue;
            };
            if block["is_error"] != true {
                if items::edits_files(&name)
                    && let Some(run) = &mut self.run
                {
                    run.edits.record(result);
                }
                self.follow(&name, &input, result);
                if let Some(steps) = self.plan.apply(&name, &input, result) {
                    self.update(Update::Plan(steps));
                }
            }
            if name == "Bash"
                && !items::declined(block)
                && let Some(command) = input["command"].as_str()
                && let Some(update) = self.place.ran(command, block["is_error"] != true)
            {
                self.update(update);
            }
            let outcome = Outcome::Finished(block, result);
            let root = self.folder.path();
            if let Some(content) = items::tool(&name, &input, &outcome, root) {
                self.update(Update::Item(Item {
                    id: id.into(),
                    content,
                }));
            }
        }
    }

    /// Moves the chat to where a finished call says the work is.
    fn follow(&mut self, name: &str, input: &Value, result: &Value) {
        let path = match name {
            "EnterWorktree" => result["worktreePath"].as_str().map(PathBuf::from),
            "ExitWorktree" => Some(self.folder.path().to_owned()),
            _ if items::edits_files(name) => Some(items::edited_path(input).into()),
            _ => None,
        };
        let Some(path) = path else { return };
        let update = self.place.edited(&path);
        if !items::edits_files(name) {
            self.cwd = path;
        }
        if let Some(update) = update {
            self.update(update);
        }
    }

    fn result(&mut self, m: &Value) {
        let Some(run) = &self.run else { return };
        // A correction that arrived too late to join this turn follows it.
        if run.stopping.is_none() && m["queued_turn_count"].as_u64().unwrap_or(0) > 0 {
            return;
        }
        let window = m["modelUsage"][&self.model]["contextWindow"].as_u64();
        if let Some(window) = window.filter(|&n| n > 0)
            && run.context > 0
        {
            let percent = run.context.saturating_mul(100) / window;
            self.update(Update::Usage(format!("{percent}% context")));
        }
        let error = if run.stopping.is_some() {
            Some(STOPPED.to_owned())
        } else if m["is_error"] == true {
            let text = m["result"].as_str().filter(|text| !text.is_empty());
            Some(printable(
                text.unwrap_or("Claude did not finish this turn."),
            ))
        } else {
            run.error.clone()
        };
        self.finish(error);
    }
}

fn questions(input: &Value) -> Option<Vec<Question>> {
    let items = input["questions"]
        .as_array()
        .filter(|q| !q.is_empty() && q.len() <= 12)?;
    items
        .iter()
        .map(|q| {
            // Claude looks answers up by the question's exact text.
            let text = q["question"].as_str()?;
            Some(Question {
                id: text.into(),
                text: printable(text),
                options: q["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|o| {
                        Some((
                            o["label"].as_str()?.into(),
                            printable(o["description"].as_str().unwrap_or_default()),
                        ))
                    })
                    .collect(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;

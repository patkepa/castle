//! Optional Codex operations. A failed side request must never end another turn.
use super::{Action, Event, Key, Pending, Place, Run, Server, Turn, Update, Workspace};
use crate::coding::{Attachment, Model, mark_default};
use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use std::collections::HashMap;

fn input(folder: &Workspace, prompt: &str, attachments: &[Attachment]) -> Result<Vec<Value>> {
    let mut text = prompt.to_owned();
    let mut parts = Vec::new();
    for attachment in attachments {
        match attachment {
            Attachment::Castle(item) => {
                if let Some(png) = &item.png {
                    parts
                        .push(json!({"type":"image","url":format!("data:image/png;base64,{png}")}));
                }
            }
            Attachment::Image(path) => {
                ensure!(path.is_file(), "An image is no longer available.");
                parts.push(json!({"type":"localImage","path":path}));
            }
            Attachment::Path(path) => {
                let path = path.canonicalize()?;
                ensure!(
                    path.starts_with(folder.path()),
                    "Choose files inside the project."
                );
                text.push_str(&format!(
                    "\nProject path: {}",
                    path.strip_prefix(folder.path())?.display()
                ));
            }
            Attachment::Skill { name, path } => {
                text.push_str(&format!("\n${name}"));
                parts.push(json!({"type":"skill","name":name,"path":path}));
            }
        }
    }
    crate::coding::context::append(&mut text, attachments);
    parts.insert(0, json!({"type":"text","text":text,"text_elements":[]}));
    Ok(parts)
}

pub(super) fn turn(run: &Run, prompt: &str) -> Result<Value> {
    let options = &run.options;
    let mut params = json!({
        "threadId": run.thread,
        "input": input(&run.folder, prompt, &options.attachments)?,
        "sandboxPolicy": {
            "type": "workspaceWrite",
            "writableRoots": [],
            "networkAccess": false,
            "excludeTmpdirEnvVar": false,
            "excludeSlashTmp": false
        },
        "approvalPolicy": "on-request",
        "approvalsReviewer": "user"
    });
    if let Some(model) = &options.model {
        params["model"] = json!(model);
    }
    if let Some(effort) = &options.effort {
        params["effort"] = json!(effort);
    }
    Ok(params)
}

pub(super) fn review(run: &Run, review: &super::BranchReview) -> Result<Value> {
    review.checkout.verify()?;
    // baseBranch always uses the thread's original cwd. A followed worktree
    // needs an explicit path in the review instructions.
    let target = if review.checkout.path() == run.folder.path() {
        json!({"type":"baseBranch", "branch":review.branch})
    } else {
        json!({"type":"custom", "instructions":review.instructions()})
    };
    Ok(json!({"threadId":run.thread, "delivery":"inline", "target":target}))
}

pub(super) fn page(id: &str, cursor: Option<&str>) -> Value {
    json!({"threadId":id,"limit":30,"sortDirection":"desc","itemsView":"full","cursor":cursor.filter(|c|!c.is_empty())})
}

impl Server<'_> {
    pub(super) fn list(&mut self, folder: Workspace, cursor: Option<String>) {
        if self.account.is_some() {
            // Codex can label app-server threads as vscode. Pending::List
            // still checks Castle ownership before showing any results.
            let params = json!({"cwd":folder.path(),"currentAccountOnly":true,"cursor":cursor,
                "sourceKinds":["appServer","vscode"],"modelProviders":["openai"],"limit":100,"sortKey":"updated_at"});
            self.call(
                Pending::List(folder, cursor.is_some()),
                "thread/list",
                params,
            );
        }
    }

    pub(super) fn extra_action(&mut self, action: Action) {
        if self.account.is_none() {
            return;
        }
        match action {
            Action::Steer {
                key,
                prompt,
                attachments,
            } => {
                let Some(run) = self
                    .runs
                    .get(&key)
                    .filter(|r| !r.stopping && !r.compacting && r.turn.is_some())
                else {
                    return self.update(
                        key,
                        Update::SteerFailed(
                            "This turn is no longer available. Send your draft as a follow-up."
                                .into(),
                        ),
                    );
                };
                match run
                    .folder
                    .verify()
                    .and_then(|_| input(&run.folder, &prompt, &attachments))
                {
                    Ok(parts) => {
                        let params =
                            json!({"threadId":run.thread,"expectedTurnId":run.turn,"input":parts});
                        self.call(Pending::Steer(key, prompt), "turn/steer", params);
                    }
                    Err(e) => self.update(key, Update::SteerFailed(e.to_string())),
                }
            }
            Action::Answer {
                key,
                request,
                answers,
            } => {
                let Some(run) = self.runs.get_mut(&key).filter(|r| !r.stopping) else {
                    return;
                };
                let Some((id, questions)) = run.questions.get(&request) else {
                    return;
                };
                let values: HashMap<_, _> = answers.into_iter().collect();
                if !values.is_empty()
                    && (questions.len() != values.len()
                        || questions
                            .iter()
                            .any(|q| values.get(q).is_none_or(|a| a.trim().is_empty())))
                {
                    return;
                }
                let answers: HashMap<_, _> = values
                    .into_iter()
                    .map(|(k, v)| (k, json!({"answers":[v]})))
                    .collect();
                self.outbox
                    .push(json!({"id":id,"result":{"answers":answers}}));
                run.questions.remove(&request);
                self.update(key, Update::Resolved(request));
            }
            Action::Models => {
                // The list names Codex's own default, not the configured model.
                let params = json!({"excludeOrigins":true});
                self.call(Pending::Config, "config/read", params);
                self.read_limits(true);
            }
            Action::Limits => self.read_limits(false),
            Action::Skills { key, folder } => self.call(
                Pending::Skills(key, folder.path().to_owned()),
                "skills/list",
                json!({"cwds":[folder.path()]}),
            ),
            Action::Files { key, folder, query } => {
                let params = json!({"query":query,"roots":[folder.path()],"cancellationToken":format!("castle-{key}")});
                self.call(Pending::Files(key, query), "fuzzyFileSearch", params);
            }
            Action::Rename { key, name } => {
                if let Some(id) = self.loaded.get(&key) {
                    let params = json!({"threadId":id,"name":name});
                    self.call(Pending::Rename(key, name), "thread/name/set", params);
                } else {
                    self.reopen(key);
                }
            }
            Action::Archive(key) => {
                if let Some(id) = self
                    .loaded
                    .get(&key)
                    .filter(|_| !self.runs.contains_key(&key))
                {
                    self.call(
                        Pending::Archive(key),
                        "thread/archive",
                        json!({"threadId":id}),
                    );
                } else {
                    self.reopen(key);
                }
            }
            Action::Unarchive { folder, id } => {
                let params = json!({"threadId":id});
                self.call(Pending::Unarchive(folder, id), "thread/unarchive", params);
            }
            Action::Older { key, before } => {
                if let Some(id) = self.loaded.get(&key) {
                    let params = page(id, Some(&before));
                    self.call(
                        Pending::Older(key, Some(before)),
                        "thread/turns/list",
                        params,
                    );
                } else {
                    self.reopen(key);
                }
            }
            Action::Compact { key, folder } => {
                if let Some(id) = self
                    .loaded
                    .get(&key)
                    .filter(|_| !self.runs.contains_key(&key))
                    .cloned()
                {
                    self.runs.insert(
                        key,
                        Run {
                            place: Place::new(folder.clone()),
                            folder,
                            thread: Some(id.clone()),
                            turn: None,
                            input: None,
                            options: Default::default(),
                            resuming: false,
                            compacting: true,
                            questions: HashMap::new(),
                            stopping: false,
                            patches: HashMap::new(),
                            approvals: HashMap::new(),
                        },
                    );
                    self.call(
                        Pending::Compact(key),
                        "thread/compact/start",
                        json!({"threadId":id}),
                    );
                } else {
                    self.update(
                        key,
                        Update::Finished(Some("Reopen the thread to compact it.".into())),
                    );
                }
            }
            _ => unreachable!(),
        }
    }

    fn list_models(&mut self, model: Option<String>, effort: Option<String>) {
        self.call(Pending::Models(model, effort), "model/list", json!({}));
    }

    fn reopen(&self, key: Key) {
        self.update(
            key,
            Update::Notice("Reopen the thread to use this action.".into()),
        );
    }

    pub(super) fn failed(&mut self, pending: Pending, error: &str) -> Result<()> {
        match pending {
            Pending::Open(key)
            | Pending::Start(key)
            | Pending::History(key, ..)
            | Pending::Compact(key) => self.finish(key, Some(error.into())),
            Pending::Stop(key) => {
                if let Some(run) = self.runs.get_mut(&key) {
                    run.stopping = false;
                    self.update(
                        key,
                        Update::StopFailed(format!("Couldn’t stop the turn. {error}")),
                    );
                }
            }
            Pending::Steer(key, _) => self.update(key, Update::SteerFailed(error.into())),
            Pending::Older(key, cursor) => {
                self.update(key, Update::OlderCursor(cursor));
                self.update(key, Update::Notice(error.into()));
            }
            Pending::Rename(key, _) | Pending::Archive(key) | Pending::Skills(key, _) => {
                self.update(key, Update::Notice(error.into()))
            }
            Pending::Files(key, query) => self.update(key, Update::Files(query, vec![])),
            Pending::Account if self.account.is_none() => (self.emit)(Event::SignedOut(Some(
                format!("Couldn’t verify your Codex sign-in. {error}"),
            ))),
            Pending::SignIn => (self.emit)(Event::SignedOut(Some(error.into()))),
            Pending::Initialize | Pending::Account => bail!("Codex reported an error. {error}"),
            Pending::Limits => self.replace_limits(&Value::Null),
            // An older CLI has no such request. Its own default still works.
            Pending::Config => self.list_models(None, None),
            Pending::Models(..) => (self.emit)(Event::ModelsFailed(error.into())),
            Pending::List(..) | Pending::Close | Pending::Unarchive(..) => {
                (self.emit)(Event::Notice(error.into()))
            }
        }
        Ok(())
    }

    pub(super) fn extra_result(&mut self, pending: Pending, result: &Value) {
        let data = || result["data"].as_array().into_iter().flatten();
        match pending {
            Pending::Config => {
                let text = |key: &str| result["config"][key].as_str().map(String::from);
                self.list_models(text("model"), text("model_reasoning_effort"));
            }
            Pending::Models(model, effort) => {
                let mut models: Vec<_> = data()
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
                (self.emit)(Event::Models(models));
            }
            Pending::Limits => self.replace_limits(result),
            Pending::Steer(key, prompt) => self.update(key, Update::Steered(prompt)),
            Pending::Rename(key, name) => self.update(key, Update::Renamed(name)),
            Pending::Archive(key) => {
                self.loaded.remove(&key);
                self.update(key, Update::Archived);
            }
            Pending::Unarchive(folder, id) => {
                (self.emit)(Event::Unarchived(id));
                self.list(folder, None);
            }
            Pending::Skills(key, folder) => self.update(
                key,
                Update::Skills(
                    folder,
                    data()
                        .flat_map(|group| group["skills"].as_array().into_iter().flatten())
                        .filter(|s| s["enabled"] == true)
                        .filter_map(|s| {
                            Some((s["name"].as_str()?.into(), s["path"].as_str()?.into()))
                        })
                        .collect(),
                ),
            ),
            Pending::Files(key, query) => self.update(
                key,
                Update::Files(
                    query,
                    result["files"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .take(6)
                        .filter_map(|f| {
                            Some(
                                std::path::Path::new(f["root"].as_str()?).join(f["path"].as_str()?),
                            )
                        })
                        .collect(),
                ),
            ),
            Pending::Compact(_) => {}
            Pending::Older(key, _) => {
                let turns = data().rev().map(Turn::read).collect();
                self.update(key, Update::Earlier(turns));
                self.update(
                    key,
                    Update::OlderCursor(result["nextCursor"].as_str().map(String::from)),
                );
            }
            Pending::History(key, id, model) => {
                let turns = data().rev().map(Turn::read).collect();
                self.ready(
                    key,
                    id,
                    model,
                    turns,
                    result["nextCursor"].as_str().map(String::from),
                );
            }
            _ => unreachable!(),
        }
    }
}

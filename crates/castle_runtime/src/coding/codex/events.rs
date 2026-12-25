use anyhow::Result;
use serde_json::{Value, json};

use super::{Event, Key, Pending, Server, Update};
use crate::coding::{
    Approval, Content, Item, Question,
    transcript::{outcome, patch},
};

impl Server<'_> {
    fn key(&self, params: &Value) -> Option<Key> {
        let id = params["threadId"].as_str()?;
        self.runs
            .iter()
            .find_map(|(&key, run)| (run.thread.as_deref() == Some(id)).then_some(key))
    }

    fn active(&self, params: &Value) -> Option<Key> {
        let key = self.key(params)?;
        let turn = params["turnId"]
            .as_str()
            .or_else(|| params["turn"]["id"].as_str())?;
        (self.runs[&key].turn.as_deref() == Some(turn)).then_some(key)
    }

    pub(super) fn notification(&mut self, method: &str, p: &Value) -> Result<()> {
        match method {
            "account/login/completed"
                if self.login.is_some() && self.login.as_deref() == p["loginId"].as_str() =>
            {
                self.login = None;
                if p["success"] == true {
                    self.call(Pending::Account, "account/read", json!({}));
                } else {
                    (self.emit)(Event::SignedOut(Some(
                        "ChatGPT sign-in failed or was cancelled.".into(),
                    )));
                }
            }
            "account/updated" if self.account.is_some() => {
                self.call(Pending::Account, "account/read", json!({}));
            }
            "account/rateLimits/updated" if self.account.is_some() => {
                self.update_limits(&p["rateLimits"]);
            }
            "thread/tokenUsage/updated" => {
                let usage = &p["tokenUsage"];
                if let Some(key) = self.key(p)
                    && let Some(n) = usage["last"]["totalTokens"].as_u64()
                {
                    let label = usage["modelContextWindow"]
                        .as_u64()
                        .filter(|w| *w > 0)
                        .map_or_else(
                            || format!("{n} tokens"),
                            |w| format!("{}% context", n.saturating_mul(100) / w),
                        );
                    self.update(key, Update::Usage(label));
                }
            }
            "serverRequest/resolved" => {
                if let Some(key) = self.key(p) {
                    let run = self.runs.get_mut(&key).unwrap();
                    if let Some((&request, _)) = run
                        .questions
                        .iter()
                        .find(|(_, (id, _))| *id == p["requestId"])
                    {
                        run.questions.remove(&request);
                        self.update(key, Update::Resolved(request));
                        return Ok(());
                    }
                    let approvals = &mut run.approvals;
                    if let Some((&request, _)) =
                        approvals.iter().find(|(_, id)| **id == p["requestId"])
                    {
                        approvals.remove(&request);
                        self.update(key, Update::Resolved(request));
                    }
                }
            }
            "turn/started" => {
                // Some servers send the notification before the RPC reply.
                if let Some(key) = self.key(p)
                    && (self.runs[&key].compacting
                        || self
                            .pending
                            .values()
                            .any(|(_, v)| matches!(v, Pending::Start(k) if *k == key)))
                    && let Some(id) = p["turn"]["id"].as_str()
                {
                    self.runs.get_mut(&key).unwrap().turn = Some(id.into());
                    self.update(key, Update::TurnId(id.into()));
                    if self.runs[&key].stopping {
                        self.stop(key);
                    }
                }
            }
            _ => {
                if let Some(key) = self.active(p) {
                    self.progress(key, method, p);
                }
            }
        }
        Ok(())
    }

    fn progress(&mut self, key: Key, method: &str, p: &Value) {
        let id = || p["itemId"].as_str().unwrap_or_default().to_owned();
        let delta = || p["delta"].as_str().unwrap_or_default().to_owned();
        let update = match method {
            "turn/plan/updated" => Update::Plan(
                p["plan"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| {
                        Some((s["step"].as_str()?.into(), s["status"].as_str()?.into()))
                    })
                    .collect(),
            ),
            "model/rerouted" => Update::Model(p["toModel"].as_str().unwrap_or("Codex").into()),
            "item/started" | "item/completed" => {
                let item = &p["item"];
                let Some(row) = Item::read(item) else { return };
                if item["type"] == "fileChange" {
                    let patches = &mut self.runs.get_mut(&key).unwrap().patches;
                    if method == "item/started" {
                        patches.insert(row.id.clone(), patch(&item["changes"]));
                    } else {
                        patches.remove(&row.id);
                    }
                }
                let read_only = matches!(row.content, Content::Inspection { .. });
                self.update(key, Update::Item(row));
                if method == "item/completed" && !read_only {
                    self.follow(key, item);
                }
                return;
            }
            "item/fileChange/patchUpdated" => {
                self.runs
                    .get_mut(&key)
                    .unwrap()
                    .patches
                    .insert(id(), patch(&p["changes"]));
                return;
            }
            "item/agentMessage/delta" | "item/plan/delta" => Update::Text {
                id: id(),
                delta: delta(),
            },
            "item/commandExecution/outputDelta" => Update::Output {
                id: id(),
                delta: delta(),
            },
            "turn/diff/updated" => {
                let diff = p["diff"].as_str().unwrap_or_default();
                Update::Diff(self.runs[&key].place.localize(diff))
            }
            "turn/completed" => {
                self.finish(key, outcome(&p["turn"]));
                return;
            }
            _ => return,
        };
        self.update(key, update);
    }

    /// Moves the chat to where a finished step says the work is.
    fn follow(&mut self, key: Key, item: &Value) {
        let run = self.runs.get_mut(&key).unwrap();
        let completed = item["status"] == "completed";
        let update = match item["type"].as_str() {
            Some("commandExecution") if item["status"] != "declined" => {
                let made = item["command"]
                    .as_str()
                    .and_then(|c| run.place.ran(c, completed));
                let cwd = item["cwd"].as_str().filter(|_| completed);
                made.or_else(|| cwd.and_then(|cwd| run.place.entered(cwd.as_ref())))
            }
            Some("fileChange") if completed => {
                let last = item["changes"]
                    .as_array()
                    .and_then(|changes| changes.last());
                let path = last.and_then(|change| change["path"].as_str());
                path.and_then(|path| run.place.edited(&run.folder.path().join(path)))
            }
            _ => None,
        };
        if let Some(update) = update {
            self.update(key, update);
        }
    }

    pub(super) fn request(&mut self, method: &str, id: &Value, p: &Value) {
        if method == "item/tool/requestUserInput" {
            if let Some(key) = self.active(p)
                && let Some(run) = self.runs.get_mut(&key)
                && !run.stopping
                && let Some(items) = p["questions"]
                    .as_array()
                    .filter(|q| !q.is_empty() && q.len() <= 12)
                && let Some(questions) = items
                    .iter()
                    .map(|q| {
                        if q["isSecret"] == true {
                            return None;
                        }
                        Some(Question {
                            id: q["id"].as_str()?.into(),
                            text: q["question"].as_str()?.into(),
                            options: q["options"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(|o| {
                                    Some((
                                        o["label"].as_str()?.into(),
                                        o["description"].as_str().unwrap_or_default().into(),
                                    ))
                                })
                                .collect(),
                        })
                    })
                    .collect::<Option<Vec<_>>>()
            {
                self.sequence += 1;
                let request = self.sequence;
                run.questions.insert(
                    request,
                    (id.clone(), questions.iter().map(|q| q.id.clone()).collect()),
                );
                self.update(key, Update::Question { request, questions });
            } else {
                self.outbox.push(json!({"id":id,"result":{"answers":{}}}));
            }
            return;
        }
        // Never grant persistent access, invent a user answer, or pass through
        // unknown server requests. Approvals are bound to one live turn.
        if let Some(key) = self.active(p)
            && let Some(run) = self.runs.get_mut(&key)
            && !run.stopping
            && !run.compacting
            && let Some((title, detail, diff)) = match method {
                "item/commandExecution/requestApproval" => command(p),
                "item/fileChange/requestApproval" if p["grantRoot"].is_null() => p["itemId"]
                    .as_str()
                    .and_then(|i| run.patches.get(i))
                    .filter(|s| !s.is_empty())
                    .map(|s| ("Allow file changes?", s.clone(), true)),
                _ => None,
            }
        {
            self.sequence += 1;
            let request = self.sequence;
            run.approvals.insert(request, id.clone());
            let reason = p["reason"]
                .as_str()
                .map(|s| format!("{s}\n\n"))
                .unwrap_or_default();
            self.update(
                key,
                Update::Approval(Approval {
                    request,
                    title,
                    detail: format!("{reason}{detail}"),
                    diff,
                }),
            );
            return;
        }
        let result = match method {
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                json!({"decision":"decline"})
            }
            "item/permissions/requestApproval" => json!({"permissions":{},"scope":"turn"}),
            "mcpServer/elicitation/request" => {
                json!({"action":"decline","content":null,"_meta":null})
            }
            _ => {
                self.outbox.push(
                    json!({"id":id,"error":{"code":-32601,"message":"Unsupported by Castle"}}),
                );
                return;
            }
        };
        self.outbox.push(json!({"id":id,"result":result}));
    }
}

fn command(p: &Value) -> Option<(&'static str, String, bool)> {
    let cwd = p["cwd"].as_str().unwrap_or_default();
    let command = p["command"].as_str().unwrap_or_default();
    if let Some(host) = p["networkApprovalContext"]["host"].as_str() {
        let protocol = p["networkApprovalContext"]["protocol"]
            .as_str()
            .unwrap_or_default();
        return Some((
            "Allow network access?",
            format!("{protocol} · {host}\n{cwd}\n{command}"),
            false,
        ));
    }
    if command.trim().is_empty() {
        return None;
    }
    let title = if p["kind"] == "writeStdin" {
        "Allow terminal input?"
    } else {
        "Allow this command?"
    };
    Some((title, format!("{cwd}\n$ {command}"), false))
}

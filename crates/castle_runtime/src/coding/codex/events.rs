use anyhow::Result;
use serde_json::{Value, json};

use super::{Event, Key, Pending, Server, Update};
use crate::coding::{
    Approval, Item,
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
            "serverRequest/resolved" => {
                if let Some(key) = self.key(p) {
                    let approvals = &mut self.runs.get_mut(&key).unwrap().approvals;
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
                    && self
                        .pending
                        .values()
                        .any(|(_, v)| matches!(v, Pending::Start(k) if *k == key))
                    && let Some(id) = p["turn"]["id"].as_str()
                {
                    self.runs.get_mut(&key).unwrap().turn = Some(id.into());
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
                Update::Item(row)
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
            "turn/diff/updated" => Update::Diff(p["diff"].as_str().unwrap_or_default().to_owned()),
            "turn/completed" => {
                self.finish(key, outcome(&p["turn"]));
                return;
            }
            _ => return,
        };
        self.update(key, update);
    }

    pub(super) fn request(&mut self, method: &str, id: &Value, p: &Value) {
        // Never grant persistent access, invent a user answer, or pass through
        // unknown server requests. Approvals are bound to one live turn.
        if let Some(key) = self.active(p)
            && let Some(run) = self.runs.get_mut(&key)
            && !run.stopping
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

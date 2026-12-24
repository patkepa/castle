use std::{collections::VecDeque, sync::Arc};

use anyhow::{Context, Result, bail, ensure};
use rig_core::{
    message::ToolName,
    tool::{DynamicTool, ToolOutput},
};
use serde_json::{Value, json};
use tokio::sync::{Mutex, oneshot};

use super::{Approval, MAX_TOOL_BYTES, Notify, Proposal, Update, Workspace, check_cancelled};
use crate::ChatRun;

const MAX_CALLS: usize = 48;
const PASSAGE: usize = 12_000;
const LIMIT: &str = "Tool limit reached. Finish using the available evidence.";

struct Tools {
    workspace: Workspace,
    run: ChatRun,
    update: Notify,
    // Models can dispatch more than one tool at once. Serialize approvals
    // and the disclosure budget so the user always reviews one action.
    budget: Mutex<Budget>,
}

struct Budget {
    calls: usize,
    bytes: usize,
}

pub(super) fn definitions(
    workspace: Workspace,
    edits: bool,
    run: ChatRun,
    update: Notify,
) -> Vec<DynamicTool> {
    let tools = Arc::new(Tools {
        workspace,
        run,
        update,
        budget: Mutex::new(Budget {
            calls: MAX_CALLS,
            bytes: MAX_TOOL_BYTES,
        }),
    });
    let text = json!({"type":"string"});
    let mut definitions = vec![
        (
            "list_files",
            "List a relative directory, using an empty path for the root. A trailing slash denotes a directory.",
            json!({"path":text}),
        ),
        (
            "read_file",
            "Read a UTF-8 source passage from a relative path, starting at line 1 or later.",
            json!({"path":text,"line":{"type":"integer"}}),
        ),
        (
            "search_code",
            "Search for a literal substring in a relative directory, using an empty path for the root. Returns matching file names, lines and excerpts.",
            json!({"path":text,"query":text}),
        ),
    ];
    if edits && Workspace::WRITABLE {
        definitions.push((
            "edit_file",
            "Ask to replace one unique, exact occurrence of find in a UTF-8 file. Read first. For a new or empty file use an empty find. Parent must exist.",
            json!({"path":text,"find":text,"replacement":text}),
        ));
        #[cfg(not(target_os = "ios"))]
        definitions.push((
            "run_check",
            "Request approval to run a project check in the selected folder and inspect the output.",
            json!({"command":{"type":"string","enum":super::checks::COMMANDS}}),
        ));
    }
    definitions
        .into_iter()
        .map(|(name, description, properties)| {
            let required = properties.as_object().unwrap().keys().collect::<Vec<_>>();
            let schema = json!({
                "type":"object",
                "properties":properties,
                "required":required,
                "additionalProperties":false
            });
            let tools = tools.clone();
            DynamicTool::new(
                ToolName::new(name).expect("static tool name"),
                description,
                schema,
                move |args| {
                    let tools = tools.clone();
                    Box::pin(async move { Ok(ToolOutput::json(tools.call(name, args).await)) })
                },
            )
        })
        .collect()
}

impl Tools {
    fn activity(&self, label: String, detail: Option<String>) {
        (self.update)(Update::Activity { label, detail });
    }

    async fn approve(&self, proposal: Proposal) -> bool {
        let (reply, decision) = oneshot::channel();
        (self.update)(Update::Review(Approval { proposal, reply }));
        decision.await == Ok(true) && !self.run.is_cancelled()
    }

    async fn call(&self, name: &'static str, args: Value) -> Value {
        let mut budget = self.budget.lock().await;
        if budget.calls == 0 || budget.bytes < 512 || self.run.is_cancelled() {
            return json!({"limit":LIMIT});
        }
        budget.calls -= 1;
        let result = self.execute(name, args).await.unwrap_or_else(|_| {
            let message = match name {
                "edit_file" => "Edit failed. Check the path, read the current file, and use a small unique exact match.",
                "run_check" => "Could not run the check. Check the tool installation and the project folder.",
                _ => "Could not read this source. Check the relative path, line and file type. Some files are excluded.",
            };
            self.activity(message.into(), None);
            json!({"error":message})
        });
        let bytes = serde_json::to_vec(&result).unwrap_or_default().len();
        if bytes > budget.bytes {
            budget.bytes = 0;
            return json!({"limit":LIMIT});
        }
        budget.bytes -= bytes;
        result
    }

    async fn execute(&self, name: &'static str, args: Value) -> Result<Value> {
        check_cancelled(&self.run)?;
        let workspace = self.workspace.clone();
        let run = self.run.clone();
        let arg = |key: &str| {
            args[key]
                .as_str()
                .map(str::to_owned)
                .context("Expected text")
        };
        match name {
            "edit_file" => {
                let (path, find, replacement) = (arg("path")?, arg("find")?, arg("replacement")?);
                let edit = tokio::task::spawn_blocking(move || {
                    workspace.prepare(&path, &find, &replacement)
                })
                .await??;
                let path = edit.path.clone();
                let diff = edit.diff.clone();
                if !self
                    .approve(Proposal::Edit {
                        path: path.clone(),
                        diff: diff.clone(),
                    })
                    .await
                {
                    self.activity(format!("Declined edit to {path}"), None);
                    return Ok(json!({"declined":true}));
                }
                let workspace = self.workspace.clone();
                tokio::task::spawn_blocking(move || workspace.apply(edit, &run)).await??;
                self.activity(format!("Edited {path}"), Some(diff));
                Ok(json!({"applied":true}))
            }
            #[cfg(not(target_os = "ios"))]
            "run_check" => {
                let command = super::checks::COMMANDS
                    .iter()
                    .copied()
                    .find(|cmd| args["command"] == *cmd)
                    .context("Unknown check")?;
                if !self.approve(Proposal::Check { command }).await {
                    self.activity(format!("Declined {command}"), None);
                    return Ok(json!({"declined":true}));
                }
                self.activity(format!("Running {command}"), None);
                let (status, output) = super::checks::run(workspace, command, run).await?;
                self.activity(format!("{command} · {status}"), Some(output.clone()));
                Ok(json!({"status":status,"output":output}))
            }
            _ => {
                let path = arg("path")?;
                let label = match name {
                    "list_files" => {
                        format!("Listed {}", if path.is_empty() { "./" } else { &path })
                    }
                    "read_file" => format!("Read {path}"),
                    "search_code" => format!(
                        "Searched for “{}”",
                        arg("query")?.chars().take(80).collect::<String>()
                    ),
                    _ => bail!("Unknown tool"),
                };
                if name == "read_file" {
                    run.record_read();
                } else {
                    run.record_search();
                }
                let value = tokio::task::spawn_blocking(move || match name {
                    "list_files" => {
                        let entries = workspace.folder(path.trim_end_matches('/'))?.list()?;
                        let mut bytes = 0;
                        let shown = entries
                            .iter()
                            .take_while(|entry| {
                                bytes += entry.len() + 3;
                                bytes <= PASSAGE
                            })
                            .collect::<Vec<_>>();
                        Ok(json!({"entries":shown,"limited":shown.len()<entries.len()}))
                    }
                    "read_file" => {
                        let line =
                            usize::try_from(args["line"].as_u64().context("Expected line")?)?;
                        let text = workspace.read(&path)?;
                        ensure!(line > 0, "Invalid line.");
                        let offset = text
                            .split_inclusive('\n')
                            .take(line - 1)
                            .map(str::len)
                            .sum::<usize>();
                        let rest = &text[offset..];
                        ensure!(!rest.is_empty() || line == 1, "Invalid line.");
                        let excerpt = &rest[..rest.floor_char_boundary(PASSAGE)];
                        Ok(json!({"text":excerpt,"start":line,"limited":rest.len()>excerpt.len()}))
                    }
                    _ => search(
                        &workspace,
                        path,
                        args["query"].as_str().context("Expected text")?,
                        &run,
                    ),
                })
                .await??;
                self.activity(label, None);
                Ok(value)
            }
        }
    }
}

fn search(workspace: &Workspace, root: String, query: &str, run: &ChatRun) -> Result<Value> {
    ensure!(
        !query.trim().is_empty() && query.len() <= 256,
        "Expected a short query."
    );
    let mut pending = VecDeque::from([root.trim_end_matches('/').to_owned()]);
    let mut hits = Vec::new();
    let mut bytes = 0;
    let mut scanned = 0;
    let mut output = 0;
    while let Some(dir) = pending.pop_front() {
        check_cancelled(run)?;
        // Reuse the open directory and its ignore rules for all its files.
        let Ok(folder) = workspace.folder(&dir) else {
            continue;
        };
        let Ok(entries) = folder.list() else {
            continue;
        };
        for entry in entries {
            check_cancelled(run)?;
            scanned += 1;
            if scanned > 4000 || bytes > 32 * 1024 * 1024 {
                return Ok(json!({"hits":hits,"limited":true}));
            }
            let path = if dir.is_empty() {
                entry.clone()
            } else {
                format!("{dir}/{entry}")
            };
            if let Some(subdir) = path.strip_suffix('/') {
                pending.push_back(subdir.to_owned());
                continue;
            }
            let Ok(text) = folder.read(&entry) else {
                continue;
            };
            bytes += text.len();
            for (index, line) in text.lines().enumerate().filter(|(_, l)| l.contains(query)) {
                let line = &line[..line.floor_char_boundary(240)];
                output += path.len() + line.len() + 64;
                if hits.len() == 40 || output > PASSAGE {
                    return Ok(json!({"hits":hits,"limited":true}));
                }
                hits.push(json!({"path":path,"line":index+1,"text":line}));
            }
        }
    }
    Ok(json!({"hits":hits,"limited":false}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChatAudit, ChatProviderKind};
    use std::fs;

    #[tokio::test]
    async fn only_an_explicit_yes_applies_the_proposed_edit() {
        let dir = tempfile::Builder::new().prefix("repo-").tempdir().unwrap();
        let source = dir.path().join("a.rs");
        fs::write(&source, "one").unwrap();
        let run = ChatAudit::default().begin(ChatProviderKind::Rig);
        let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
        let tools = Arc::new(Tools {
            workspace: Workspace::open(dir.path()).unwrap(),
            run: run.clone(),
            update: Arc::new(move |event| {
                if let Update::Review(approval) = event {
                    send.send(approval).unwrap();
                }
            }),
            budget: Mutex::new(Budget {
                calls: MAX_CALLS,
                bytes: MAX_TOOL_BYTES,
            }),
        });
        for approved in [false, true] {
            let tools = tools.clone();
            let pending = tokio::spawn(async move {
                tools
                    .call(
                        "edit_file",
                        json!({"path":"a.rs","find":"one","replacement":"two"}),
                    )
                    .await
            });
            let decision = receive.recv().await.unwrap();
            assert!(matches!(decision.proposal, Proposal::Edit { .. }));
            assert_eq!(fs::read_to_string(&source).unwrap(), "one");
            decision.respond(approved);
            let result = pending.await.unwrap();
            assert_eq!(result[if approved { "applied" } else { "declined" }], true);
        }
        assert_eq!(fs::read_to_string(&source).unwrap(), "two");
        assert!(tools.call("run_check", json!({"command":"unlisted"})).await["error"].is_string());
        let pending = tokio::spawn(async move {
            tools
                .call(
                    "edit_file",
                    json!({"path":"a.rs","find":"two","replacement":"late"}),
                )
                .await
        });
        let decision = receive.recv().await.unwrap();
        run.cancel();
        decision.respond(true);
        assert_eq!(pending.await.unwrap()["declined"], true);
        assert_eq!(fs::read_to_string(&source).unwrap(), "two");
    }
}

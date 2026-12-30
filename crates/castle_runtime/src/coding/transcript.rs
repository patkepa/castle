//! Live events and restored history share the same ordered transcript.
//! Completion snapshots replace deltas by item id, including after a retry.
use serde_json::Value;

#[derive(Debug)]
pub struct Item {
    pub id: String,
    pub content: Content,
}

#[derive(Debug)]
pub enum Content {
    Message(String),
    Progress(String),
    Inspection {
        label: String,
        detail: String,
    },
    User(String),
    Activity {
        kind: StepKind,
        label: String,
        detail: String,
        diff: bool,
    },
}

/// What an agent did in one step of a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    Edit,
    Command,
    Explore,
    Web,
    Agent,
    Tool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepStatus {
    Running,
    Done,
    Failed,
    Declined,
    Stopped,
}

/// A step's label, taken apart. Labels read `status · time · name`, and steps
/// without a status of their own start with what they are instead.
#[derive(Debug, PartialEq, Eq)]
pub struct Step<'a> {
    pub kind: StepKind,
    pub status: StepStatus,
    pub name: &'a str,
    pub time: Option<&'a str>,
}

impl Content {
    pub fn step(&self) -> Option<Step<'_>> {
        let (kind, label) = match self {
            Self::Inspection { label, .. } => (StepKind::Explore, label),
            Self::Activity { kind, label, .. } => (*kind, label),
            Self::Message(_) | Self::Progress(_) | Self::User(_) => return None,
        };
        let (first, name) = label.split_once(" · ").unwrap_or(("", label));
        let status = match first {
            "Running" => StepStatus::Running,
            "Failed" => StepStatus::Failed,
            "Declined" => StepStatus::Declined,
            "Stopped" => StepStatus::Stopped,
            _ => StepStatus::Done,
        };
        let timed = name.split_once(" · ").filter(|(time, _)| {
            let seconds = time.strip_suffix('s').map(str::parse::<f64>);
            matches!(kind, StepKind::Command | StepKind::Explore) && matches!(seconds, Some(Ok(_)))
        });
        let (time, name) = timed.map_or((None, name), |(time, name)| (Some(time), name));
        Some(Step {
            kind,
            status,
            name,
            time,
        })
    }
}

const OUTPUT_LIMIT: usize = 32 * 1024;

pub(super) fn trim_output(text: &mut String) {
    if text.len() > OUTPUT_LIMIT {
        text.replace_range(..text.ceil_char_boundary(text.len() - OUTPUT_LIMIT), "…\n");
    }
}

impl Item {
    pub(super) fn read(item: &Value) -> Option<Self> {
        let id = item["id"].as_str()?.to_owned();
        let status = match item["status"].as_str() {
            Some("failed") => "Failed",
            Some("declined") => "Declined",
            Some("completed") => "Done",
            _ => "Running",
        };
        let content = match item["type"].as_str()? {
            "agentMessage" if item["phase"] == "commentary" => {
                Content::Progress(item["text"].as_str()?.into())
            }
            "exitedReviewMode" => Content::Message(item["review"].as_str()?.into()),
            "webSearch" => Content::Activity {
                kind: StepKind::Web,
                label: format!("Search · {}", item["query"].as_str().unwrap_or_default()),
                detail: String::new(),
                diff: false,
            },
            "subAgentActivity" | "collabAgentToolCall" => Content::Activity {
                kind: StepKind::Agent,
                label: format!(
                    "Agent · {}",
                    item["tool"]
                        .as_str()
                        .or_else(|| item["kind"].as_str())
                        .unwrap_or("Working")
                ),
                detail: item["prompt"].as_str().unwrap_or_default().into(),
                diff: false,
            },
            "contextCompaction" => Content::Progress("Context compacted".into()),
            "agentMessage" | "plan" => Content::Message(item["text"].as_str()?.into()),
            "commandExecution" => {
                let cmd = item["command"].as_str()?;
                let actions = item["commandActions"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                // Use the agent's description of a single read. Never infer a
                // filename from shell syntax, and keep the command in detail.
                let read = match actions {
                    [action] if status == "Running" && action["type"] == "read" => action["path"]
                        .as_str()
                        .or_else(|| action["name"].as_str())
                        .filter(|path| !path.is_empty())
                        .map(|path| format!("Read {path}")),
                    _ => None,
                };
                let mut output = item["aggregatedOutput"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                trim_output(&mut output);
                let exit = item["exitCode"]
                    .as_i64()
                    .map(|n| format!("\nExit {n}"))
                    .unwrap_or_default();
                let label = format!(
                    "{status}{} · {}",
                    item["durationMs"]
                        .as_u64()
                        .map(|ms| format!(" · {:.1}s", ms as f64 / 1000.))
                        .unwrap_or_default(),
                    read.as_deref()
                        .unwrap_or_else(|| cmd.lines().next().unwrap_or_default())
                );
                let detail = format!("$ {cmd}\n{output}{exit}");
                if status == "Done"
                    && !actions.is_empty()
                    && actions.iter().all(|a| {
                        matches!(a["type"].as_str(), Some("read" | "listFiles" | "search"))
                    })
                {
                    Content::Inspection { label, detail }
                } else {
                    Content::Activity {
                        kind: if read.is_some() {
                            StepKind::Explore
                        } else {
                            StepKind::Command
                        },
                        label,
                        detail,
                        diff: false,
                    }
                }
            }
            "fileChange" => {
                let changes = item["changes"].as_array()?;
                let paths = changes
                    .iter()
                    .filter_map(|c| c["path"].as_str())
                    .collect::<Vec<_>>();
                Content::Activity {
                    kind: StepKind::Edit,
                    label: format!("{status} · {}", paths.join(", ")),
                    detail: patch(&item["changes"]),
                    diff: true,
                }
            }
            "mcpToolCall" | "dynamicToolCall" => Content::Activity {
                kind: StepKind::Tool,
                label: format!("{status} · {}", item["tool"].as_str()?),
                detail: String::new(),
                diff: false,
            },
            _ => return None,
        };
        Some(Self { id, content })
    }
}

pub(super) fn patch(changes: &Value) -> String {
    changes
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let kind = c["kind"]["type"].as_str().unwrap_or("update");
            let target = c["kind"]["move_path"]
                .as_str()
                .map(|s| format!(" → {s}"))
                .unwrap_or_default();
            Some(format!(
                "{kind} {}{target}\n{}",
                c["path"].as_str()?,
                c["diff"].as_str()?
            ))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Debug, Default)]
pub struct Turn {
    pub id: Option<String>,
    pub plan: Vec<(String, String)>,
    pub duration_ms: Option<u64>,
    pub prompt: String,
    pub items: Vec<Item>,
    pub diff: String,
    pub error: Option<String>,
}

pub(super) const STOPPED: &str = "Stopped";

impl Turn {
    pub fn stopped(&self) -> bool {
        self.error.as_deref() == Some(STOPPED)
    }

    pub fn rebuild_diff(&mut self) {
        if self.diff.is_empty() {
            self.diff = self
                .items
                .iter()
                .filter_map(|i| match &i.content {
                    Content::Activity {
                        label,
                        detail,
                        diff: true,
                        ..
                    } if label.starts_with("Done") => Some(detail.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
        }
    }

    pub fn put(&mut self, item: Item) {
        if let Some(old) = self.items.iter_mut().find(|old| old.id == item.id) {
            *old = item;
        } else {
            self.items.push(item);
        }
    }

    pub fn text(&mut self, id: String, delta: String) {
        if let Some(item) = self.items.iter_mut().find(|item| item.id == id) {
            if let Content::Message(text) | Content::Progress(text) = &mut item.content {
                text.push_str(&delta);
            }
        } else {
            self.items.push(Item {
                id,
                content: Content::Message(delta),
            });
        }
    }

    pub fn output(&mut self, id: &str, delta: &str) {
        if let Some(item) = self.items.iter_mut().find(|item| item.id == id)
            && let Content::Activity {
                detail,
                diff: false,
                ..
            } = &mut item.content
        {
            detail.push_str(delta);
            trim_output(detail);
        }
    }

    pub(super) fn read(turn: &Value) -> Self {
        let mut result = Self {
            id: turn["id"].as_str().map(String::from),
            duration_ms: turn["durationMs"].as_u64(),
            error: outcome(turn),
            ..Self::default()
        };
        for item in turn["items"].as_array().into_iter().flatten() {
            if item["type"] == "userMessage" {
                let text = item["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|part| part["text"].as_str())
                    .collect::<String>();
                let text = super::context::prompt(&text).to_owned();
                if result.prompt.is_empty() {
                    result.prompt = text;
                } else {
                    result.items.push(Item {
                        id: item["id"].as_str().unwrap_or_default().into(),
                        content: Content::User(text),
                    });
                }
            } else if let Some(item) = Item::read(item) {
                result.put(item);
            }
        }
        result.rebuild_diff();
        result
    }
}

pub(super) fn outcome(turn: &Value) -> Option<String> {
    match turn["status"].as_str() {
        Some("completed") => None,
        Some("interrupted") => Some(STOPPED.into()),
        _ => Some(
            turn["error"]["message"]
                .as_str()
                .unwrap_or("Codex did not finish this turn.")
                .into(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn interrupted_history_keeps_commentary_and_a_short_status() {
        let turn = Turn::read(&json!({
            "status": "interrupted",
            "items": [{"type":"agentMessage", "id":"a", "phase":"commentary", "text":"Checking files"}]
        }));
        assert!(turn.stopped());
        assert_eq!(turn.error.as_deref(), Some("Stopped"));
        assert!(
            matches!(&turn.items[0].content, Content::Progress(text) if text == "Checking files")
        );
    }

    fn step(item: Value) -> (StepKind, StepStatus, String, Option<String>) {
        let item = Item::read(&item).unwrap();
        let step = item.content.step().unwrap();
        (
            step.kind,
            step.status,
            step.name.into(),
            step.time.map(String::from),
        )
    }

    #[test]
    fn steps_keep_their_kind_status_name_and_time() {
        let command = |status: &str, actions: Value| {
            json!({
                "id": "1", "type": "commandExecution", "status": status,
                "command": "cargo test · all\nmore", "durationMs": 2140,
                "commandActions": actions,
            })
        };
        let name = "cargo test · all".to_owned();
        assert_eq!(
            step(command(
                "inProgress",
                json!([{"type": "read", "path": "/repo/README.md"}])
            )),
            (
                StepKind::Explore,
                StepStatus::Running,
                "Read /repo/README.md".into(),
                Some("2.1s".into())
            )
        );
        assert_eq!(
            step(command("failed", json!([]))),
            (
                StepKind::Command,
                StepStatus::Failed,
                name.clone(),
                Some("2.1s".into())
            )
        );
        assert_eq!(
            step(command("completed", json!([{"type": "read"}]))),
            (
                StepKind::Explore,
                StepStatus::Done,
                name,
                Some("2.1s".into())
            )
        );
        let edit = json!({
            "id": "2", "type": "fileChange", "status": "inProgress",
            "changes": [{"path": "a.rs", "diff": ""}, {"path": "b.rs", "diff": ""}],
        });
        assert_eq!(
            step(edit),
            (
                StepKind::Edit,
                StepStatus::Running,
                "a.rs, b.rs".into(),
                None
            )
        );
        let search = json!({"id": "3", "type": "webSearch", "query": "gpui · lists"});
        assert_eq!(
            step(search),
            (StepKind::Web, StepStatus::Done, "gpui · lists".into(), None)
        );
        assert_eq!(Content::Message("Done · x".into()).step(), None);
    }
}

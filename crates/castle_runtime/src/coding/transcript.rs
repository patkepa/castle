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
    Activity {
        label: String,
        detail: String,
        diff: bool,
    },
}

const OUTPUT_LIMIT: usize = 32 * 1024;

fn trim_output(text: &mut String) {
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
            "agentMessage" | "plan" => Content::Message(item["text"].as_str()?.into()),
            "commandExecution" => {
                let cmd = item["command"].as_str()?;
                let mut output = item["aggregatedOutput"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                trim_output(&mut output);
                let exit = item["exitCode"]
                    .as_i64()
                    .map(|n| format!("\nExit {n}"))
                    .unwrap_or_default();
                Content::Activity {
                    label: format!("{status} · {}", cmd.lines().next().unwrap_or_default()),
                    detail: format!("$ {cmd}\n{output}{exit}"),
                    diff: false,
                }
            }
            "fileChange" => {
                let changes = item["changes"].as_array()?;
                let paths = changes
                    .iter()
                    .filter_map(|c| c["path"].as_str())
                    .collect::<Vec<_>>();
                Content::Activity {
                    label: format!("{status} · {}", paths.join(", ")),
                    detail: patch(&item["changes"]),
                    diff: true,
                }
            }
            "mcpToolCall" | "dynamicToolCall" => Content::Activity {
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
    pub prompt: String,
    pub items: Vec<Item>,
    pub diff: String,
    pub error: Option<String>,
}

impl Turn {
    pub fn put(&mut self, item: Item) {
        if let Some(old) = self.items.iter_mut().find(|old| old.id == item.id) {
            *old = item;
        } else {
            self.items.push(item);
        }
    }

    pub fn text(&mut self, id: String, delta: String) {
        if let Some(item) = self.items.iter_mut().find(|item| item.id == id) {
            if let Content::Message(text) = &mut item.content {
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
            error: outcome(turn),
            ..Self::default()
        };
        for item in turn["items"].as_array().into_iter().flatten() {
            if item["type"] == "userMessage" {
                for part in item["content"].as_array().into_iter().flatten() {
                    if let Some(text) = part["text"].as_str() {
                        result.prompt.push_str(text);
                    }
                }
            } else if let Some(item) = Item::read(item) {
                result.put(item);
            }
        }
        result
    }
}

pub(super) fn outcome(turn: &Value) -> Option<String> {
    match turn["status"].as_str() {
        Some("completed") => None,
        Some("interrupted") => Some("Stopped. Applied changes remain in the folder.".into()),
        _ => Some(
            turn["error"]["message"]
                .as_str()
                .unwrap_or("Codex did not finish this turn.")
                .into(),
        ),
    }
}

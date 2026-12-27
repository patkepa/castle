//! Reads a stored conversation back into turns. The CLI has no request for
//! this and its file format is undocumented, so anything unknown is skipped.
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    fs::File,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};

use anyhow::Result;
use chrono::DateTime;
use serde_json::Value;

use super::items::{self, Outcome, Plan};
use crate::coding::{Content, Item, Turn};

#[derive(Debug, Default)]
pub(super) struct Conversation {
    pub turns: Vec<Turn>,
    pub model: String,
}

#[derive(serde::Deserialize)]
struct Kind<'a> {
    #[serde(borrow, rename = "type")]
    kind: Cow<'a, str>,
}

fn find(projects: &Path, id: &str) -> Option<PathBuf> {
    // Saved IDs become file names, so accept nothing but a UUID.
    uuid::Uuid::parse_str(id).ok()?;
    let name = format!("{id}.jsonl");
    std::fs::read_dir(projects)
        .ok()?
        .flatten()
        .map(|folder| folder.path().join(&name))
        .find(|path| path.is_file())
}

/// `None` means the CLI has no such conversation, for example because its
/// own cleanup removed it.
pub(super) fn read(projects: &Path, id: &str, root: &Path) -> Result<Option<Conversation>> {
    let Some(path) = find(projects, id) else {
        return Ok(None);
    };
    let mut reader = Reader {
        root,
        conversation: Conversation::default(),
        tools: HashMap::new(),
        plan: Plan::default(),
        started: None,
    };
    let mut seen = HashSet::new();
    for line in BufReader::new(File::open(path)?).split(b'\n') {
        let line = line?;
        // Most of the file is the CLI's own bookkeeping. Skip it unparsed.
        let Ok(kind) = serde_json::from_slice::<Kind>(&line) else {
            continue;
        };
        if !matches!(&*kind.kind, "user" | "assistant" | "system" | "attachment") {
            continue;
        }
        let Ok(entry) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let repeated = entry["uuid"]
            .as_str()
            .is_some_and(|uuid| !seen.insert(uuid.to_owned()));
        if !repeated && entry["isSidechain"] != true {
            reader.entry(&entry);
        }
    }
    Ok(Some(reader.finish()))
}

struct Reader<'a> {
    root: &'a Path,
    conversation: Conversation,
    tools: HashMap<String, (String, Value)>,
    plan: Plan,
    started: Option<i64>,
}

fn text(content: &Value) -> String {
    match content.as_str() {
        Some(text) => text.to_owned(),
        None => content
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

fn tag<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(&format!("<{name}>"))?;
    Some(rest.split_once(&format!("</{name}>"))?.0.trim())
}

/// What the person typed, or nothing for text the CLI added itself.
fn prompt(text: &str) -> Option<String> {
    let text = crate::coding::context::prompt(text);
    let start = text.trim_start();
    if start.starts_with("<command-") {
        let command = tag(start, "command-name")?;
        let arguments = tag(start, "command-args").unwrap_or_default();
        return (command != "/compact")
            .then(|| format!("{command} {arguments}").trim_end().to_owned());
    }
    let internal = [
        "<local-command",
        "<task-notification",
        "<system-reminder",
        "<bash-",
    ];
    (!start.is_empty() && !internal.iter().any(|tag| start.starts_with(tag)))
        .then(|| text.to_owned())
}

impl Reader<'_> {
    fn entry(&mut self, entry: &Value) {
        match entry["type"].as_str() {
            Some("user") => self.user(entry),
            Some("assistant") => self.assistant(entry),
            Some("system") if entry["subtype"] == "compact_boundary" => {
                self.put(entry, Content::Progress("Context compacted".into()));
            }
            Some("attachment") => {
                let queued = &entry["attachment"];
                if queued["type"] == "queued_command"
                    && queued["commandMode"] == "prompt"
                    && let Some(text) = prompt(&text(&queued["prompt"]))
                {
                    self.put(entry, Content::User(text));
                }
            }
            _ => {}
        }
    }

    fn put(&mut self, entry: &Value, content: Content) {
        if let (Some(turn), Some(id)) = (self.conversation.turns.last_mut(), entry["uuid"].as_str())
        {
            turn.put(Item {
                id: id.into(),
                content,
            });
        }
    }

    /// Marks an entry as the latest in its turn, where a fork would start.
    fn reached(&mut self, entry: &Value) {
        let Some(turn) = self.conversation.turns.last_mut() else {
            return;
        };
        if let Some(uuid) = entry["uuid"].as_str() {
            turn.id = Some(uuid.into());
        }
        if let (Some(start), Some(now)) = (self.started, time(entry)) {
            turn.duration_ms = u64::try_from(now - start).ok();
        }
    }

    fn user(&mut self, entry: &Value) {
        let content = &entry["message"]["content"];
        let mut answered = false;
        for block in content.as_array().into_iter().flatten() {
            let Some(id) = block["tool_use_id"].as_str() else {
                continue;
            };
            answered = true;
            let Some((name, input)) = self.tools.remove(id) else {
                continue;
            };
            let result = &entry["toolUseResult"];
            let Some(turn) = self.conversation.turns.last_mut() else {
                continue;
            };
            if block["is_error"] != true
                && let Some(steps) = self.plan.apply(&name, &input, result)
            {
                turn.plan = steps;
            }
            let outcome = Outcome::Finished(block, result);
            if let Some(content) = items::tool(&name, &input, &outcome, self.root) {
                turn.put(Item {
                    id: id.into(),
                    content,
                });
            }
        }
        if answered {
            return self.reached(entry);
        }
        if ["isMeta", "isCompactSummary", "isVisibleInTranscriptOnly"]
            .iter()
            .any(|flag| entry[flag] == true)
        {
            return;
        }
        let text = text(content);
        if text.starts_with("[Request interrupted by user") {
            if let Some(turn) = self.conversation.turns.last_mut() {
                turn.error = Some(super::session::STOPPED.into());
            }
            self.reached(entry);
        } else if let Some(prompt) = prompt(&text) {
            let plan = self.plan.next_turn().unwrap_or_default();
            self.conversation.turns.push(Turn {
                prompt,
                plan,
                ..Default::default()
            });
            self.started = time(entry);
        }
    }

    fn assistant(&mut self, entry: &Value) {
        let message = &entry["message"];
        let Some(turn) = self.conversation.turns.last_mut() else {
            return;
        };
        if entry["isApiErrorMessage"] == true {
            turn.error = Some(text(&message["content"]));
            return self.reached(entry);
        }
        if let Some(model) = message["model"].as_str().filter(|m| !m.starts_with('<')) {
            self.conversation.model = model.into();
        }
        let uuid = entry["uuid"].as_str().unwrap_or_default();
        for (i, part) in message["content"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            if let Some(text) = part["text"].as_str() {
                turn.put(Item {
                    id: format!("{uuid}-{i}"),
                    content: Content::Message(text.into()),
                });
            } else if part["type"] == "tool_use"
                && let (Some(id), Some(name)) = (part["id"].as_str(), part["name"].as_str())
            {
                let input = &part["input"];
                self.tools.insert(id.into(), (name.into(), input.clone()));
                if let Some(content) = items::tool(name, input, &Outcome::Running, self.root) {
                    turn.put(Item {
                        id: id.into(),
                        content,
                    });
                }
            }
        }
        self.reached(entry);
    }

    fn finish(mut self) -> Conversation {
        for turn in &mut self.conversation.turns {
            for item in &mut turn.items {
                // No result was stored, so the call can't still be running.
                if let Content::Activity { label, .. } = &mut item.content
                    && let Some(rest) = label.strip_prefix("Running")
                {
                    *label = format!("Stopped{rest}");
                }
            }
            turn.rebuild_diff();
        }
        self.conversation
    }
}

fn time(entry: &Value) -> Option<i64> {
    let time = DateTime::parse_from_rfc3339(entry["timestamp"].as_str()?).ok()?;
    Some(time.timestamp_millis())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ID: &str = "61fa6b97-ca45-4adf-a68b-453a4b792c24";

    fn stored(entries: &[Value]) -> Conversation {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("-project");
        std::fs::create_dir(&folder).unwrap();
        let mut lines: String = entries.iter().map(|e| format!("{e}\n")).collect();
        lines.insert_str(0, "not json\n{\"type\":\"new-kind\",\"data\":[1]}\n[]\n\n");
        std::fs::write(folder.join(format!("{ID}.jsonl")), lines).unwrap();
        read(temp.path(), ID, Path::new("/project"))
            .unwrap()
            .unwrap()
    }

    fn user(uuid: &str, text: &str) -> Value {
        json!({"type":"user","uuid":uuid,"timestamp":"2026-12-25T01:00:00.000Z",
            "message":{"role":"user","content":[{"type":"text","text":text}]}})
    }

    fn assistant(uuid: &str, part: Value) -> Value {
        json!({"type":"assistant","uuid":uuid,"timestamp":"2026-12-25T01:00:02.500Z",
            "message":{"model":"claude-haiku-5-5","content":[part]}})
    }

    #[test]
    fn restores_turns_with_tools_corrections_and_results() {
        let conversation = stored(&[
            user("u1", "Fix the bug"),
            assistant("a0", json!({"type":"thinking","thinking":""})),
            assistant(
                "a1",
                json!({"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}),
            ),
            json!({"type":"user","uuid":"r1","toolUseResult":{"stdout":"lib.rs"},
                "message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"lib.rs"}]}}),
            json!({"type":"attachment","uuid":"q1","attachment":{"type":"queued_command",
                "commandMode":"prompt","prompt":[{"type":"text","text":"Add a test"}]}}),
            assistant("a2", json!({"type":"text","text":"Fixed."})),
            user("u2", "Thanks"),
            assistant(
                "a3",
                json!({"type":"tool_use","id":"t2","name":"Bash","input":{"command":"sleep 20"}}),
            ),
            user("u3", "[Request interrupted by user for tool use]"),
        ]);
        assert_eq!(conversation.model, "claude-haiku-5-5");
        let [first, second] = conversation.turns.as_slice() else {
            panic!("{:?}", conversation.turns)
        };
        assert_eq!(first.prompt, "Fix the bug");
        assert_eq!(first.id.as_deref(), Some("a2"));
        assert_eq!(first.duration_ms, Some(2500));
        assert!(matches!(
            first.items.iter().map(|i| &i.content).collect::<Vec<_>>().as_slice(),
            [Content::Activity { label, .. }, Content::User(steer), Content::Message(text)]
                if label == "Done · ls" && steer == "Add a test" && text == "Fixed."
        ));
        assert!(second.error.as_ref().unwrap().starts_with("Stopped"));
        assert!(
            matches!(&second.items[0].content, Content::Activity { label, .. } if label == "Stopped · sleep 20")
        );
    }

    #[test]
    fn hides_text_the_cli_added_and_keeps_typed_commands() {
        let hidden = |flag: &str| {
            let mut entry = user(flag, "Hidden");
            entry[flag] = json!(true);
            entry
        };
        let conversation = stored(&[
            user("u1", "Start"),
            user("u1", "Start"),
            hidden("isMeta"),
            hidden("isCompactSummary"),
            hidden("isSidechain"),
            user(
                "c1",
                "<command-name>/compact</command-name>\n<command-args></command-args>",
            ),
            user(
                "c2",
                "<local-command-stdout>Compacted </local-command-stdout>",
            ),
            user(
                "c3",
                "<command-message>review</command-message>\n<command-name>/review</command-name>\n<command-args>tests</command-args>",
            ),
        ]);
        let prompts: Vec<_> = conversation
            .turns
            .iter()
            .map(|t| t.prompt.as_str())
            .collect();
        assert_eq!(prompts, ["Start", "/review tests"]);
    }

    #[test]
    fn reports_a_missing_conversation_and_never_follows_a_path() {
        let temp = tempfile::tempdir().unwrap();
        let root = Path::new("/project");
        assert!(read(temp.path(), ID, root).unwrap().is_none());
        assert!(read(&temp.path().join("none"), ID, root).unwrap().is_none());
        std::fs::create_dir(temp.path().join("a")).unwrap();
        std::fs::write(temp.path().join("secret.jsonl"), "{}").unwrap();
        assert!(read(temp.path(), "../secret", root).unwrap().is_none());
    }
}

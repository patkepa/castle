//! Ephemeral, device-authorized remote control. These messages never enter a
//! project's change log. Only the host knows paths, CLI handles and accounts.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Watch {
        thread: Option<String>,
        after: Option<u64>,
        changes: bool,
    },
    Act {
        /// Single-use capability from the last view, rotated on acceptance.
        ticket: String,
        action: Action,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Chat {
        thread: String,
        turn: String,
        command: ChatAction,
    },
    Start {
        agent: String,
        prompt: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        choice: Option<Choice>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        records: Vec<Record>,
    },
    Send {
        thread: String,
        turn: String,
        prompt: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        choice: Option<Choice>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        records: Vec<Record>,
    },
    Stop {
        thread: String,
        turn: String,
    },
    Decide {
        thread: String,
        turn: String,
        request: u64,
        allow: bool,
    },
    Answer {
        thread: String,
        turn: String,
        request: u64,
        index: usize,
        text: String,
    },
}

/// Sent only to hosts advertising a catalog. All mutations still require
/// the grant's current ticket and the selected thread's current turn.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum ChatAction {
    Queue {
        prompt: String,
        choice: Option<Choice>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        records: Vec<Record>,
    },
    Steer {
        prompt: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        records: Vec<Record>,
    },
    Remove {
        id: String,
    },
    Resume {
        first: String,
    },
    Rename {
        name: String,
    },
    Pin {
        pinned: bool,
    },
    Archive,
    Compact,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub model: String,
    pub effort: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Model {
    pub id: String,
    pub efforts: Vec<String>,
    pub default_effort: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Catalog {
    pub agent: String,
    pub models: Vec<Model>,
    pub default: Option<Choice>,
    pub remaining: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Access {
    View,
    Control,
    Approve,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Reply {
    Unavailable,
    NoAccess,
    Unchanged,
    Snapshot(Box<Snapshot>),
    Accepted { thread: String },
    Rejected(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub revision: u64,
    pub grant: String,
    pub ticket: String,
    /// A lost acknowledgement can be reconciled without resubmitting.
    pub accepted: Option<(String, String)>,
    pub access: Access,
    pub folder: String,
    pub agents: Vec<String>,
    /// Absent on the original V1 host. Old clients ignore this extension.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog: Option<Vec<Catalog>>,
    #[serde(default)]
    pub accepts_context: bool,
    pub threads: Vec<Summary>,
    pub selected: Option<Conversation>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Summary {
    pub id: String,
    pub title: String,
    pub agent: String,
    pub status: String,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub unread: bool,
    #[serde(default)]
    pub activity: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Conversation {
    pub id: String,
    pub turn: String,
    pub can_send: bool,
    pub can_stop: bool,
    pub messages: Vec<Line>,
    pub truncated: bool,
    pub has_changes: bool,
    pub diff: String,
    pub pending: Option<Pending>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<Chat>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Chat {
    /// One entry per legacy line. The text is sent only once.
    pub lines: Vec<LineInfo>,
    pub elapsed_ms: Option<u64>,
    pub choice: Option<Choice>,
    pub can_manage: bool,
    pub can_steer: bool,
    pub can_queue: bool,
    pub queue: Vec<Queued>,
    pub paused: bool,
    pub can_resume: bool,
    pub approval_diff: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Queued {
    pub id: String,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<Record>,
    pub choice: Option<Choice>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum LineInfo {
    Prompt {
        plan: Vec<(String, String)>,
        duration_ms: Option<u64>,
    },
    Text,
    Progress,
    Step {
        kind: StepKind,
        detail: String,
        diff: bool,
    },
    Stopped,
    Notice,
}

/// What an agent did in one step of a turn.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum StepKind {
    Edit,
    Command,
    Explore,
    Web,
    Agent,
    Tool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Line {
    User(String),
    Agent(String),
    Step(String),
    Error(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Pending {
    Approval {
        request: u64,
        title: String,
        detail: String,
    },
    Question {
        request: u64,
        index: usize,
        text: String,
        options: Vec<(String, String)>,
    },
    OnMac,
}

/// Explicit, text-only reference material. Paths, local identifiers, images
/// and access to the sending device's library are never part of a request.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub kind: ContextKind,
    pub title: String,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContextKind {
    Task,
    Canvas,
    Note,
    Event,
    Person,
}

impl Record {
    pub const MAX_BYTES: usize = 32_000;

    pub fn validate(records: &[Self]) -> Result<(), &'static str> {
        if records.len() > 8 {
            return Err("Attach up to eight Castle items per message.");
        }
        let mut total = 0;
        for record in records {
            if record.title.trim().is_empty()
                || record.title.len() > 512
                || record.title.contains('\0')
                || record.text.contains('\0')
                || record.text.len() > Self::MAX_BYTES
            {
                return Err(
                    "Choose an item with a title up to 512 bytes and text up to 32,000 bytes.",
                );
            }
            total += record.title.len() + record.text.len();
            if total > 64 * 1024 {
                return Err("Keep the attached Castle items under 64 KB in total.");
            }
        }
        Ok(())
    }
}

pub const MAX_REQUEST: usize = 256 * 1024;
pub const MAX_PROMPT: usize = 32 * 1024;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn original_snapshots_keep_the_plain_transcript_and_disable_new_commands() {
        let reply = json!({"Snapshot":{
            "revision":1, "grant":"one", "ticket":"old", "access":"Control",
            "folder":"Example", "agents":["Codex"],
            "threads":[{"id":"t","title":"Review","agent":"Codex","status":"Ready"}],
            "selected":{"id":"t","turn":"u","can_send":true,"can_stop":false,
                        "messages":[{"User":"Hello"},{"Agent":"Hi"}],
                        "truncated":false,"has_changes":false,"diff":""}
        }});
        let Reply::Snapshot(view) = serde_json::from_value(reply).unwrap() else {
            panic!()
        };
        assert!(view.catalog.is_none() && !view.accepts_context);
        assert!(!view.threads[0].pinned);
        let thread = view.selected.unwrap();
        assert!(thread.chat.is_none() && thread.can_send);
        assert!(matches!(&thread.messages[1], Line::Agent(text) if text == "Hi"));
    }

    #[test]
    fn basic_sends_still_use_the_original_wire_format() {
        for value in [
            json!({"kind":"send","thread":"chat","turn":"turn","prompt":"Hi"}),
            json!({"kind":"start","agent":"Codex","prompt":"Hi"}),
        ] {
            let command: Action = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(serde_json::to_value(command).unwrap(), value);
        }
    }

    #[test]
    fn attachments_are_bounded_text_and_never_file_handles() {
        let record = Record {
            kind: ContextKind::Task,
            title: "Test".into(),
            text: "a".repeat(Record::MAX_BYTES),
        };
        assert!(Record::validate(&[record.clone(), record.clone()]).is_ok());
        assert!(Record::validate(&[record.clone(), record.clone(), record.clone()]).is_err());
        assert!(
            Record::validate(&[Record {
                text: "bad\0".into(),
                ..record.clone()
            }])
            .is_err()
        );
        assert!(
            Record::validate(&[Record {
                text: "x".repeat(Record::MAX_BYTES + 1),
                ..record.clone()
            }])
            .is_err()
        );
        let mut action =
            json!({"kind":"send","thread":"chat","turn":"turn","prompt":"Hi","records":[record]});
        assert!(serde_json::from_value::<Action>(action.clone()).is_ok());
        for key in ["path", "id", "png", "permissions"] {
            action["records"][0][key] = json!("hidden");
            assert!(serde_json::from_value::<Action>(action.clone()).is_err());
            action["records"][0].as_object_mut().unwrap().remove(key);
        }
    }

    #[test]
    fn remote_choices_accept_only_model_and_effort() {
        let command = Request::Act {
            ticket: "one".into(),
            action: Action::Chat {
                thread: "thread".into(),
                turn: "turn".into(),
                command: ChatAction::Queue {
                    prompt: "Follow up".into(),
                    records: vec![],
                    choice: Some(Choice {
                        model: "test".into(),
                        effort: Some("high".into()),
                    }),
                },
            },
        };
        let mut value = serde_json::to_value(command).unwrap();
        assert!(serde_json::from_value::<Request>(value.clone()).is_ok());
        value["action"]["command"]["choice"]["permissions"] = json!("FullAccess");
        assert!(serde_json::from_value::<Request>(value).is_err());
    }
}

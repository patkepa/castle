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
    Start {
        agent: String,
        prompt: String,
    },
    Send {
        thread: String,
        turn: String,
        prompt: String,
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
    pub threads: Vec<Summary>,
    pub selected: Option<Conversation>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Summary {
    pub id: String,
    pub title: String,
    pub agent: String,
    pub status: String,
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

pub const MAX_PROMPT: usize = 32 * 1024;

//! Ephemeral project presence. A view is a complete replacement so slow
//! connections can skip intermediate pointer samples without losing a stroke.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LiveView {
    Canvas {
        path: String,
        cursor: Option<(f64, f64)>,
        /// Bounded previews in board coordinates. Never written to the file.
        ink: Vec<serde_json::Value>,
    },
    Note {
        id: String,
        caret: Option<NoteCaret>,
    },
    Library,
    Tasks,
    Calendar,
    Sheets,
    People,
    Project,
}

/// Block IDs belong to one editor. Use document order and a UTF-8 byte
/// offset within the text leaf so different widths and zooms work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoteCaret {
    pub block: usize,
    pub cell: Option<(usize, usize)>,
    pub offset: usize,
    pub upstream: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LivePeer {
    pub id: String,
    pub label: String,
    /// Hardware type for a named device. Older hosts only send a label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    pub view: LiveView,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PresencePage {
    pub version: u64,
    pub peers: Vec<LivePeer>,
}

impl LiveView {
    pub fn valid(&self) -> bool {
        let name = |s: &str| !s.is_empty() && s.len() <= 4096 && !s.contains(char::is_control);
        match self {
            Self::Canvas { path, cursor, ink } => {
                name(path)
                    && cursor.is_none_or(|(x, y)| x.abs() <= 9.01e15 && y.abs() <= 9.01e15)
                    && ink.len() <= 8
                    && ink.iter().all(serde_json::Value::is_object)
                    && serde_json::to_vec(ink).is_ok_and(|bytes| bytes.len() <= 32 * 1024)
            }
            Self::Note { id, .. } => name(id),
            _ => true,
        }
    }
}

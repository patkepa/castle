//! Ephemeral project presence. A view is a complete replacement so slow
//! connections can skip intermediate pointer samples without losing a stroke.
use serde::{Deserialize, Serialize};
use std::sync::Arc;

mod ink;
pub use ink::{InkKind, LiveStroke};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LiveView {
    Canvas {
        path: String,
        cursor: Option<(f64, f64)>,
        /// Bounded previews in board coordinates. Never written to the file.
        ink: Vec<Arc<LiveStroke>>,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PresencePage {
    pub version: u64,
    pub peers: Vec<LivePeer>,
}

impl PresencePage {
    pub const MAX_PEERS: usize = 32;
}

impl LivePeer {
    pub fn valid_identity(&self) -> bool {
        !self.id.is_empty()
            && self.id.len() <= 256
            && self.label.len() <= 256
            && self
                .device
                .as_ref()
                .is_none_or(|name| name.len() <= 64 && !name.contains(char::is_control))
    }
}

impl LiveView {
    pub fn valid(&self) -> bool {
        let name = |s: &str| !s.is_empty() && s.len() <= 4096 && !s.contains(char::is_control);
        match self {
            Self::Canvas { path, cursor, ink } => {
                name(path)
                    && cursor.is_none_or(|(x, y)| x.abs() <= 9.01e15 && y.abs() <= 9.01e15)
                    && ink.len() <= LiveStroke::MAX_STROKES
                    && ink.iter().enumerate().all(|(i, stroke)| {
                        stroke.valid() && !ink[..i].iter().any(|other| other.id == stroke.id)
                    })
                    && LiveStroke::fits(ink)
            }
            Self::Note { id, .. } => name(id),
            _ => true,
        }
    }
}

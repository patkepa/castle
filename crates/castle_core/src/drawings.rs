//! Ink over calendar days and notes. It is kept beside the library's files in
//! files of its own, so drawing never changes a note.

use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Write},
    path::Path,
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// The hyphen keeps this from ever being the name of a collection.
pub(crate) const FOLDER: &str = "castle-drawings";
const MAXIMUM_BYTES: u64 = 8 * 1024 * 1024;

/// What a set of strokes is drawn on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DrawingPage {
    /// The days of one month, as `2026-12`.
    Calendar(String),
    /// A note, by its ID.
    Note(String),
}

/// The strokes of one page. Castle leaves what it cannot read as it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DrawingFile {
    /// Which note this is for, as the file's name does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    pub strokes: Vec<Value>,
    #[serde(flatten)]
    extensions: BTreeMap<String, Value>,
}

/// Strokes to add or replace, and the IDs of strokes to remove.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawingChange {
    pub put: Vec<Value>,
    pub remove: Vec<String>,
}

impl DrawingChange {
    pub fn is_empty(&self) -> bool {
        self.put.is_empty() && self.remove.is_empty()
    }
}

fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

fn id(stroke: &Value) -> Option<&str> {
    stroke["id"].as_str().filter(|id| !id.is_empty())
}

pub(crate) fn note_file(note_id: &str) -> String {
    format!("{FOLDER}/notes/{}.json", digest(note_id))
}

/// Where the ink of what went to Trash waits for it to be restored.
pub(crate) fn trash_folder(trash_id: &str) -> String {
    format!("{FOLDER}/trash/{}", digest(trash_id))
}

impl DrawingPage {
    pub(crate) fn file(&self) -> Result<String> {
        match self {
            Self::Calendar(month) => {
                ensure!(
                    chrono::NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d")
                        .is_ok_and(|first| first.format("%Y-%m").to_string() == *month),
                    "Castle rejected an invalid month."
                );
                Ok(format!("{FOLDER}/calendar/{month}.json"))
            }
            Self::Note(note_id) => Ok(note_file(note_id)),
        }
    }

    pub(crate) fn empty(&self) -> DrawingFile {
        DrawingFile {
            note: match self {
                Self::Calendar(_) => None,
                Self::Note(note_id) => Some(note_id.clone()),
            },
            ..Default::default()
        }
    }
}

impl DrawingFile {
    pub(crate) fn apply(&mut self, change: DrawingChange) -> Result<()> {
        ensure!(
            change.put.iter().all(|stroke| id(stroke).is_some()),
            "Castle rejected a drawing without an ID."
        );
        self.strokes
            .retain(|stroke| !id(stroke).is_some_and(|id| change.remove.iter().any(|r| r == id)));
        for stroke in change.put {
            let same = self.strokes.iter_mut().find(|old| id(old) == id(&stroke));
            match same {
                Some(old) => *old = stroke,
                None => self.strokes.push(stroke),
            }
        }
        Ok(())
    }

    pub(crate) fn serialize(&self) -> Result<String> {
        let source = format!("{}\n", serde_json::to_string_pretty(self)?);
        ensure!(
            source.len() as u64 <= MAXIMUM_BYTES,
            "This page holds too many drawings."
        );
        Ok(source)
    }
}

/// The text of a drawing file, or `None` if there is none.
pub(crate) fn read(path: &Path) -> Result<Option<String>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("Could not open the drawings."),
    };
    let mut source = String::new();
    file.take(MAXIMUM_BYTES + 1)
        .read_to_string(&mut source)
        .context("Could not read the drawings.")?;
    ensure!(
        source.len() as u64 <= MAXIMUM_BYTES,
        "This page holds too many drawings."
    );
    Ok(Some(source))
}

pub(crate) fn parse(source: &str) -> Result<DrawingFile> {
    serde_json::from_str(source)
        .context("These drawings are damaged. Castle left them as they are.")
}

/// Writes a file that must not be there yet.
pub(crate) fn create(path: &Path, source: &str) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().context("Invalid drawing path")?)?;
    file.write_all(source.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)
        .map_err(|error| error.error)
        .context("Could not save the drawings.")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn stroke(id: &str, points: &str) -> Value {
        json!({"id": id, "kind": "pen", "version": 1, "points": points})
    }

    #[test]
    fn drawings_put_replace_and_remove_strokes_by_id() {
        let mut file = DrawingPage::Calendar("2026-12".into()).empty();
        file.apply(DrawingChange {
            put: vec![stroke("a", "0,0"), stroke("b", "1,1"), stroke("c", "2,2")],
            remove: vec![],
        })
        .unwrap();
        file.apply(DrawingChange {
            put: vec![stroke("b", "5,5"), stroke("d", "3,3")],
            remove: vec!["a".into(), "missing".into()],
        })
        .unwrap();
        assert_eq!(
            file.strokes,
            [stroke("b", "5,5"), stroke("c", "2,2"), stroke("d", "3,3")]
        );
        let nameless = DrawingChange {
            put: vec![json!({"kind": "pen"})],
            remove: vec![],
        };
        assert!(file.apply(nameless).is_err());
        assert_eq!(file.strokes.len(), 3);
    }

    #[test]
    fn strokes_from_a_newer_castle_survive_an_edit() {
        let newer = json!({"id": "x", "kind": "stencil", "version": 9, "shape": [1, 2]});
        let source = json!({"paper": "dotted", "strokes": [newer]}).to_string();
        let mut file = parse(&source).unwrap();
        file.apply(DrawingChange {
            put: vec![stroke("a", "0,0")],
            remove: vec![],
        })
        .unwrap();
        let saved: Value = serde_json::from_str(&file.serialize().unwrap()).unwrap();
        assert_eq!(saved["paper"], "dotted");
        assert_eq!(saved["strokes"], json!([newer, stroke("a", "0,0")]));
    }

    #[test]
    fn a_page_is_a_real_month_or_any_note() {
        for month in ["2026-13", "2026-1", "../2026-12", ""] {
            assert!(
                DrawingPage::Calendar(month.into()).file().is_err(),
                "{month}"
            );
        }
        let page = |id: &str| DrawingPage::Note(id.into()).file().unwrap();
        assert!(page("../../notes/a").starts_with("castle-drawings/notes/"));
        assert!(!page("../../notes/a").contains(".."));
        assert_ne!(page("notes/a"), page("notes/A"));
    }
}

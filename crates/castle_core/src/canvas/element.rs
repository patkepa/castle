//! Optional Castle content on a standard text node. The base JSON Canvas
//! parser always retains the original value, even on unsupported clients.
use super::{CanvasNode, CanvasNodeKind};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

const KEY: &str = "castleElement";

#[derive(Clone, Copy, Debug)]
pub struct CanvasElement<'a> {
    pub kind: &'a str,
    pub version: u32,
    pub data: &'a Value,
}

impl CanvasNode {
    pub fn has_element(&self) -> bool {
        self.kind == CanvasNodeKind::Text && self.properties.contains_key(KEY)
    }

    /// Missing, malformed and unsupported content must remain distinguishable.
    pub fn element(&self) -> Result<Option<CanvasElement<'_>>> {
        if !self.has_element() {
            return Ok(None);
        }
        let raw = &self.properties[KEY];
        let kind = raw["kind"]
            .as_str()
            .filter(|k| {
                k.len() <= 128
                    && k.contains('.')
                    && k.split('.').all(|segment| {
                        !segment.is_empty()
                            && segment
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                    })
            })
            .context("Invalid element kind")?;
        let version = raw["version"]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .filter(|v| *v > 0)
            .context("Invalid element version")?;
        ensure!(raw["data"].is_object(), "Invalid element data");
        Ok(Some(CanvasElement {
            kind,
            version,
            data: &raw["data"],
        }))
    }

    pub fn attach_element(&mut self, kind: &str, version: u32, data: Value) -> Result<()> {
        ensure!(
            self.kind == CanvasNodeKind::Text && self.text("text").is_some() && !self.has_element(),
            "Choose a plain text node with a caption"
        );
        self.properties.insert(
            KEY.into(),
            json!({"kind":kind,"version":version,"data":data}),
        );
        if let Err(error) = self.element() {
            self.properties.remove(KEY);
            return Err(error);
        }
        Ok(())
    }

    /// Patch a copy and retain unknown metadata. A failed edit or an edit
    /// from a different definition must never partially mutate the document.
    pub fn edit_element(
        &mut self,
        kind: &str,
        version: u32,
        edit: impl FnOnce(&mut Value) -> Result<()>,
    ) -> Result<()> {
        let current = self.element()?.context("Missing element")?;
        ensure!(
            current.kind == kind && current.version == version,
            "Unsupported element version"
        );
        let mut candidate = current.data.clone();
        edit(&mut candidate)?;
        ensure!(candidate.is_object(), "Expected an element data object");
        self.properties.get_mut(KEY).unwrap()["data"] = candidate;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CanvasDocument, CanvasLibrary, JsonCanvas};

    fn sample() -> JsonCanvas {
        JsonCanvas::parse(r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":200,"height":120,"text":"Visits","castleElement":{"kind":"castle.map","version":1,"extra":42,"data":{"pins":[{"id":"p","extra":3}]}}}]}"#).unwrap()
    }

    #[test]
    fn editing_preserves_unknown_fields_and_rejects_partial_or_stale_writes() {
        let mut board = sample();
        let card = &mut board.nodes[0];
        let original = card.clone();
        assert!(card.edit_element("castle.map", 2, |_| Ok(())).is_err());
        assert!(
            card.edit_element("castle.map", 1, |data| {
                *data = Value::Null;
                Ok(())
            })
            .is_err()
        );
        assert_eq!(*card, original);
        card.edit_element("castle.map", 1, |data| {
            data["pins"][0]["label"] = json!("Park");
            Ok(())
        })
        .unwrap();
        assert_eq!(card.properties[KEY]["extra"], 42);
        assert_eq!(card.element().unwrap().unwrap().data["pins"][0]["extra"], 3);
        assert_eq!(
            JsonCanvas::parse(&board.serialize().unwrap()).unwrap(),
            board
        );
    }

    #[test]
    fn unsupported_elements_survive_managed_saves_and_standalone_exports() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let library = CanvasLibrary::new(&root);
        let mut file = library.create("Visits").unwrap();
        for raw in [
            json!({"kind":"else.test","version":77,"data":{"value":true}}),
            json!(false),
        ] {
            let mut board = sample();
            board.nodes[0].properties.insert(KEY.into(), raw.clone());
            assert!(board.nodes[0].has_element());
            board.nodes[0].x += 10;
            file = library
                .save(&file.file.relative_path, &file.revision, board.clone())
                .unwrap();
            let saved = library.read(&file.file.relative_path).unwrap();
            let path = root.join("copy.canvas");
            CanvasDocument::export_local(&path, None, saved.data).unwrap();
            assert_eq!(CanvasDocument::open_local(&path).unwrap().data, board);
        }
    }
}

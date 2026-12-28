use super::{
    Draft, Drawing, JsonCanvas, Mark, OpenCanvas, Rect,
    widget::{Anchor, Projection, Widget},
};
use serde_json::Value;
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    rc::Rc,
};

// Use the same extension in the document and in each widget. This makes
// copy, delete, export and undo naturally include the widget's ink.
const KEY: &str = "castleDrawings";
type Properties = BTreeMap<String, Value>;

pub(super) struct Stored {
    pub index: usize,
    pub bounds: Rect,
    pub mark: Mark,
    pub projected: RefCell<Option<(Projection, Rc<Mark>)>>,
    pub anchor: Anchor,
}

impl Stored {
    pub(super) fn new(index: usize, mark: Mark, anchor: Anchor) -> Rc<Self> {
        Rc::new(Self {
            index,
            bounds: mark.bounds(),
            mark,
            anchor,
            projected: RefCell::default(),
        })
    }

    fn read(properties: &Properties, widget: bool) -> Vec<Rc<Self>> {
        let Some(items) = properties.get(KEY).and_then(Value::as_array) else {
            return Vec::new();
        };
        // Keep indices in the original array so unknown versions and kinds
        // round-trip intact, including when a neighbouring stroke is erased.
        items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let anchor = match item.get("anchor") {
                    Some(value) if widget => serde::Deserialize::deserialize(value).ok()?,
                    Some(_) => return None,
                    None => Anchor::Card,
                };
                Some(Self::new(index, Mark::read(item)?, anchor))
            })
            .collect()
    }
}

impl Drawing {
    pub(in crate::ui::canvas) fn restore(&mut self, data: &JsonCanvas) {
        self.ids = std::iter::once(&data.extensions)
            .chain(data.nodes.iter().map(|node| &node.properties))
            .filter_map(|props| props.get(KEY)?.as_array())
            .flatten()
            .filter_map(|mark| Some(mark["id"].as_str()?.to_owned()))
            .collect();
        self.marks = Stored::read(&data.extensions, false);
        self.widgets.clear();
        for node in &data.nodes {
            let marks = Stored::read(&node.properties, true);
            if !marks.is_empty() {
                self.widgets.insert(node.id.clone(), marks);
            }
        }
    }
}

/// Missing indices are untouched. A changed entry either supplies the
/// remaining ink or removes the item from the original array.
type Edits = HashMap<usize, Option<Rc<Stored>>>;

impl Stored {
    pub(super) fn current<'a>(
        self: &'a Rc<Self>,
        edits: Option<&'a Edits>,
    ) -> Option<&'a Rc<Self>> {
        edits
            .and_then(|items| items.get(&self.index))
            .map_or(Some(self), Option::as_ref)
    }
}

#[derive(Default)]
pub(in crate::ui::canvas) struct Erasures {
    pub(super) board: Edits,
    pub(super) widgets: HashMap<String, Edits>,
}

impl Erasures {
    fn apply(self, next: &mut JsonCanvas) {
        fn update(properties: &mut Properties, edits: &Edits) {
            if edits.is_empty() {
                return;
            }
            let Some(items) = properties.get_mut(KEY).and_then(Value::as_array_mut) else {
                return;
            };
            let mut index = 0;
            items.retain_mut(|item| {
                let edit = edits.get(&index);
                index += 1;
                match edit {
                    None => true,
                    Some(None) => false,
                    Some(Some(stroke)) => {
                        stroke.mark.write_cut(item);
                        true
                    }
                }
            });
            if items.is_empty() {
                properties.remove(KEY);
            }
        }
        update(&mut next.extensions, &self.board);
        for node in &mut next.nodes {
            if let Some(edits) = self.widgets.get(&node.id) {
                update(&mut node.properties, edits);
            }
        }
    }
}

impl Draft {
    pub(super) fn commit(self, board: &mut OpenCanvas) -> anyhow::Result<bool> {
        match &self {
            Self::Draw { mark, .. } if !mark.complete() => return Ok(false),
            Self::Erase { edits, .. } if edits.board.is_empty() && edits.widgets.is_empty() => {
                return Ok(false);
            }
            _ => {}
        }
        let mut next = board.document.data.clone();
        let added = match self {
            Self::Draw { id, mark, start } => {
                let end = board.widget_at(mark.endpoints().1);
                let owner = end.filter(|node| Some(&node.id) == start.as_ref());
                let (properties, anchor, mark) = if let Some(node) = owner {
                    let (anchor, local) = Widget::new(board, node).store(&mark);
                    let dest = next.nodes.iter_mut().find(|n| n.id == node.id).unwrap();
                    (&mut dest.properties, anchor, local)
                } else {
                    (&mut next.extensions, Anchor::Card, mark)
                };
                let owner = owner.map(|n| n.id.clone());
                let items = properties
                    .entry(KEY.into())
                    .or_insert_with(|| Value::Array(Vec::new()))
                    .as_array_mut()
                    .ok_or_else(|| {
                        anyhow::anyhow!("This canvas uses an unsupported drawing format.")
                    })?;
                let mut item = mark.write(&id);
                if owner.is_some() {
                    item["anchor"] = serde_json::to_value(&anchor)?;
                }
                items.push(item);
                Some((id, owner, Stored::new(items.len() - 1, mark, anchor)))
            }
            Self::Erase { edits, .. } => {
                edits.apply(&mut next);
                None
            }
        };
        // Reject an oversized stroke before it can strand a dirty board.
        next.serialize()?;
        let previous = std::mem::replace(&mut board.document.data, next);
        board.remember_version(previous);
        if let Some((id, owner, mark)) = added {
            board.drawing.ids.insert(id);
            match owner {
                None => board.drawing.marks.push(mark),
                Some(id) => board.drawing.widgets.entry(id).or_default().push(mark),
            }
        } else {
            board.drawing.restore(&board.document.data);
        }
        Ok(true)
    }
}

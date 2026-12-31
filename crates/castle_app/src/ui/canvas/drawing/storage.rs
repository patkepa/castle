use super::{
    Draft, Drawing, JsonCanvas, Mark, OpenCanvas, Rect,
    widget::{Anchor, Projection, Widget},
};
use crate::ui::ink::{Edit, Key, Target, Tool};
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
        self.deselect();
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

/// A pen gesture appends exactly one item. Move that item between the
/// document and redo history, preserving unknown items and empty arrays.
pub(in crate::ui::canvas) struct AddedStroke {
    owner: Option<String>,
    id: String,
    index: usize,
    created: bool,
    removed: Option<Value>,
}

impl AddedStroke {
    pub(in crate::ui::canvas) fn swap(&mut self, data: &mut JsonCanvas) -> bool {
        let properties = if let Some(id) = &self.owner {
            let Some(node) = data.nodes.iter_mut().find(|node| node.id == *id) else {
                return false;
            };
            &mut node.properties
        } else {
            &mut data.extensions
        };
        if self.removed.is_some() && self.created && !properties.contains_key(KEY) {
            properties.insert(KEY.into(), Value::Array(Vec::new()));
        }
        let Some(items) = properties.get_mut(KEY).and_then(Value::as_array_mut) else {
            return false;
        };
        if self.removed.is_some() {
            if items.len() != self.index {
                return false;
            }
            items.push(self.removed.take().unwrap());
        } else {
            if items.len() != self.index + 1 || items[self.index]["id"] != self.id {
                return false;
            }
            self.removed = items.pop();
            if self.created {
                properties.remove(KEY);
            }
        }
        true
    }
}

impl Draft {
    pub(super) fn commit(self, board: &mut OpenCanvas) -> anyhow::Result<bool> {
        if let Self::Draw { mark, .. } = &self {
            let zoom = board.viewport.zoom;
            if mark.tool == Tool::Laser {
                return Ok(false);
            }
            if mark.editing() {
                let targets = board.drawing_targets(mark);
                return match board.drawing.select_edit(mark, targets, zoom) {
                    Some(edit) => board.edit_drawing(edit),
                    None => Ok(false),
                };
            }
            if matches!(mark.tool, Tool::Shape(_)) && !mark.usable_shape() {
                return Ok(false);
            }
        }
        match &self {
            Self::Draw { mark, .. } if !mark.complete() => return Ok(false),
            Self::Erase { edits, .. } if edits.board.is_empty() && edits.widgets.is_empty() => {
                return Ok(false);
            }
            _ => {}
        }
        match self {
            Self::Draw { id, mark, start } => {
                let owner = board
                    .widget_at(mark.tip)
                    .filter(|node| Some(&node.id) == start.as_ref());
                let (owner, anchor, mark) = if let Some(node) = owner {
                    let (anchor, local) = Widget::new(board, node).store(&mark.mark);
                    (Some(node.id.clone()), anchor, local)
                } else {
                    (None, Anchor::Card, mark.mark)
                };
                let mut item = mark.write(&id);
                if owner.is_some() {
                    item["anchor"] = serde_json::to_value(&anchor)?;
                }
                let data = &mut board.document.data;
                let properties = if let Some(id) = &owner {
                    &mut data
                        .nodes
                        .iter_mut()
                        .find(|node| node.id == *id)
                        .unwrap()
                        .properties
                } else {
                    &mut data.extensions
                };
                let created = !properties.contains_key(KEY);
                let items = properties
                    .entry(KEY.into())
                    .or_insert_with(|| Value::Array(Vec::new()))
                    .as_array_mut()
                    .ok_or_else(|| {
                        anyhow::anyhow!("This canvas uses an unsupported drawing format.")
                    })?;
                let index = items.len();
                items.push(item);
                let mut step = AddedStroke {
                    owner: owner.clone(),
                    id: id.clone(),
                    index,
                    created,
                    removed: None,
                };
                if let Err(error) = data.validate_for_save() {
                    // Undo only the just-appended item, before changing history.
                    assert!(step.swap(data));
                    return Err(error);
                }
                board.remember_step(super::super::HistoryStep::Stroke(step));
                board.drawing.ids.insert(id);
                let stored = Stored::new(index, mark, anchor);
                match owner {
                    None => board.drawing.marks.push(stored),
                    Some(id) => board.drawing.widgets.entry(id).or_default().push(stored),
                }
            }
            Self::Erase { edits, .. } => {
                let previous = board.document.data.clone();
                edits.apply(&mut board.document.data);
                board.validate_edit(previous)?;
                board.drawing.restore(&board.document.data);
            }
        }
        Ok(true)
    }
}

impl OpenCanvas {
    fn drawing_targets(&self, trace: &super::Trace) -> Vec<Target> {
        let mut items = Vec::new();
        let Some(search) = trace.search_area() else {
            return items;
        };
        let point = trace.short() || matches!(trace.tool, Tool::Pick | Tool::Fill);
        let top = point.then(|| self.widget_at(trace.tip)).flatten();
        for node in &self.document.data.nodes {
            let Some(strokes) = self.drawing.widgets.get(&node.id) else {
                continue;
            };
            if !self.rect_for(node).intersects(search)
                || point && top.is_none_or(|top| top.id != node.id)
            {
                continue;
            }
            let widget = Widget::new(self, node);
            for stroke in strokes {
                let Some((projection, mark)) = widget.project(stroke) else {
                    continue;
                };
                if !mark.bounds().intersects(search)
                    || point && !projection.clip.contains(trace.tip)
                {
                    continue;
                }
                let (a, b) = mark.extents();
                let center = ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
                if !point
                    && (!projection.clip.contains(center)
                        || self.widget_at(center).is_none_or(|top| top.id != node.id))
                {
                    continue;
                }
                items.push(Target {
                    key: Key::Canvas(Some(node.id.clone()), stroke.index),
                    mark: (*mark).clone(),
                });
            }
        }
        items.extend(
            self.drawing
                .marks
                .iter()
                .filter(|s| s.bounds.intersects(search) && self.visible_rect(s.bounds))
                .map(|s| Target {
                    key: Key::Canvas(None, s.index),
                    mark: s.mark.clone(),
                }),
        );
        items
    }

    /// Edit in board coordinates, write back through the same projection as
    /// the eraser. Unknown entries retain their original indices and fields.
    pub(super) fn edit_drawing(&mut self, edit: Edit) -> anyhow::Result<bool> {
        let mut next = self.document.data.clone();
        let mut updated = Vec::new();
        let mut keys: Vec<_> = self.drawing.selection.keys.iter().collect();
        // Removing the highest indices first leaves all other keys valid.
        keys.sort_by_key(|key| match key {
            Key::Canvas(_, i) => *i,
            _ => 0,
        });
        if matches!(edit, Edit::Delete) {
            keys.reverse();
        }
        for key in keys {
            let Key::Canvas(owner, index) = key else {
                continue;
            };
            let (properties, marks, widget) = if let Some(id) = owner {
                let Some(node) = self.document.data.nodes.iter().find(|n| n.id == *id) else {
                    continue;
                };
                let target = next.nodes.iter_mut().find(|n| n.id == *id).unwrap();
                (
                    &mut target.properties,
                    &self.drawing.widgets[id],
                    Some(Widget::new(self, node)),
                )
            } else {
                (&mut next.extensions, &self.drawing.marks, None)
            };
            let Some(source) = marks.iter().find(|s| s.index == *index) else {
                continue;
            };
            let items = properties
                .get_mut(KEY)
                .and_then(Value::as_array_mut)
                .unwrap();
            if matches!(edit, Edit::Delete) {
                items.remove(*index);
                if items.is_empty() {
                    properties.remove(KEY);
                }
                continue;
            }
            let transform =
                |mark: &Mark| mark.edited(&edit, self.drawing.edit_center(), self.viewport.zoom);
            let (mark, local) = if let Some(widget) = widget {
                let Some((frame, mark)) = widget.project(source) else {
                    continue;
                };
                let mark = transform(&mark);
                let local = if edit.transforms() {
                    frame.store(&mark)
                } else {
                    transform(&source.mark)
                };
                (mark, local)
            } else {
                let mark = transform(&source.mark);
                (mark.clone(), mark)
            };
            if !local.complete() {
                continue;
            }
            let mut item = items[*index].clone();
            let copy = matches!(edit, Edit::Duplicate);
            let id = if copy || item["id"].as_str().is_none() {
                format!("drawing-{}", uuid::Uuid::new_v4())
            } else {
                item["id"].as_str().unwrap().to_owned()
            };
            local.replace(&mut item, &id);
            let index = if copy {
                items.push(item);
                items.len() - 1
            } else {
                items[*index] = item;
                *index
            };
            updated.push(Target {
                key: Key::Canvas(owner.clone(), index),
                mark,
            });
        }
        if next == self.document.data {
            self.drawing.edited(&updated);
            return Ok(false);
        }
        next.serialize()?;
        let previous = std::mem::replace(&mut self.document.data, next);
        self.remember_version(previous);
        self.drawing.restore(&self.document.data);
        self.drawing.edited(&updated);
        Ok(true)
    }
}

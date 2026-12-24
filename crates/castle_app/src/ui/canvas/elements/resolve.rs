use super::{Widget, registry};
use castle_runtime::{AppSnapshot, CanvasMediaKind, CanvasNode, CanvasNodeKind, CatalogNote, Task};
use std::path::Path;

#[derive(Clone, Copy)]
pub(in crate::ui::canvas) enum Resolved<'a> {
    Markdown,
    Group,
    Link,
    Note(&'a CatalogNote),
    Task(&'a Task),
    Media(CanvasMediaKind),
    File,
    PinnedMap(&'static dyn Widget),
    Widget(&'static dyn Widget),
    Unavailable(&'static str),
}

impl<'a> Resolved<'a> {
    pub fn task(self) -> Option<&'a Task> {
        if let Self::Task(task) = self {
            Some(task)
        } else {
            None
        }
    }
    pub fn note(self) -> Option<&'a CatalogNote> {
        if let Self::Note(note) = self {
            Some(note)
        } else {
            None
        }
    }
    pub fn media(self) -> Option<CanvasMediaKind> {
        if let Self::Media(media) = self {
            Some(media)
        } else {
            None
        }
    }
    pub fn matches(self, node: &CanvasNode, query: &str) -> bool {
        let contains = |s: &str| s.to_lowercase().contains(query);
        ["text", "label", "url", "file"]
            .into_iter()
            .filter_map(|field| node.text(field))
            .any(contains)
            || match self {
                Self::Task(task) => contains(&task.title),
                Self::Note(note) => contains(&note.title),
                Self::Widget(def) | Self::PinnedMap(def) => {
                    contains(def.spec().label)
                        || node
                            .element()
                            .ok()
                            .flatten()
                            .is_some_and(|e| def.matches(e.data, query))
                }
                _ => false,
            }
    }
}

pub(in crate::ui::canvas) fn resolve<'a>(
    node: &CanvasNode,
    library: Option<&'a AppSnapshot>,
) -> Resolved<'a> {
    match node.kind {
        CanvasNodeKind::Group => Resolved::Group,
        CanvasNodeKind::Link => Resolved::Link,
        CanvasNodeKind::Text => match node.element() {
            Ok(None) => Resolved::Markdown,
            Err(_) => Resolved::Unavailable("Invalid widget metadata"),
            Ok(Some(element)) => match registry::widget(element.kind) {
                None => Resolved::Unavailable("Widget unavailable"),
                Some(def) if element.version != def.version() => {
                    Resolved::Unavailable("Unsupported widget version")
                }
                // Pinned cards save their zoom and can use the caption as
                // the only label. A one-pin widget keeps its camera local.
                Some(def) if super::super::map_card::Location::read(node).is_some() => {
                    Resolved::PinnedMap(def)
                }
                Some(def) if def.validate(element.data).is_err() => {
                    Resolved::Unavailable("Invalid widget data")
                }
                Some(def) => Resolved::Widget(def),
            },
        },
        CanvasNodeKind::File => {
            let file = node.text("file").unwrap_or_default();
            if let Some(media) = CanvasMediaKind::from_path(Path::new(file)) {
                return Resolved::Media(media);
            }
            let Some(library) = library else {
                return Resolved::File;
            };
            let Some(note) = library.note_by_source(file.trim_start_matches('/')) else {
                return Resolved::File;
            };
            if note.section == "tasks"
                && let Some(task) = library.tasks.iter().find(|t| t.note_id == note.id)
            {
                return Resolved::Task(task);
            }
            Resolved::Note(note)
        }
    }
}

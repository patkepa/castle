//! Both the quick tools and the searchable picker use this catalog.
use super::super::PlacementTool;
use super::{Widget, map::Map, package::TALLY};
use castle_runtime::CanvasNodeKind::{File, Group, Link, Text};

#[derive(Clone, Copy)]
pub(in crate::ui::canvas) struct InsertSpec {
    pub tool: PlacementTool,
    pub label: &'static str,
    pub icon: &'static str,
    pub shortcut: Option<(&'static str, &'static str)>,
    pub hint: &'static str,
    pub size: (i64, i64),
    pub managed: bool,
    pub wire: Option<&'static str>,
}

impl InsertSpec {
    pub fn widget(
        kind: &'static str,
        label: &'static str,
        icon: &'static str,
        size: (i64, i64),
    ) -> Self {
        Self {
            tool: PlacementTool::Widget(kind),
            label,
            icon,
            shortcut: None,
            hint: label,
            size,
            managed: false,
            wire: Some(label),
        }
    }
}

const TOOLS: &[InsertSpec] = &[
    InsertSpec {
        tool: PlacementTool::Card(Text),
        label: "Text card",
        icon: "document",
        shortcut: Some(("t", "Text card (T)")),
        hint: "a text card",
        size: (280, 180),
        managed: false,
        wire: Some("New card"),
    },
    InsertSpec {
        tool: PlacementTool::Card(File),
        label: "Note or file…",
        icon: "clipboard",
        shortcut: Some(("f", "Note or file (F)")),
        hint: "a note card",
        size: (280, 180),
        managed: false,
        wire: Some("From library"),
    },
    InsertSpec {
        tool: PlacementTool::Map,
        label: "Pinned location…",
        icon: "map-marker",
        shortcut: None,
        hint: "a pinned location",
        size: (480, 320),
        managed: false,
        wire: None,
    },
    InsertSpec {
        tool: PlacementTool::Task,
        label: "Task…",
        icon: "tick-circle",
        shortcut: Some(("k", "Task (K)")),
        hint: "a task",
        size: super::super::task_cards::TASK_CARD_SIZE,
        managed: true,
        wire: Some("New task"),
    },
    InsertSpec {
        tool: PlacementTool::Media,
        label: "Image, PDF, or 3D model…",
        icon: "media",
        shortcut: Some(("m", "Image, PDF, or 3D model (M)")),
        hint: "an image, PDF, or 3D model",
        size: (360, 260),
        managed: true,
        wire: None,
    },
    InsertSpec {
        tool: PlacementTool::Card(Link),
        label: "Web link…",
        icon: "link",
        shortcut: Some(("l", "Web link (L)")),
        hint: "a web link",
        size: if cfg!(any(
            target_os = "macos",
            target_os = "linux",
            target_os = "windows"
        )) {
            (840, 560)
        } else {
            (280, 150)
        },
        managed: false,
        wire: Some("Web link"),
    },
    InsertSpec {
        tool: PlacementTool::Card(Group),
        label: "Group",
        icon: "square",
        shortcut: None,
        hint: "a group",
        size: (520, 340),
        managed: false,
        wire: None,
    },
];

pub(super) fn widgets() -> impl Iterator<Item = &'static dyn Widget> {
    [&Map as &dyn Widget, &*TALLY].into_iter()
}
pub(super) fn widget(id: &str) -> Option<&'static dyn Widget> {
    widgets().find(|def| def.id() == id)
}

pub(in crate::ui::canvas) fn tools(managed: bool) -> impl Iterator<Item = InsertSpec> {
    TOOLS
        .iter()
        .copied()
        .chain(widgets().map(|def| def.spec()))
        .filter(move |spec| managed || !spec.managed)
}

impl PlacementTool {
    pub(in crate::ui::canvas) fn spec(self) -> InsertSpec {
        tools(true)
            .find(|s| s.tool == self)
            .expect("registered placement tool")
    }
    pub(in crate::ui::canvas) fn available(self, managed: bool) -> bool {
        tools(managed).any(|s| s.tool == self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    #[test]
    fn catalog_has_unique_ids_and_shortcuts_and_respects_storage() {
        let mut ids = HashSet::new();
        let mut shortcuts = HashSet::new();
        for def in widgets() {
            assert!(ids.insert(def.id()));
            assert!(def.validate(&def.initial()).is_ok());
            assert!(def.spec().tool == PlacementTool::Widget(def.id()));
        }
        for item in tools(true) {
            if let Some((key, _)) = item.shortcut {
                assert!(shortcuts.insert(key));
            }
            assert_eq!(item.tool.available(false), !item.managed);
        }
    }
}

pub(super) use castle_runtime::LibraryViewMode as ViewMode;
use castle_runtime::{AppSnapshot, CatalogNote, LibraryFolder, is_library_section};
use gpui::{Context, ScrollStrategy, Window};

use super::{
    CastleApp,
    actions::{LibraryDown, LibraryLeft, LibraryRight, LibraryUp, OpenSelected},
};
use crate::route::Route;

#[cfg(test)]
mod layout_tests;
mod motion;
pub(super) use motion::LibraryMotion;
mod sidebar;
mod view;

#[derive(Clone)]
pub(super) enum LibraryEntry {
    Folder(LibraryFolder),
    Note(Box<CatalogNote>),
}

impl CastleApp {
    /// A brand-new project only has the empty Notes collection. Keep the
    /// collection browser for projects that already have a folder structure.
    pub(super) fn first_note_home(&self, cx: &gpui::App) -> bool {
        self.policy().library_creation_buttons
            && self.route == Route::library_root()
            && self.client.is_some()
            && self.search_input.read(cx).text().is_empty()
            && self.library_state.snapshot().is_some_and(|library| {
                matches!(library.sections.as_slice(), [section] if section.id == "notes" && section.count == 0)
                    && library.folders.is_empty()
            })
    }

    pub(super) fn selectable_library_routes(&self, cx: &gpui::App) -> Vec<Route> {
        let Some(library) = self.library_state.snapshot() else {
            return Vec::new();
        };
        let query = self.search_input.read(cx).text().trim().to_lowercase();
        let Route::Library { section, directory } = &self.route else {
            return Vec::new();
        };
        if let Some(section_id) = section {
            let folders = library
                .folders_in_directory(section_id, directory)
                .into_iter()
                .filter(|index| {
                    query.is_empty()
                        || library.folders[*index]
                            .directory
                            .last()
                            .is_some_and(|name| title_case(name).to_lowercase().contains(&query))
                })
                .map(|index| Route::Library {
                    section: Some(section_id.clone()),
                    directory: library.folders[index].directory.clone(),
                });
            let notes = library
                .notes_in_directory(section_id, directory)
                .into_iter()
                .filter(|index| {
                    query.is_empty() || note_search_text(&library.notes[*index]).contains(&query)
                })
                .map(|index| Route::Note(library.notes[index].id.clone()));
            folders.chain(notes).collect()
        } else {
            library
                .sections
                .iter()
                .filter(|section| {
                    query.is_empty()
                        || format!("{} {}", section.label, section.id)
                            .to_lowercase()
                            .contains(&query)
                })
                .map(|section| Route::Library {
                    section: Some(section.id.clone()),
                    directory: Vec::new(),
                })
                .collect()
        }
    }

    fn move_library_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let count = self.selectable_library_routes(cx).len();
        if count == 0 {
            self.library_selection = 0;
            return;
        }
        self.library_selection = self
            .library_selection
            .min(count - 1)
            .saturating_add_signed(delta)
            .min(count - 1);
        let columns = if self.view_mode() == ViewMode::Grid {
            3
        } else {
            1
        };
        self.library_scroll
            .scroll_to_item(self.library_selection / columns, ScrollStrategy::Center);
        cx.notify();
    }

    pub(super) fn library_up(&mut self, _: &LibraryUp, _: &mut Window, cx: &mut Context<Self>) {
        let step = if self.view_mode() == ViewMode::Grid {
            -3
        } else {
            -1
        };
        self.move_library_selection(step, cx);
    }

    pub(super) fn library_down(&mut self, _: &LibraryDown, _: &mut Window, cx: &mut Context<Self>) {
        let step = if self.view_mode() == ViewMode::Grid {
            3
        } else {
            1
        };
        self.move_library_selection(step, cx);
    }

    pub(super) fn library_left(&mut self, _: &LibraryLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.move_library_selection(-1, cx);
    }

    pub(super) fn library_right(
        &mut self,
        _: &LibraryRight,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_library_selection(1, cx);
    }

    pub(super) fn open_selected(
        &mut self,
        _: &OpenSelected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.first_note_home(cx) && self.can_create_library_entry() {
            self.open_library_creation(super::library_creation::EntryKind::Note, window, cx);
            return;
        }
        if let Some(route) = self.selected_library_route(cx) {
            self.navigate(route, cx);
        }
    }

    pub(super) fn selected_library_route(&self, cx: &gpui::App) -> Option<Route> {
        let routes = self.selectable_library_routes(cx);
        routes
            .get(self.library_selection.min(routes.len().saturating_sub(1)))
            .cloned()
    }
}

pub(super) fn recent_notes(library: &AppSnapshot, limit: usize) -> Vec<&CatalogNote> {
    let mut notes = library
        .notes
        .iter()
        .filter(|note| is_library_section(&note.section))
        .collect::<Vec<_>>();
    notes.sort_by(|left, right| right.modified_at.cmp(&left.modified_at));
    notes.truncate(limit);
    notes
}

pub(super) fn title_case(value: &str) -> String {
    let normalized = value.replace(['_', '-'], " ");
    let mut characters = normalized.chars();
    match characters.next() {
        Some(first) => first.to_uppercase().collect::<String>() + characters.as_str(),
        None => normalized,
    }
}

pub(super) fn note_directory(note: &CatalogNote) -> Vec<String> {
    let mut parts = note
        .relative_path
        .split('/')
        .map(str::to_owned)
        .collect::<Vec<_>>();
    parts.pop();
    parts
}

pub(super) fn plural<'a>(count: usize, singular: &'a str, plural: &'a str) -> &'a str {
    if count == 1 { singular } else { plural }
}

pub(super) fn note_search_text(note: &CatalogNote) -> String {
    [
        note.title.as_str(),
        &note.relative_path,
        &note.tags.join(" "),
        &note.aliases.join(" "),
        &note.status,
        &note.excerpt,
    ]
    .join(" ")
    .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::title_case;

    #[test]
    fn formats_library_path_labels() {
        assert_eq!(title_case("project_notes"), "Project notes");
        assert_eq!(title_case("reference-material"), "Reference material");
    }
}

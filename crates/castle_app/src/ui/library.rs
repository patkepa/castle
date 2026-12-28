pub(super) use castle_runtime::LibraryViewMode as ViewMode;
pub(super) use castle_runtime::folder_label as title_case;
use castle_runtime::{CatalogNote, LibraryFolder};
use gpui::{Context, ScrollStrategy, Window};

use super::{
    CastleApp,
    actions::{LibraryDown, LibraryLeft, LibraryRight, LibraryUp, OpenSelected},
    library_creation::EntryKind,
};
use crate::route::Route;

mod home;
pub(super) use home::HomeState;
#[cfg(test)]
pub(super) mod layout_tests;
mod motion;
pub(super) use motion::LibraryMotion;
mod sidebar;
mod view;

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
        if self.shows_home() {
            let notes = library.recent_notes(self.home.stones());
            let route = |note: &CatalogNote| Route::Note(note.id.clone());
            return notes.into_iter().map(route).collect();
        }
        let query = self.search_input.read(cx).text().trim().to_lowercase();
        let Route::Library { section, directory } = &self.route else {
            return Vec::new();
        };
        if let Some(section_id) = section {
            let folders = library
                .folders_in_directory(section_id, directory)
                .into_iter()
                .filter(|index| folder_matches(&library.folders[*index], &query))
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
            self.library_selection = None;
            return;
        }
        // The first arrow key only picks the first entry.
        let index = self.library_selection.map_or(0, |index| {
            let last = count - 1;
            index.min(last).saturating_add_signed(delta).min(last)
        });
        self.select_library_item(index, cx);
    }

    pub(super) fn select_library_item(&mut self, index: usize, cx: &mut Context<Self>) {
        self.library_selection = Some(index);
        self.library_scroll
            .scroll_to_item(index / self.library_columns(), ScrollStrategy::Center);
        cx.notify();
    }

    pub(super) fn library_up(&mut self, _: &LibraryUp, _: &mut Window, cx: &mut Context<Self>) {
        if self.shows_home() {
            return self.step_on_wall(-1, cx);
        }
        self.move_library_selection(-(self.library_columns() as isize), cx);
    }

    pub(super) fn library_down(&mut self, _: &LibraryDown, _: &mut Window, cx: &mut Context<Self>) {
        if self.shows_home() {
            return self.step_on_wall(1, cx);
        }
        self.move_library_selection(self.library_columns() as isize, cx);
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
        if self.first_note_home(cx) && self.can_create_library_entry(EntryKind::Note) {
            self.open_library_creation(EntryKind::Note, window, cx);
            return;
        }
        if let Some(route) = self.selected_library_route(cx) {
            self.navigate(route, cx);
        }
    }

    pub(super) fn selected_library_route(&self, cx: &gpui::App) -> Option<Route> {
        let routes = self.selectable_library_routes(cx);
        // Return opens the first entry of a folder before any is picked. On
        // the home screen you are at the castle until then.
        let index = self
            .library_selection
            .or_else(|| (!self.shows_home()).then_some(0))?;
        routes
            .get(index.min(routes.len().saturating_sub(1)))
            .cloned()
    }
}

fn folder_matches(folder: &LibraryFolder, query: &str) -> bool {
    query.is_empty()
        || folder.directory.last().is_some_and(|name| {
            name.to_lowercase().contains(query) || title_case(name).to_lowercase().contains(query)
        })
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

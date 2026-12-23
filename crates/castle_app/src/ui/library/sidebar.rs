use castle_runtime::{AppSnapshot, SidebarNoteView, UpdateViewPreference, is_library_section};
use gpui::{Context, Div, SharedString, div, prelude::*};

use crate::{
    route::Route,
    theme::{ACCENT_HOVER, MUTED, TEXT},
    ui::{
        CastleApp,
        icons::{icon, motion},
        library::{recent_notes, title_case},
        preferences::preference_button,
        sidebar::{sidebar_label, sidebar_message},
    },
};

struct PinnedFolder<'a> {
    path: &'a str,
    route: Route,
    label: String,
}

impl CastleApp {
    pub(in crate::ui) fn library_sidebar(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        let preferences = self.library_state.preferences();
        let folders = self.pinned_folders(library);
        let notes: Vec<_> = match preferences.sidebar_note_view {
            SidebarNoteView::Recent => recent_notes(library, 5),
            SidebarNoteView::Pinned => preferences
                .pinned_note_ids
                .iter()
                .filter_map(|id| library.note_by_id(id))
                .filter(|note| is_library_section(&note.section))
                .collect(),
        };
        // One row stands for the page: its own entry, or else its collection.
        let listed = match &self.route {
            Route::Note(id) => notes.iter().any(|note| note.id == *id),
            route => folders.iter().any(|folder| folder.route == *route),
        };
        let section = match &self.route {
            _ if listed => None,
            Route::Library { section, .. } => section.as_deref(),
            Route::Note(id) => library.note_by_id(id).map(|note| note.section.as_str()),
            _ => None,
        };
        div()
            .child(sidebar_label("Collections"))
            .children(library.sections.iter().enumerate().map(|(index, entry)| {
                let destination = Route::Library {
                    section: Some(entry.id.clone()),
                    directory: Vec::new(),
                };
                let selected = section == Some(entry.id.as_str());
                let row = self.sidebar_row(
                    SharedString::from(format!("sidebar-section-{}", entry.id)),
                    None,
                    entry.label.clone(),
                    selected,
                );
                let row = self.library_context_target(row, destination.clone(), true, cx);
                self.first_sidebar_row(row, index == 0, selected)
                    .debug_selector(|| format!("sidebar-section-{}", entry.id))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.navigate(destination.clone(), cx);
                    }))
            }))
            .when(!folders.is_empty(), |list| {
                list.child(sidebar_label("Pinned folders"))
            })
            .children(folders.into_iter().map(|folder| {
                let route = folder.route;
                let selected = self.route == route;
                let row = self.sidebar_row(
                    SharedString::from(format!("pinned-folder-{}", folder.path)),
                    Some(
                        motion::folder(selected, if selected { TEXT } else { MUTED })
                            .into_any_element(),
                    ),
                    folder.label,
                    selected,
                );
                self.library_context_target(row, route.clone(), true, cx)
                    .debug_selector(|| format!("pinned-folder-{}", folder.path))
                    .on_click(cx.listener(move |this, _, _, cx| this.navigate(route.clone(), cx)))
            }))
            .child(
                div().mt_3().mb_1().flex().gap_1().children(
                    [
                        (SidebarNoteView::Recent, "time", "Recent"),
                        (SidebarNoteView::Pinned, "pin", "Pinned"),
                    ]
                    .map(|(view, icon_name, label)| {
                        let selected = view == preferences.sidebar_note_view;
                        preference_button(
                            label,
                            icon(icon_name, 14, if selected { ACCENT_HOVER } else { MUTED }),
                            label,
                            selected,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.update_preference(UpdateViewPreference::SidebarNotes(view), cx);
                        }))
                    }),
                ),
            )
            .when(
                notes.is_empty() && preferences.sidebar_note_view == SidebarNoteView::Pinned,
                |list| list.child(sidebar_message("No pinned notes")),
            )
            .children(notes.into_iter().map(|note| {
                let destination = Route::Note(note.id.clone());
                self.sidebar_row(
                    SharedString::from(format!("sidebar-note-{}", note.id)),
                    None,
                    note.title.clone(),
                    self.route == destination,
                )
                .debug_selector(|| format!("sidebar-note-{}", note.id))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.navigate(destination.clone(), cx);
                }))
            }))
    }

    /// The pinned folders that still exist.
    fn pinned_folders<'a>(&'a self, library: &AppSnapshot) -> Vec<PinnedFolder<'a>> {
        self.library_state
            .preferences()
            .pinned_folder_routes
            .iter()
            .filter_map(|path| {
                let route = Route::from_path(path, |_| None);
                let Route::Library {
                    section: Some(section),
                    directory,
                } = &route
                else {
                    return None;
                };
                let label = &library.section(section)?.label;
                let label = if directory.is_empty() {
                    label.clone()
                } else {
                    let parent = &directory[..directory.len() - 1];
                    let exists = library
                        .folders_in_directory(section, parent)
                        .into_iter()
                        .any(|index| library.folders[index].directory == *directory);
                    if !exists {
                        return None;
                    }
                    let suffix = directory
                        .iter()
                        .map(|name| title_case(name))
                        .collect::<Vec<_>>()
                        .join(" / ");
                    format!("{label} / {suffix}")
                };
                Some(PinnedFolder { path, route, label })
            })
            .collect()
    }
}

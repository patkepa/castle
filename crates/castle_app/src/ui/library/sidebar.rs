use castle_runtime::{
    AppSnapshot, CatalogNote, SidebarNoteView, UpdateViewPreference, is_library_section,
};
use gpui::{Context, Div, FontWeight, SharedString, div, prelude::*, px, rgb};

use crate::{
    route::Route,
    theme::{LINE_SOFT, MUTED, TEXT},
    ui::{
        CastleApp,
        brick::{Place, SOFT_INK, aside},
        controls::toolbar_button,
        icons::{icon, motion},
        library::title_case,
        sidebar::{sidebar_label, sidebar_message},
    },
};

/// How many notes the bottom of the sidebar has room for. More pinned notes
/// scroll.
const SIDEBAR_NOTES: usize = 5;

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
        let folders = self.pinned_folders(library);
        // One row stands for the page: its own entry, or else its collection.
        let listed = self.sidebar_lists_open_note(library)
            || folders.iter().any(|folder| folder.route == self.route);
        let section = match &self.route {
            _ if listed => None,
            Route::Library { section, .. } => section.as_deref(),
            Route::Note(id) => library.note_by_id(id).map(|note| note.section.as_str()),
            _ => None,
        };
        let home = self.route == Route::library_root();
        let row = self.sidebar_row("sidebar-home", None, "Home", home);
        let row = self
            .first_sidebar_row(row, true, home)
            .debug_selector(|| "sidebar-home".into())
            .on_click(cx.listener(|this, _, _, cx| {
                this.navigate(Route::library_root(), cx);
            }));
        let collections = self.route == Route::Collections;
        let heading = self
            .sidebar_row("sidebar-collections", None, "Collections", collections)
            .debug_selector(|| "sidebar-collections".into())
            .mt_3()
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .when(!collections, |row| row.text_color(rgb(MUTED)))
            .child(icon("chevron-right", 12, MUTED))
            .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Collections, cx)));
        div()
            .pt_3()
            .child(self.lift_row(row))
            .child(self.lift_row(heading))
            .children(library.sections.iter().map(|entry| {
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
                let on_white = self
                    .brick
                    .is_on(&Place::Row(gpui::Element::id(&row).expect("sidebar row")));
                let count = aside(entry.count.to_string()).when(selected && on_white, |count| {
                    count.text_color(rgb(SOFT_INK))
                });
                self.library_context_target(row.child(count), destination.clone(), true, cx)
                    .debug_selector(|| format!("sidebar-section-{}", entry.id))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.navigate(destination.clone(), cx);
                    }))
                    .map(|row| self.lift_row(row))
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
                    .map(|row| self.lift_row(row))
            }))
    }

    /// The recent or pinned notes. They keep the same place and height at the
    /// bottom of the sidebar, whatever is listed in them or above them.
    pub(in crate::ui) fn library_sidebar_notes(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        let view = self.library_state.preferences().sidebar_note_view;
        let notes = self.sidebar_notes(library);
        // The space below the last row shows the top of the next when there are more.
        let bottom_space = px(12.);
        let list = div()
            .id("sidebar-notes")
            .debug_selector(|| "sidebar-notes".into())
            .track_scroll(&self.focus_regions.sidebar_notes_scroll)
            .h(self.metrics().sidebar_row * SIDEBAR_NOTES as f32 + bottom_space)
            .overflow_y_scroll()
            .px_2()
            .pb(bottom_space)
            .when(
                notes.is_empty() && view == SidebarNoteView::Pinned,
                |list| list.child(sidebar_message("Pin a note to keep it here.")),
            )
            .children(notes.into_iter().map(|note| {
                let destination = Route::Note(note.id.clone());
                let selected = self.route == destination;
                self.sidebar_row(
                    SharedString::from(format!("sidebar-note-{}", note.id)),
                    None,
                    note.title.clone(),
                    selected,
                )
                .flex_none()
                .when(selected, |row| {
                    row.anchor_scroll(Some(self.focus_regions.sidebar_notes_anchor.clone()))
                })
                .debug_selector(|| format!("sidebar-note-{}", note.id))
                .when_some(self.pinned_tint(&note.id), |row, tint| {
                    row.bg(tint).relative().left(px(32. * tint.a))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.navigate(destination.clone(), cx);
                }))
                .map(|row| self.lift_row(row))
            }));
        div()
            .border_t_1()
            .border_color(rgb(LINE_SOFT))
            .child(
                div().px_2().pt_2().pb_1().flex().children(
                    [
                        (SidebarNoteView::Recent, "Recent"),
                        (SidebarNoteView::Pinned, "Pinned"),
                    ]
                    .map(|(choice, label)| {
                        let selected = choice == view;
                        toolbar_button(label)
                            .debug_selector(move || label.into())
                            .accessibility_label(label)
                            .px(px(10.))
                            .toggled(selected)
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(if selected { TEXT } else { MUTED }))
                                    .child(label),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.update_preference(
                                    UpdateViewPreference::SidebarNotes(choice),
                                    cx,
                                );
                            }))
                    }),
                ),
            )
            .child(list)
    }

    fn sidebar_notes<'a>(&self, library: &'a AppSnapshot) -> Vec<&'a CatalogNote> {
        let preferences = self.library_state.preferences();
        match preferences.sidebar_note_view {
            SidebarNoteView::Recent => library.recent_notes(SIDEBAR_NOTES),
            SidebarNoteView::Pinned => preferences
                .pinned_note_ids
                .iter()
                .filter_map(|id| library.note_by_id(id))
                .filter(|note| is_library_section(&note.section))
                .collect(),
        }
    }

    /// Whether the open note is one of the recent or pinned notes shown.
    pub(in crate::ui) fn sidebar_lists_open_note(&self, library: &AppSnapshot) -> bool {
        let Route::Note(id) = &self.route else {
            return false;
        };
        self.sidebar_notes(library)
            .iter()
            .any(|note| note.id == *id)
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

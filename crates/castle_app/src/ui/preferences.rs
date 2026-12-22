use castle_runtime::{AppSnapshot, SidebarNoteView, UpdateViewPreference};
use gpui::{Context, Div, SharedString, Stateful, div, prelude::*, px, rgb};

use super::{
    CastleApp,
    icons::icon,
    library::{ViewMode, recent_note_indexes},
};
use crate::{
    route::{Route, folder_path},
    theme::*,
};

impl CastleApp {
    pub(super) fn view_mode(&self) -> ViewMode {
        if self.policy().fixed_list_view || self.route.is_stash() {
            ViewMode::List
        } else {
            self.library_state.preferences().library_view_mode
        }
    }

    pub(super) fn sidebar_collapsed(&self) -> bool {
        let preferences = self.library_state.preferences();
        if preferences.auto_hide_sidebar {
            !self.view_settings.sidebar_revealed
        } else {
            preferences.sidebar_collapsed
        }
    }

    pub(super) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        if self.library_state.preferences().auto_hide_sidebar {
            self.view_settings.sidebar_revealed = !self.view_settings.sidebar_revealed;
            cx.notify();
        } else {
            self.update_preference(UpdateViewPreference::ToggleSidebar, cx);
        }
    }

    pub(super) fn update_preference(
        &mut self,
        update: UpdateViewPreference,
        cx: &mut Context<Self>,
    ) {
        if let Some(client) = &self.client
            && let Err(error) = client.update_view_preference(update)
        {
            self.library_state
                .set_preferences_error(format!("{error:#}"));
            cx.notify();
        }
    }

    pub(super) fn render_sidebar_notes(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        let preferences = self.library_state.preferences();
        let indexes = match preferences.sidebar_note_view {
            SidebarNoteView::Recent => recent_note_indexes(library),
            SidebarNoteView::Pinned => preferences
                .pinned_note_ids
                .iter()
                .filter_map(|id| library.note_index_by_id(id))
                .collect(),
        };
        let tabs = div().flex().gap_1().px_3().pt_4().pb_1().children(
            [
                (SidebarNoteView::Recent, "time", "Recent"),
                (SidebarNoteView::Pinned, "pin", "Pinned"),
            ]
            .map(|(view, icon_name, label)| {
                preference_button(
                    label,
                    icon_name,
                    label,
                    view == preferences.sidebar_note_view,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.update_preference(UpdateViewPreference::SidebarNotes(view), cx);
                }))
            }),
        );
        div()
            .child(tabs)
            .when(
                indexes.is_empty() && preferences.sidebar_note_view == SidebarNoteView::Pinned,
                |list| {
                    list.child(
                        div()
                            .px_4()
                            .py_2()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child("No pinned notes"),
                    )
                },
            )
            .children(indexes.into_iter().map(|index| {
                let note = &library.notes[index];
                let destination = Route::Note(note.id.clone());
                preference_button(
                    SharedString::from(format!("sidebar-note-{}", note.id)),
                    "document",
                    SharedString::from(note.title.clone()),
                    self.route == destination,
                )
                .when(self.route == destination, |item| {
                    item.track_focus(&self.focus_regions.sidebar_entry)
                        .anchor_scroll(Some(self.focus_regions.sidebar_entry_anchor.clone()))
                })
                .mx_2()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.navigate(destination.clone(), cx);
                }))
            }))
    }

    pub(super) fn pin_note_button(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let Route::Note(note_id) = &self.route else {
            return None;
        };
        self.library_state.snapshot()?.note_by_id(note_id)?;
        let pinned = self
            .library_state
            .preferences()
            .pinned_note_ids
            .contains(note_id);
        let note_id = note_id.clone();
        Some(
            preference_button(
                "pin-note",
                "pin",
                if pinned { "Unpin note" } else { "Pin note" },
                pinned,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.update_preference(UpdateViewPreference::ToggleNotePin(note_id.clone()), cx);
            })),
        )
    }

    pub(super) fn pin_folder_button(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let Route::Library {
            section: Some(section),
            directory,
        } = &self.route
        else {
            return None;
        };
        let library = self.library_state.snapshot()?;
        library.section(section)?;
        let path = folder_path(section, directory);
        let pinned = self
            .library_state
            .preferences()
            .pinned_folder_routes
            .contains(&path);
        Some(
            preference_button(
                "pin-folder",
                "pin",
                if pinned { "Unpin folder" } else { "Pin folder" },
                pinned,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.update_preference(UpdateViewPreference::ToggleFolderPin(path.clone()), cx);
            })),
        )
    }

    pub(super) fn render_pinned_folders(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        let folders = self
            .library_state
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
                        .map(|name| super::library::title_case(name))
                        .collect::<Vec<_>>()
                        .join(" / ");
                    format!("{label} / {suffix}")
                };
                Some((path, route, label))
            })
            .collect::<Vec<_>>();
        div()
            .when(!folders.is_empty(), |list| {
                list.child(self.sidebar_group_label("Pinned folders"))
            })
            .children(folders.into_iter().map(|(path, route, label)| {
                let selected = self.route == route;
                let path = path.clone();
                preference_button(
                    SharedString::from(format!("pinned-folder-{path}")),
                    "folder-close",
                    SharedString::from(label),
                    selected,
                )
                .when(selected, |item| {
                    item.track_focus(&self.focus_regions.sidebar_entry)
                        .anchor_scroll(Some(self.focus_regions.sidebar_entry_anchor.clone()))
                })
                .mx_2()
                .on_click(cx.listener(move |this, _, _, cx| this.navigate(route.clone(), cx)))
            }))
    }
}

fn preference_button(
    id: impl Into<gpui::ElementId>,
    icon_name: &str,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .tab_index(0)
        .flex()
        .items_center()
        .gap_2()
        .min_h(px(28.0))
        .px_2()
        .rounded_sm()
        .cursor_pointer()
        .text_xs()
        .text_color(rgb(if selected { TEXT } else { TEXT_SECONDARY }))
        .when(selected, |button| button.bg(rgb(ACTIVE)))
        .hover(|style| style.bg(rgb(HOVER)))
        .focus(|style| style.bg(rgb(HOVER)))
        .child(icon(
            icon_name,
            14,
            if selected { ACCENT_HOVER } else { MUTED },
        ))
        .child(div().truncate().child(label.into()))
}

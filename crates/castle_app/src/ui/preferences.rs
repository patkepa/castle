use castle_runtime::{UpdateViewPreference, is_library_section};
use gpui::{Context, Div, SharedString, Stateful, div, prelude::*, px, rgb};

use super::{CastleApp, icons::icon, library::ViewMode};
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

    pub(super) fn pin_note_button(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let Route::Note(note_id) = &self.route else {
            return None;
        };
        let note = self.library_state.snapshot()?.note_by_id(note_id)?;
        if !is_library_section(&note.section) {
            return None;
        }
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
}

pub(super) fn preference_button(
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

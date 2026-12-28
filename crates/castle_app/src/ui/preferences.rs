use castle_runtime::{UpdateViewPreference, is_library_section};
use gpui::{Context, prelude::*, px, rgb};
use gpui_kit::component::{Selectable, button::Button};

use super::{
    CastleApp,
    controls::{stone_button, toolbar_button, words},
    icons::motion,
    library::ViewMode,
};
use crate::{
    route::{Route, folder_path},
    theme::*,
};

impl CastleApp {
    pub(super) fn view_mode(&self) -> ViewMode {
        if self.policy().fixed_list_view {
            ViewMode::List
        } else {
            self.library_state.preferences().library_view_mode
        }
    }

    /// Queues a setting to be saved. Returns whether it was accepted.
    pub(super) fn update_preference(
        &mut self,
        update: UpdateViewPreference,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(client) = &self.client else {
            return false;
        };
        match client.update_view_preference(update) {
            Ok(()) => {
                self.library_state.preference_queued();
                true
            }
            Err(error) => {
                self.library_state
                    .set_preferences_error(format!("{error:#}"));
                cx.notify();
                false
            }
        }
    }

    pub(super) fn pin_note_button(&self, cx: &mut Context<Self>) -> Option<Button> {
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
        let label = if pinned { "Unpin note" } else { "Pin note" };
        Some(
            toolbar_button("pin-note")
                .debug_selector(|| "pin-note".into())
                .size(px(28.))
                .p_0()
                .accessibility_label(label)
                .tooltip(label)
                .selected(pinned)
                .toggled(pinned)
                .when(pinned, |button| button.bg(rgb(ACTIVE)))
                .child(motion::pin(note_id.clone(), pinned))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.update_preference(
                        UpdateViewPreference::ToggleNotePin(note_id.clone()),
                        cx,
                    );
                })),
        )
    }

    pub(super) fn pin_folder_button(&self, cx: &mut Context<Self>) -> Option<Button> {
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
        let label = if pinned { "Unpin folder" } else { "Pin folder" };
        Some(
            stone_button("pin-folder", cx)
                .debug_selector(|| "pin-folder".into())
                .accessibility_label(label)
                .selected(pinned)
                .toggled(pinned)
                .child(motion::pin(path.clone(), pinned))
                .child(words(label).text_color(rgb(if pinned { TEXT } else { QUIET })))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.update_preference(UpdateViewPreference::ToggleFolderPin(path.clone()), cx);
                })),
        )
    }
}

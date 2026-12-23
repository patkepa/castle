use gpui::{Context, FocusHandle, Focusable, ScrollAnchor, ScrollHandle, WeakFocusHandle, Window};

use super::CastleApp;
use crate::route::Route;

pub(super) struct FocusRegions {
    pub(super) sidebar: FocusHandle,
    pub(super) sidebar_first: FocusHandle,
    pub(super) sidebar_selected: FocusHandle,
    pub(super) sidebar_scroll: ScrollHandle,
    pub(super) sidebar_selected_anchor: ScrollAnchor,
    /// The library's recent or pinned notes, which scroll on their own.
    pub(super) sidebar_notes_scroll: ScrollHandle,
    pub(super) sidebar_notes_anchor: ScrollAnchor,
    pub(super) main: FocusHandle,
    previous_main: Option<WeakFocusHandle>,
}

impl FocusRegions {
    pub(super) fn new(cx: &mut Context<CastleApp>) -> Self {
        let sidebar_scroll = ScrollHandle::new();
        let sidebar_notes_scroll = ScrollHandle::new();
        Self {
            sidebar: cx.focus_handle(),
            sidebar_first: cx.focus_handle(),
            sidebar_selected: cx.focus_handle(),
            sidebar_selected_anchor: ScrollAnchor::for_handle(sidebar_scroll.clone()),
            sidebar_scroll,
            sidebar_notes_anchor: ScrollAnchor::for_handle(sidebar_notes_scroll.clone()),
            sidebar_notes_scroll,
            main: cx.focus_handle(),
            previous_main: None,
        }
    }
}

impl CastleApp {
    fn focus_regions_available(&self) -> bool {
        self.search_palette.is_none()
            && self.library_context.is_none()
            && !self.view_settings.open
            && !self.library_chooser_visible
            && !self.chat_visible()
    }

    pub(super) fn focus_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus_regions_available() || !self.sidebar_visible() {
            return;
        }
        let in_notes = self
            .library_state
            .snapshot()
            .is_some_and(|library| self.sidebar_lists_open_note(library));
        let regions = &mut self.focus_regions;
        if let Some(previous) = window
            .focused(cx)
            .filter(|previous| regions.main.contains(previous, window))
        {
            regions.previous_main = Some(previous.downgrade());
        }
        if regions.sidebar.contains(&regions.sidebar_selected, window) {
            regions.sidebar_selected.focus(window, cx);
            let anchor = if in_notes {
                &regions.sidebar_notes_anchor
            } else {
                &regions.sidebar_selected_anchor
            };
            anchor.scroll_to(window, cx);
        } else if self.route == Route::RelationshipGraph {
            let search = self.people.search.focus_handle(cx);
            window.focus(&search, cx);
        } else {
            regions.sidebar_first.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn focus_sidebar_region(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus_regions.sidebar.contains_focused(window, cx) {
            self.focus_sidebar(window, cx);
        }
    }

    pub(super) fn focus_main_region(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let regions = &self.focus_regions;
        if !self.focus_regions_available() || !regions.sidebar.contains_focused(window, cx) {
            return;
        }
        if let Some(previous) = regions
            .previous_main
            .as_ref()
            .and_then(WeakFocusHandle::upgrade)
            .filter(|handle| regions.main.contains(handle, window))
        {
            previous.focus(window, cx);
            self.scroll_focused_playlist_row(window);
        } else {
            regions.main.focus(window, cx);
        }
    }
}

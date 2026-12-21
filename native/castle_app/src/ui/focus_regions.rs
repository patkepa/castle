use gpui::{Context, FocusHandle, ScrollAnchor, ScrollHandle, WeakFocusHandle, Window};

use super::CastleApp;

pub(super) struct FocusRegions {
    pub(super) sidebar: FocusHandle,
    pub(super) sidebar_page: FocusHandle,
    pub(super) sidebar_entry: FocusHandle,
    pub(super) sidebar_scroll: ScrollHandle,
    pub(super) sidebar_page_anchor: ScrollAnchor,
    pub(super) sidebar_entry_anchor: ScrollAnchor,
    pub(super) main: FocusHandle,
    previous_main: Option<WeakFocusHandle>,
}

impl FocusRegions {
    pub(super) fn new(cx: &mut Context<CastleApp>) -> Self {
        let sidebar_scroll = ScrollHandle::new();
        Self {
            sidebar: cx.focus_handle(),
            sidebar_page: cx.focus_handle(),
            sidebar_entry: cx.focus_handle(),
            sidebar_page_anchor: ScrollAnchor::for_handle(sidebar_scroll.clone()),
            sidebar_entry_anchor: ScrollAnchor::for_handle(sidebar_scroll.clone()),
            sidebar_scroll,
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
        if !self.focus_regions_available() {
            return;
        }
        let regions = &mut self.focus_regions;
        if let Some(previous) = window
            .focused(cx)
            .filter(|previous| regions.main.contains(previous, window))
        {
            regions.previous_main = Some(previous.downgrade());
        }
        let (target, anchor) = if regions.sidebar.contains(&regions.sidebar_entry, window) {
            (&regions.sidebar_entry, &regions.sidebar_entry_anchor)
        } else {
            (&regions.sidebar_page, &regions.sidebar_page_anchor)
        };
        target.focus(window, cx);
        anchor.scroll_to(window, cx);
        window.request_animation_frame();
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

    pub(super) fn sidebar_focus_page(&self) -> &'static str {
        let active = self.route.nav_key();
        if active.is_empty() || !self.sidebar_tab_visible(active) {
            "library"
        } else {
            active
        }
    }
}

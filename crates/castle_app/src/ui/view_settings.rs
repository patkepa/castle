use castle_runtime::UpdateViewPreference;
use gpui::{
    Context, Div, FocusHandle, FontWeight, MouseButton, Stateful, Window, div, prelude::*, px, rgb,
};

use super::{CastleApp, actions::OpenSelected, markdown_help};
use crate::{route::Route, theme::*};

const SIDEBAR_TABS: [(&str, &str); 4] = [
    ("tasks", "Tasks"),
    ("calendar", "Calendar"),
    ("canvas", "Canvas"),
    ("stash", "Stash"),
];

pub(super) const SIDEBAR_WIDTH: f32 = 260.;

pub(super) struct ViewSettings {
    pub(super) open: bool,
    pub(super) sidebar_revealed: bool,
    trigger: FocusHandle,
    menu: FocusHandle,
}

impl ViewSettings {
    pub(super) fn new(cx: &mut Context<CastleApp>) -> Self {
        Self {
            open: false,
            sidebar_revealed: false,
            trigger: cx.focus_handle(),
            menu: cx.focus_handle(),
        }
    }
}

impl CastleApp {
    pub(super) fn sidebar_tab_visible(&self, id: &str) -> bool {
        !SIDEBAR_TABS.iter().any(|(tab, _)| *tab == id)
            || !self
                .library_state
                .preferences()
                .hidden_navigation_tabs
                .iter()
                .any(|hidden| hidden == id)
    }

    pub(super) fn sync_view_settings(&mut self, window: &Window) {
        if self.search_palette.is_some() || self.library_chooser_visible {
            self.view_settings.open = false;
        }
        if !self.library_state.preferences().auto_hide_sidebar
            || self.library_chooser_visible
            || !window.is_window_active()
        {
            self.view_settings.sidebar_revealed = false;
        }
    }

    pub(super) fn move_sidebar_pointer(&mut self, x: f32, width: f32, cx: &mut Context<Self>) {
        if !self.library_state.preferences().auto_hide_sidebar {
            return;
        }
        let revealed = sidebar_at_pointer(self.view_settings.sidebar_revealed, x, width);
        if revealed != self.view_settings.sidebar_revealed {
            self.view_settings.sidebar_revealed = revealed;
            cx.notify();
        }
    }

    pub(super) fn render_view_settings_trigger(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        self.chrome_button("menu", "View settings")
            .track_focus(&self.view_settings.trigger)
            .tab_index(0)
            .focus(|button| button.bg(rgb(RAISED)))
            .on_click(cx.listener(|this, _, window, cx| {
                if !this.close_view_settings(window, cx) {
                    this.view_settings.open = true;
                    this.view_settings.menu.focus(window, cx);
                    cx.notify();
                }
            }))
    }

    pub(super) fn close_view_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.view_settings.open {
            return false;
        }
        self.view_settings.open = false;
        self.view_settings.trigger.focus(window, cx);
        cx.notify();
        true
    }

    pub(super) fn render_view_settings(&self, cx: &mut Context<Self>) -> Div {
        let preferences = self.library_state.preferences();
        let available = self.client.is_some();
        let interface = settings_section("Interface")
            .child(
                setting(
                    "view-sidebar",
                    "Sidebar",
                    !self.sidebar_collapsed(),
                    available,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if available {
                        this.toggle_sidebar(cx);
                    }
                })),
            )
            .child(self.view_setting(
                "view-auto-hide",
                "Auto-hide sidebar",
                preferences.auto_hide_sidebar,
                || UpdateViewPreference::ToggleAutoHideSidebar,
                cx,
            ));
        let tabs = settings_section("Sidebar tabs").children(SIDEBAR_TABS.map(|(id, label)| {
            self.view_setting(
                id,
                label,
                self.sidebar_tab_visible(id),
                move || UpdateViewPreference::ToggleNavigationTab(id.to_owned()),
                cx,
            )
        }));
        let notes = settings_section("Notes")
            .child(self.view_setting(
                "view-reading-progress",
                "Reading progress",
                preferences.reading_progress,
                || UpdateViewPreference::ToggleReadingProgress,
                cx,
            ))
            .child(self.view_setting(
                "view-note-outline",
                "On this page",
                preferences.table_of_contents,
                || UpdateViewPreference::ToggleTableOfContents,
                cx,
            ));
        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_end()
            .items_start()
            .pt(px(48.))
            .pr_4()
            .child(
                div()
                    .id("view-settings-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.close_view_settings(window, cx);
                        }),
                    ),
            )
            .child(
                div()
                    .id("view-settings")
                    .occlude()
                    .track_focus(&self.view_settings.menu)
                    .tab_index(0)
                    .tab_stop(false)
                    .on_action(cx.listener(|_, _: &OpenSelected, _, cx| cx.stop_propagation()))
                    .w(px(320.))
                    .max_w(gpui::relative(0.94))
                    .max_h(gpui::relative(0.84))
                    .overflow_y_scroll()
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(NAV))
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("View settings"),
                    )
                    .child(
                        settings_section("Library")
                            .child(
                                setting_row("view-switch-library", "Switch library").on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.close_view_settings(window, cx);
                                        this.show_library_chooser(cx);
                                    }),
                                ),
                            )
                            .when(self.library_state.snapshot().is_some(), |section| {
                                section.child(
                                    setting_row("view-knowledge-insights", "Knowledge Insights")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.close_view_settings(window, cx);
                                            this.follow_reader_route(
                                                Route::KnowledgeInsights,
                                                None,
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                            }),
                    )
                    .child(interface)
                    .child(tabs)
                    .child(notes)
                    .child(settings_section("Help").child(
                        setting_row("view-markdown-help", "Markdown help").on_click(cx.listener(
                            |this, _, window, cx| {
                                this.close_view_settings(window, cx);
                                this.follow_reader_route(
                                    Route::Note(markdown_help::NOTE_ID.into()),
                                    None,
                                    window,
                                    cx,
                                );
                            },
                        )),
                    ))
                    .child(
                        settings_section("Shortcuts")
                            .child(shortcut_row("Search", "⌘ / Ctrl + K"))
                            .child(shortcut_row("Sidebar", "⌘ / Ctrl + B"))
                            .child(shortcut_row("Castle AI", "⌘ / Ctrl + Shift + B"))
                            .child(shortcut_row("Focus sidebar", "F6"))
                            .child(shortcut_row("Move focus region", "⇧ + ← / →")),
                    ),
            )
    }

    fn view_setting(
        &self,
        id: &'static str,
        label: &'static str,
        checked: bool,
        update: impl Fn() -> UpdateViewPreference + 'static,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let available = self.client.is_some();
        setting(id, label, checked, available).on_click(cx.listener(move |this, _, _, cx| {
            if available {
                this.update_preference(update(), cx);
            }
        }))
    }
}

fn sidebar_at_pointer(revealed: bool, x: f32, width: f32) -> bool {
    if width <= 760. {
        return revealed;
    }
    x <= 24. || (revealed && x <= SIDEBAR_WIDTH)
}

fn settings_section(label: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .flex_none()
        .child(div().text_xs().text_color(rgb(MUTED)).child(label))
}

fn shortcut_row(label: &'static str, keys: &'static str) -> Div {
    div()
        .flex()
        .justify_between()
        .gap_2()
        .px_2()
        .py_1()
        .text_sm()
        .child(label)
        .child(div().text_xs().text_color(rgb(MUTED)).child(keys))
}

fn setting_row(id: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .tab_index(0)
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .px_2()
        .py_1()
        .text_sm()
        .rounded_sm()
        .hover(|row| row.bg(rgb(HOVER)))
        .focus(|row| row.bg(rgb(ACTIVE)))
        .child(label)
}

fn setting(id: &'static str, label: &'static str, checked: bool, available: bool) -> Stateful<Div> {
    setting_row(id, label)
        .tab_stop(available)
        .when(!available, |row| {
            row.cursor_default().text_color(rgb(MUTED))
        })
        .child(
            div()
                .text_xs()
                .text_color(rgb(if checked { ACCENT_HOVER } else { MUTED }))
                .child(if checked { "On" } else { "Off" }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_reveals_from_the_edge_and_hides_beyond_its_bounds() {
        assert!(sidebar_at_pointer(false, 24., 1_000.));
        assert!(!sidebar_at_pointer(false, 25., 1_000.));
        assert!(sidebar_at_pointer(true, SIDEBAR_WIDTH, 1_000.));
        assert!(!sidebar_at_pointer(true, SIDEBAR_WIDTH + 1., 1_000.));
        assert!(!sidebar_at_pointer(false, 0., 760.));
    }
}

use castle_runtime::UpdateViewPreference;
use gpui::{
    Context, Div, FocusHandle, FontWeight, MouseButton, SharedString, Stateful, Window, div,
    prelude::*, px, rgb,
};

use super::{
    CastleApp,
    actions::OpenSelected,
    markdown_help,
    sidebar::sidebar_overlaps,
    top_bar::{TOP_BAR_HEIGHT, top_bar_inset},
};
use crate::{route::Route, theme::*};

pub(super) struct ViewSettings {
    pub(super) open: bool,
    pub(super) sidebar_revealed: bool,
    /// The window has no room for a sidebar beside the page.
    pub(super) narrow: bool,
    trigger: FocusHandle,
    menu: FocusHandle,
}

impl ViewSettings {
    pub(super) fn new(cx: &mut Context<CastleApp>) -> Self {
        Self {
            open: false,
            sidebar_revealed: false,
            narrow: false,
            trigger: cx.focus_handle(),
            menu: cx.focus_handle(),
        }
    }

    pub(super) fn trigger(&self) -> &FocusHandle {
        &self.trigger
    }
}

impl CastleApp {
    pub(super) fn sync_view_settings(&mut self, window: &Window) {
        if self.search_palette.is_some() || self.library_chooser_visible {
            self.view_settings.open = false;
        }
        let narrow = !self.on_phone() && sidebar_overlaps(window.viewport_size().width.into());
        let resized = std::mem::replace(&mut self.view_settings.narrow, narrow) != narrow;
        let auto_hidden =
            self.library_state.preferences().auto_hide_sidebar && window.is_window_active();
        if resized || self.library_chooser_visible || !(narrow || auto_hidden) {
            self.view_settings.sidebar_revealed = false;
        }
    }

    pub(super) fn toggle_view_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.close_view_settings(window, cx) {
            self.view_settings.open = true;
            self.view_settings.menu.focus(window, cx);
            cx.notify();
        }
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

    pub(super) fn render_view_settings(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let preferences = self.library_state.preferences();
        let available = self.client.is_some();
        let interface = settings_section("Interface")
            .when_some(self.sidebar_app(), |section, app| {
                section.child(
                    setting(
                        "view-sidebar",
                        format!("Show sidebar in {}", app.label()),
                        self.sidebar_visible(),
                        available,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if available {
                            this.toggle_sidebar(cx);
                        }
                    })),
                )
            })
            .child(self.view_setting(
                "view-auto-hide",
                "Auto-hide sidebar",
                preferences.auto_hide_sidebar,
                || UpdateViewPreference::ToggleAutoHideSidebar,
                cx,
            ));
        let cloud = if self.cloud_label.is_empty() {
            "Not connected"
        } else {
            self.cloud_label.as_str()
        };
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
            .items_start()
            .pt(px(TOP_BAR_HEIGHT + 4.))
            .pl(px(top_bar_inset(window)))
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
                            .child("Settings"),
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
                            .child(
                                setting_row("view-cloud", "Cloud projects")
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_xs()
                                            .text_color(rgb(MUTED))
                                            .child(cloud.to_owned()),
                                    )
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.close_view_settings(window, cx);
                                        this.show_cloud(cx);
                                    })),
                            )
                            .when(
                                self.library_state.snapshot().is_some() && self.client.is_some(),
                                |section| {
                                    section.child(setting_row("open-trash", "Trash").on_click(
                                        cx.listener(|this, _, window, cx| {
                                            this.close_view_settings(window, cx);
                                            this.show_trash(cx);
                                        }),
                                    ))
                                },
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

fn setting_row(id: &'static str, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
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
        .child(label.into())
}

fn setting(
    id: &'static str,
    label: impl Into<SharedString>,
    checked: bool,
    available: bool,
) -> Stateful<Div> {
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

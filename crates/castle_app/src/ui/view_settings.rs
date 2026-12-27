use castle_runtime::UpdateViewPreference;
use gpui::{Context, Div, FocusHandle, FontWeight, SharedString, Window, div, prelude::*, px, rgb};

use gpui_kit::component::{Disableable, Selectable, button::Button, popover::Popover};

use super::{
    CastleApp,
    actions::OpenSelected,
    controls::{switch, toolbar_button},
    icons::{ProjectIcon, motion},
    markdown_help,
    sidebar::{SidebarMotion, sidebar_overlaps},
};
use crate::{route::Route, theme::*};

pub(super) struct ViewSettings {
    pub(super) open: bool,
    choosing_icon: bool,
    pub(super) sidebar_revealed: bool,
    pub(super) sidebar_motion: SidebarMotion,
    /// The window has no room for a sidebar beside the page.
    pub(super) narrow: bool,
    trigger: FocusHandle,
}

impl ViewSettings {
    pub(super) fn new(cx: &mut Context<CastleApp>) -> Self {
        Self {
            open: false,
            choosing_icon: false,
            sidebar_revealed: false,
            sidebar_motion: SidebarMotion::default(),
            narrow: false,
            trigger: cx.focus_handle(),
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
        if !self.view_settings.open {
            self.view_settings.choosing_icon = false;
        }
        let narrow = !self.on_phone() && sidebar_overlaps(window.viewport_size().width.into());
        let resized = std::mem::replace(&mut self.view_settings.narrow, narrow) != narrow;
        let auto_hidden =
            self.library_state.preferences().auto_hide_sidebar && window.is_window_active();
        if resized || self.library_chooser_visible || !(narrow || auto_hidden) {
            self.view_settings.sidebar_revealed = false;
        }
    }

    pub(super) fn settings_popover(
        &self,
        trigger: Button,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Popover {
        Popover::new("view-settings")
            .trigger(trigger)
            .open(self.view_settings.open)
            .appearance(false)
            .offset(px(15.))
            .on_open_change(cx.listener(|this, open: &bool, window, cx| {
                if *open {
                    this.view_settings.open = true;
                    cx.notify();
                } else {
                    this.close_view_settings(window, cx);
                }
            }))
            .when(self.view_settings.open, |popup| {
                popup.child(self.render_view_settings(window, cx))
            })
    }

    pub(super) fn close_view_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.view_settings.open {
            return;
        }
        self.view_settings.open = false;
        self.view_settings.trigger.focus(window, cx);
        cx.notify();
    }

    pub(super) fn search_model_setting(&self, cx: &mut Context<Self>) -> Option<Div> {
        let enabled = self.launcher.semantic_search()?;
        let description = if self.client.is_some() {
            "Chat can find notes by meaning on this device. Applies on next project open. Downloads about 465 MiB once."
        } else {
            "Chat can find notes by meaning on this device. Optional download of about 465 MiB. Keyword search works without it."
        };
        Some(
            div()
                .flex_none()
                .child(setting(
                    "semantic-search",
                    "Semantic search for chat",
                    enabled,
                    !self.switching_library,
                    cx.listener(|this, checked, _, cx| {
                        if let Err(error) = this.launcher.set_semantic_search(*checked) {
                            this.show_context_feedback(
                                format!("Could not save search settings. {error}"),
                                cx,
                            );
                        }
                        cx.notify();
                    }),
                ))
                .child(
                    div()
                        .px_2()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child(description),
                ),
        )
    }

    fn render_view_settings(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let preferences = self.library_state.preferences();
        let available = self.client.is_some();
        let interface = settings_section("Interface")
            .when_some(self.sidebar_app(), |section, app| {
                section.child(setting(
                    "view-sidebar",
                    format!("Show sidebar in {}", app.label()),
                    self.sidebar_visible(),
                    available,
                    cx.listener(|this, _: &bool, _, cx| this.toggle_sidebar(cx)),
                ))
            })
            .child(self.view_setting(
                "view-auto-hide",
                "Auto-hide sidebar",
                preferences.auto_hide_sidebar,
                || UpdateViewPreference::ToggleAutoHideSidebar,
                cx,
            ))
            .child(setting(
                "view-attrea",
                "Show Attrea",
                self.attrea.enabled,
                true,
                cx.listener(|this, enabled: &bool, _, cx| this.set_attrea(*enabled, cx)),
            ));
        let cloud = self.project_cloud.label().unwrap_or("Not connected");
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
            .id("settings-panel")
            .on_action(cx.listener(|_, _: &OpenSelected, _, cx| cx.stop_propagation()))
            .w(px(320.))
            .max_w(window.viewport_size().width * 0.94)
            .max_h(window.viewport_size().height * 0.84)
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
                settings_section("Project")
                    .child(self.project_icon_setting(cx))
                    .child(
                        setting_row("view-switch-library", "Switch project").on_click(cx.listener(
                            |this, _, window, cx| {
                                this.close_view_settings(window, cx);
                                this.show_library_chooser(cx);
                            },
                        )),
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
                            section.child(setting_row("open-trash", "Trash").on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.close_view_settings(window, cx);
                                    this.show_trash(cx);
                                },
                            )))
                        },
                    )
                    .when(self.library_state.snapshot().is_some(), |section| {
                        section.child(
                            setting_row("view-knowledge-insights", "Knowledge Insights").on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.close_view_settings(window, cx);
                                    this.follow_reader_route(
                                        Route::KnowledgeInsights,
                                        None,
                                        window,
                                        cx,
                                    );
                                }),
                            ),
                        )
                    }),
            )
            .child(interface)
            .child(notes)
            .when(super::dictation::available(), |view| {
                let p = self.dictation.preferences;
                view.child(settings_section("Dictation")
                    .child(setting_row("dictation-language", "Language").child(p.language_label())
                        .on_click(cx.listener(|this, _, _, cx| this.cycle_language(cx))))
                    .child(setting_row("dictation-shortcut", "Keyboard shortcut").child(p.shortcut())
                        .on_click(cx.listener(|this, _, _, cx| this.cycle_shortcut(cx))))
                    .child(setting("dictation-terms", "Use project names in Agents", p.agent_terms, true,
                        cx.listener(|this, checked, _, cx| this.change_dictation(|p| p.agent_terms = *checked, cx))))
                    .child(setting("dictation-clean", "Remove “um” and “uh” in Agents", p.clean_fillers, true,
                        cx.listener(|this, checked, _, cx| this.change_dictation(|p| p.clean_fillers = *checked, cx))))
                    .child(div().px_2().text_xs().text_color(rgb(MUTED))
                        .child("Tap to start or stop. Hold to talk. Speech models download on first use.")))
            })
            .children(self.search_model_setting(cx))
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
                    .when(cfg!(target_os = "macos"), |section| {
                        section
                            .child(shortcut_row("New note", "⌘N"))
                            .child(shortcut_row("Settings", "⌘,"))
                            .child(shortcut_row("Search", "⌘K"))
                            .child(shortcut_row("Sidebar", "⌘B"))
                            .child(shortcut_row("Castle AI", "⇧⌘B"))
                    })
                    .when(!cfg!(target_os = "macos"), |section| {
                        section
                            .child(shortcut_row("Search", "Ctrl + K"))
                            .child(shortcut_row("Sidebar", "Ctrl + B"))
                            .child(shortcut_row("Castle AI", "Ctrl + Shift + B"))
                    })
                    .child(shortcut_row("Focus sidebar", "F6"))
                    .child(shortcut_row("Move focus region", "⇧ + ← / →")),
            )
            .map(|menu| super::motion::popover("settings-in", menu))
    }

    fn project_icon_setting(&self, cx: &mut Context<Self>) -> Div {
        let current = self.project_icon();
        let expanded = self.view_settings.choosing_icon;
        let disabled = self.client.is_none() || self.switching_library;
        let trigger = setting_row("view-project-icon", "Project icon")
            .accessibility_label(format!("Project icon, {}", current.label))
            .aria_expanded(expanded)
            .disabled(disabled)
            .child(current.render(TEXT_SECONDARY))
            .child(motion::disclosure(expanded, 14, MUTED))
            .on_click(cx.listener(|this, _, _, cx| {
                this.view_settings.choosing_icon = !this.view_settings.choosing_icon;
                cx.notify();
            }));
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(trigger)
            .when(expanded, |row| {
                let choices = ProjectIcon::ALL.into_iter().map(|item| {
                    let selected = item.key == current.key;
                    let id = SharedString::from(format!("project-icon-{}", item.key));
                    toolbar_button(id.clone())
                        .debug_selector(move || id.to_string())
                        .size(px(44.))
                        .p_0()
                        .rounded(px(6.))
                        .accessibility_label(item.label)
                        .tooltip(item.label)
                        .disabled(disabled)
                        .selected(selected)
                        .toggled(selected)
                        .when(selected, |button| {
                            button.border_1().border_color(rgb(ACCENT)).bg(rgb(ACTIVE))
                        })
                        .child(item.render(if selected {
                            ACCENT_HOVER
                        } else {
                            TEXT_SECONDARY
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.update_preference(
                                UpdateViewPreference::ProjectIcon(item.key.into()),
                                cx,
                            );
                        }))
                });
                row.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_center()
                        .gap_1()
                        .children(choices),
                )
            })
    }

    fn view_setting(
        &self,
        id: &'static str,
        label: &'static str,
        checked: bool,
        update: impl Fn() -> UpdateViewPreference + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        setting(
            id,
            label,
            checked,
            self.client.is_some(),
            cx.listener(move |this, _: &bool, _, cx| {
                this.update_preference(update(), cx);
            }),
        )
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

fn setting_row(id: &'static str, label: &'static str) -> Button {
    toolbar_button(id)
        .debug_selector(move || id.into())
        .accessibility_label(label)
        .w_full()
        .child(div().flex_1().child(label))
}

fn setting(
    id: &'static str,
    label: impl Into<SharedString>,
    checked: bool,
    available: bool,
    on_change: impl Fn(&bool, &mut Window, &mut gpui::App) + 'static,
) -> Div {
    div()
        .debug_selector(move || id.into())
        .px_2()
        .py_1()
        .rounded_sm()
        .when(available, |row| row.hover(|style| style.bg(rgb(HOVER))))
        .child(
            switch(id, label, checked)
                .disabled(!available)
                .on_change(on_change),
        )
}

use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Section {
    Project,
    Dictation,
    #[cfg(target_os = "macos")]
    Controller,
}

impl Section {
    fn title(self) -> &'static str {
        match self {
            Self::Project => "Project",
            Self::Dictation => "Dictation",
            #[cfg(target_os = "macos")]
            Self::Controller => "Controller",
        }
    }
}

impl CastleApp {
    pub(in crate::ui) fn settings_overlay(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let layer = div().absolute().inset_0().occlude();
        let Some(active) = self.view_settings.modal else {
            return layer.into_any_element();
        };
        let content = match active {
            Section::Project => self.project_settings(cx),
            Section::Dictation => self.dictation_settings(cx),
            #[cfg(target_os = "macos")]
            Section::Controller => self.controller_settings(cx),
        };
        let tabs = [
            ("settings-project", Section::Project),
            ("settings-dictation", Section::Dictation),
            #[cfg(target_os = "macos")]
            ("settings-controller", Section::Controller),
        ]
        .into_iter()
        .filter(|(_, section)| {
            *section != Section::Dictation || super::super::dictation::available()
        })
        .map(|(id, section)| {
            let selected = active == section;
            toolbar_button(id)
                .debug_selector(move || id.into())
                .h(self.metrics().sidebar_row)
                .px_3()
                .label(section.title())
                .selected(selected)
                .toggled(selected)
                .when(selected, |tab| {
                    tab.bg(rgb(ACTIVE)).text_color(rgb(ACCENT_HOVER))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.view_settings.modal = Some(section);
                    cx.notify();
                }))
        });
        let panel = div()
            .id("settings-modal")
            .debug_selector(|| "settings-modal".into())
            .role(Role::Dialog)
            .aria_label("Settings")
            .tab_group()
            .track_focus(&self.view_settings.dialog_focus)
            .on_action(cx.listener(|_, _: &OpenSelected, _, cx| cx.stop_propagation()))
            .occlude()
            .w(px(560.))
            .max_w(window.viewport_size().width * 0.94)
            .h(px(match active {
                #[cfg(target_os = "macos")]
                Section::Controller => 512.,
                Section::Project | Section::Dictation => 408.,
            }))
            .max_h(window.viewport_size().height * 0.9)
            .rounded_xl()
            .overflow_hidden()
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .px_5()
                    .pt_4()
                    .pb_3()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Settings"),
                    )
                    .child(
                        toolbar_button("settings-close")
                            .debug_selector(|| "settings-close".into())
                            .size(self.metrics().sidebar_row)
                            .p_0()
                            .accessibility_label("Close settings")
                            .child(icon("cross", 16, MUTED))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_view_settings(window, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .id("settings-sections")
                    .flex()
                    .flex_none()
                    .overflow_x_scroll()
                    .px_5()
                    .pb_3()
                    .gap_1()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .children(tabs),
            )
            .child(
                div()
                    .id(active.title())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .child(
                        div()
                            .rounded_lg()
                            .bg(rgb(RAISED))
                            .border_1()
                            .border_color(rgb(LINE_SOFT))
                            .p_2()
                            .child(content),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .px_5()
                    .pb_4()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(concat!("Castle ", env!("CARGO_PKG_VERSION"))),
            );
        deferred(
            layer
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id("settings-backdrop")
                        .absolute()
                        .inset_0()
                        .bg(rgba(0x000000a8))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.close_view_settings(window, cx)),
                        ),
                )
                .child(panel),
        )
        .with_priority(90)
        .into_any_element()
    }

    fn dictation_settings(&self, cx: &mut Context<Self>) -> Div {
        let p = self.dictation.preferences;
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                setting_row("dictation-language", "Language")
                    .h(self.metrics().sidebar_row)
                    .child(value(p.language_label()))
                    .child(icon("exchange", 14, MUTED))
                    .on_click(cx.listener(|this, _, _, cx| this.cycle_language(cx))),
            )
            .child(divider())
            .child(
                setting_row("dictation-shortcut", "Keyboard shortcut")
                    .h(self.metrics().sidebar_row)
                    .child(value(p.shortcut()))
                    .child(icon("exchange", 14, MUTED))
                    .on_click(cx.listener(|this, _, _, cx| this.cycle_shortcut(cx))),
            )
            .child(
                div().p_2().text_sm().text_color(rgb(MUTED)).child(
                    "Tap to start or stop. Hold to talk. Speech models download on first use.",
                ),
            )
    }
}

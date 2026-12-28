//! The settings, as a small wall in front of the page.

use gpui::Corners;

use super::*;
use crate::ui::{
    brick::{self, Glitch, Place},
    controls::{choice_button, glyph_button, view_switcher},
    panel::edge,
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Section {
    Project,
    Motion,
    Dictation,
    #[cfg(target_os = "macos")]
    Controller,
}

impl Section {
    fn title(self) -> &'static str {
        match self {
            Self::Project => "Project",
            Self::Motion => "Motion",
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
        let height = self.metrics().course;
        let content = match active {
            Section::Project => self.project_settings(height, cx),
            Section::Motion => self.motion_settings(cx),
            Section::Dictation => self.dictation_settings(height, cx),
            #[cfg(target_os = "macos")]
            Section::Controller => self.controller_settings(cx),
        };
        let sections = [
            ("settings-project", Section::Project),
            ("settings-motion", Section::Motion),
            ("settings-dictation", Section::Dictation),
            #[cfg(target_os = "macos")]
            ("settings-controller", Section::Controller),
        ]
        .into_iter()
        .filter(|(_, section)| {
            *section != Section::Dictation || super::super::dictation::available()
        });
        let corners = |corners: Corners<Pixels>| self.brick.stone(None).corners(corners);
        let inner = Corners::all(brick::CORNER);
        let outer = brick::OUTER_CORNER;
        let close = glyph_button("settings-close", "cross", "Close settings", false, cx)
            .on_click(cx.listener(|this, _, window, cx| this.close_view_settings(window, cx)));
        let top = div()
            .flex()
            .flex_none()
            .h(self.metrics().course)
            .gap(px(brick::GAP))
            .child(
                self.brick
                    .slab_of(corners(Corners {
                        top_left: outer,
                        ..inner
                    }))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .px(px(15.))
                    .child(words("Settings")),
            )
            .children(sections.map(|(id, section)| self.settings_tab(id, section, active, cx)))
            .child(
                self.brick
                    .slab_of(corners(Corners {
                        top_right: outer,
                        ..inner
                    }))
                    .child(close),
            );
        let page = self
            .brick
            .slab_of(corners(Corners {
                bottom_left: outer,
                bottom_right: outer,
                ..inner
            }))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .id(active.title())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(menu_rows().child(content)),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(15.))
                    .pb(px(12.))
                    .text_size(px(12.5))
                    .text_color(rgb(STILL))
                    .child(concat!("Castle ", env!("CARGO_PKG_VERSION"))),
            );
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
                Section::Project | Section::Motion | Section::Dictation => 408.,
            }))
            .max_h(window.viewport_size().height * 0.9)
            .rounded(outer)
            .bg(rgb(brick::GROUND))
            .shadow(vec![edge()])
            .flex()
            .flex_col()
            .gap(px(brick::GAP))
            .child(top)
            .child(page);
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
                        .bg(rgba(DIMMED_PAGE))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.close_view_settings(window, cx)),
                        ),
                )
                .child(super::super::motion::popover("settings-modal-in", panel)),
        )
        .with_priority(90)
        .into_any_element()
    }

    /// One of the sections, on a stone of its own. The white is on the open one.
    fn settings_tab(
        &self,
        id: &'static str,
        section: Section,
        active: Section,
        cx: &mut Context<Self>,
    ) -> Div {
        let selected = active == section;
        let place = Place::Choice(id.into());
        let on_white = selected && self.brick.is_on(&place);
        let color = match (on_white, selected) {
            (true, _) => brick::INK,
            (_, true) => TEXT,
            _ => QUIET,
        };
        let stone = self.brick.stone(selected.then_some(place));
        self.brick
            .slab_of(stone.base(if selected { brick::SELECTED } else { 0. }))
            .flex_none()
            .child(
                stone_button(id, cx)
                    .debug_selector(move || id.into())
                    .accessibility_label(section.title())
                    .selected(selected)
                    .toggled(selected)
                    .when(selected, |tab| tab.bg(gpui::transparent_black()))
                    .child(words(section.title()).text_color(rgb(color)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.view_settings.modal = Some(section);
                        cx.notify();
                    })),
            )
    }

    pub(in crate::ui) fn motion_settings(&self, cx: &mut Context<Self>) -> Div {
        let current = Glitch::current(cx);
        let reduced = cx.reduce_motion();
        let buttons = Glitch::ALL.map(|choice| {
            let label = choice.label();
            choice_button(("glitch", choice as usize), label, current == choice, cx)
                .debug_selector(move || format!("glitch-{label}"))
                .disabled(reduced)
                .on_click(cx.listener(move |app, _, _, cx| app.set_glitch(choice, cx)))
        });
        let help = if reduced {
            "Reduce Motion is on. Castle will use your saved setting when you turn it off."
        } else {
            "Choose how much the castle and selection break into strips. Off keeps movement smooth and removes the color trails."
        };
        div()
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(words("Glitch"))
            .child(view_switcher(self, "glitch", current as usize, buttons))
            .child(
                div()
                    .text_size(px(UI_SIZE))
                    .line_height(px(UI_LINE))
                    .text_color(rgb(QUIET))
                    .child(help),
            )
    }

    fn dictation_settings(&self, height: Pixels, cx: &mut Context<Self>) -> Div {
        let p = self.dictation.preferences;
        div()
            .flex()
            .flex_col()
            .child(
                setting_row("dictation-language", "Language", height, cx)
                    .child(name("Language"))
                    .child(value(p.language_label()))
                    .on_click(cx.listener(|this, _, _, cx| this.cycle_language(cx))),
            )
            .child(
                setting_row("dictation-shortcut", "Keyboard shortcut", height, cx)
                    .child(name("Keyboard shortcut"))
                    .child(value(p.shortcut()))
                    .on_click(cx.listener(|this, _, _, cx| this.cycle_shortcut(cx))),
            )
            .child(joint())
            .child(
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .text_size(px(UI_SIZE))
                    .line_height(px(UI_LINE))
                    .text_color(rgb(MUTED))
                    .child(
                        "Tap to start or stop. Hold to talk. Speech models download on first use.",
                    ),
            )
    }
}

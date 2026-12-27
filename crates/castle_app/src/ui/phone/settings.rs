//! The iPhone Settings tab: inset grouped cards of app and library options,
//! in the style of iOS's own Settings.
//!
//! Each card is a [`Section`] of [`Row`]s. A new option is one more row in a
//! section, or one more section in [`CastleApp::phone_settings_sections`].

use castle_runtime::{AppSnapshot, UpdateViewPreference};
use gpui::{
    AnyElement, ClickEvent, Context, Div, ElementId, FontWeight, Hsla, SharedString, Stateful,
    Window, div, prelude::*, px, rgb, rgba,
};
use gpui_kit::component::{Disableable, switch::Switch};

use super::{TopBar, navigation::MoreMenu, tab_bar_clearance};
use crate::{
    route::Route,
    theme::*,
    ui::{
        CastleApp,
        icons::{icon, row_icon},
        markdown_help,
    },
};

const ROW_HEIGHT: f32 = 50.;
const TILE: f32 = 30.;

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static>;

/// A titled card of rows, with an optional note beneath it.
struct Section {
    title: &'static str,
    rows: Vec<AnyElement>,
    footer: Option<SharedString>,
}

impl Section {
    fn new(title: &'static str) -> Self {
        Self {
            title,
            rows: Vec::new(),
            footer: None,
        }
    }

    fn row(mut self, row: impl IntoElement) -> Self {
        self.rows.push(row.into_any_element());
        self
    }

    fn footer(mut self, footer: impl Into<SharedString>) -> Self {
        self.footer = Some(footer.into());
        self
    }
}

/// One line of a card: a tinted icon tile, a label, and whatever trails it.
#[derive(IntoElement)]
struct Row {
    id: ElementId,
    icon: &'static str,
    tint: u32,
    label: SharedString,
    value: Option<SharedString>,
    trailing: Option<AnyElement>,
    on_click: Option<ClickHandler>,
}

impl Row {
    fn new(
        id: impl Into<ElementId>,
        icon: &'static str,
        tint: u32,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            icon,
            tint,
            label: label.into(),
            value: None,
            trailing: None,
            on_click: None,
        }
    }

    /// Muted text before the trailing control, such as the current choice.
    fn value(mut self, value: impl Into<SharedString>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// A control at the row's end, such as a switch, in place of a chevron.
    fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing = Some(trailing.into_any_element());
        self
    }

    /// Makes the row open something; it shows a chevron unless it trails a
    /// control of its own.
    fn on_click(
        mut self,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(on_click));
        self
    }
}

impl RenderOnce for Row {
    fn render(self, _: &mut Window, _: &mut gpui::App) -> impl IntoElement {
        let tappable = self.on_click.is_some();
        let chevron =
            (tappable && self.trailing.is_none()).then(|| icon("chevron-right", 16, LINE));
        div()
            .id(self.id)
            .h(px(ROW_HEIGHT))
            .pl_3()
            .pr_3()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_none()
                    .size(px(TILE))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba((self.tint << 8) | 0x29))
                    .child(row_icon(self.icon, self.tint)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(TEXT))
                    .child(self.label),
            )
            .children(self.value.map(|value| {
                div()
                    .flex_shrink(1.)
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(rgb(MUTED))
                    .child(value)
            }))
            .children(self.trailing)
            .children(chevron)
            .when_some(self.on_click, |row, on_click| {
                row.cursor_pointer()
                    .active(|row| row.bg(rgb(HOVER)))
                    .on_click(on_click)
            })
    }
}

impl CastleApp {
    pub(super) fn render_phone_settings(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        TopBar::new().over(
            div()
                .id("phone-settings")
                .min_h_0()
                .flex_1()
                .overflow_y_scroll()
                .pt(px(super::TOP_BAR_HEIGHT + 8.))
                .pb(tab_bar_clearance())
                .children(
                    self.phone_settings_sections(library, cx)
                        .into_iter()
                        .map(render_section),
                ),
        )
    }

    fn phone_settings_sections(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Vec<Section> {
        let project = &library.project_path;
        let library_name = project
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| project.display().to_string());
        let cloud = self.project_cloud.label().unwrap_or("Off").to_owned();
        let available = self.client.is_some();
        let preferences = self.library_state.preferences();
        vec![
            Section::new("Library")
                .row(
                    Row::new(
                        "settings-library",
                        self.project_icon().glyph(),
                        TEXT,
                        "Library",
                    )
                    .value(library_name),
                )
                .row(
                    Row::new(
                        "settings-switch-library",
                        "exchange",
                        ACCENT_HOVER,
                        "Switch Project",
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.show_library_chooser(cx))),
                )
                .row(
                    Row::new("settings-trash", "trash", MUTED, "Trash")
                        .on_click(cx.listener(|this, _, _, cx| this.show_trash(cx))),
                )
                .row(
                    Row::new("settings-cloud", "globe-network", 0x38bdf8, "Cloud Sync")
                        .value(cloud)
                        .on_click(cx.listener(|this, _, _, cx| this.show_cloud(cx))),
                ),
            Section::new("Interface").row(
                Row::new("settings-attrea", "chat", ACCENT_HOVER, "Show Attrea").trailing(
                    Switch::new("settings-attrea-switch")
                        .checked(self.attrea.enabled)
                        .accessibility_label("Show Attrea")
                        .color(Hsla::from(rgb(ACCENT)))
                        .on_change(cx.listener(|this, enabled: &bool, _, cx| {
                            this.set_attrea(*enabled, cx);
                        })),
                ),
            ),
            Section::new("Tab Bar")
                .row(
                    Row::new(
                        "settings-arrange-tabs",
                        "grid-view",
                        0xfbbf24,
                        "Arrange Tabs",
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.edit_phone_tabs_from_settings(window, cx)
                    })),
                )
                .footer("The first four tabs appear in the tab bar; the rest wait under More."),
            Section::new("Notes").row(
                Row::new(
                    "settings-reading-progress",
                    "timeline-line-chart",
                    0x4ade80,
                    "Reading Progress",
                )
                .trailing(
                    Switch::new("settings-reading-progress-switch")
                        .checked(preferences.reading_progress)
                        .accessibility_label("Reading Progress")
                        .color(Hsla::from(rgb(ACCENT)))
                        .disabled(!available)
                        .on_change(cx.listener(|this, _: &bool, _, cx| {
                            this.update_preference(UpdateViewPreference::ToggleReadingProgress, cx);
                        })),
                ),
            ),
            Section::new("Dictation")
                .row(
                    Row::new(
                        "settings-dictation-language",
                        "globe-network",
                        ACCENT_HOVER,
                        "Language",
                    )
                    .value(self.dictation.preferences.language_label().to_owned())
                    .on_click(cx.listener(|this, _, _, cx| this.cycle_language(cx))),
                )
                .footer("On-device speech models download on first use."),
            Section::new("Help").row(
                Row::new(
                    "settings-markdown-help",
                    "markdown",
                    0xa78bfa,
                    "Markdown Help",
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.follow_reader_route(
                        Route::Note(markdown_help::NOTE_ID.into()),
                        None,
                        window,
                        cx,
                    );
                })),
            ),
            Section::new("About").row(
                Row::new("settings-version", "properties", MUTED, "Version")
                    .value(env!("CARGO_PKG_VERSION")),
            ),
        ]
    }

    /// Opens the "More" menu's tab editor over the Settings tab.
    fn edit_phone_tabs_from_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        phone.more = Some(MoreMenu {
            editing: true,
            ..MoreMenu::default()
        });
        self.focus_shell(window, cx);
        cx.notify();
    }
}

fn render_section(section: Section) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!(
            "phone-settings-{}",
            section.title
        )))
        .pb_5()
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(30.))
                .px_8()
                .flex()
                .items_end()
                .pb_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(MUTED))
                .child(section.title.to_uppercase()),
        )
        .child(
            div()
                .mx_4()
                .flex()
                .flex_col()
                .overflow_hidden()
                .rounded(px(14.))
                .bg(rgb(PANEL))
                .children(section.rows.into_iter().enumerate().map(|(index, row)| {
                    div()
                        .when(index > 0, |row| {
                            // Inset past the leading tile, as in UIKit.
                            row.child(div().ml(px(12. + TILE + 12.)).h(px(1.)).bg(rgb(LINE_SOFT)))
                        })
                        .child(row)
                })),
        )
        .children(section.footer.map(|footer| {
            div()
                .px_8()
                .pt_2()
                .text_xs()
                .text_color(rgb(MUTED))
                .child(footer)
        }))
}

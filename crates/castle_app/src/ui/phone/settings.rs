//! The iPhone Settings tab groups app and library options into sections.
//!
//! Each card is a [`Section`] of [`Row`]s. A new option is one more row in a
//! section, or one more section in [`CastleApp::phone_settings_sections`].

use castle_runtime::AppSnapshot;
use gpui::{
    AnyElement, ClickEvent, Context, Div, FontWeight, SharedString, Stateful, Window, div,
    prelude::*, px, rgb,
};

use super::navigation::MoreMenu;
use crate::{
    route::Route,
    theme::*,
    ui::{
        CastleApp,
        brick::{self, Place},
        icons::{icon, row_icon},
        markdown_help,
    },
};

const ROW_HEIGHT: f32 = 50.;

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

/// One line of a card: an icon, a label, and whatever trails it.
#[derive(IntoElement)]
struct Row {
    id: &'static str,
    icon: &'static str,
    label: SharedString,
    value: Option<SharedString>,
    on_click: Option<ClickHandler>,
}

impl Row {
    fn new(id: &'static str, icon: &'static str, label: impl Into<SharedString>) -> Self {
        Self {
            id,
            icon,
            label: label.into(),
            value: None,
            on_click: None,
        }
    }

    /// Muted text showing the current value.
    fn value(mut self, value: impl Into<SharedString>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// Makes the row tappable and shows a chevron.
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
        let chevron = tappable.then(|| icon("chevron-right", 16, QUIET));
        div()
            .id(self.id)
            .debug_selector(move || self.id.into())
            .h(px(ROW_HEIGHT))
            .pl_3()
            .pr_3()
            .flex()
            .items_center()
            .gap_3()
            .when(tappable, |row| {
                row.role(gpui::Role::Button).aria_label(self.label.clone())
            })
            .child(row_icon(self.icon, QUIET))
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
        self.phone_bar("Settings", cx).over(
            div()
                .id("phone-settings")
                .min_h_0()
                .flex_1()
                .overflow_y_scroll()
                .children(
                    self.phone_settings_sections(library, cx)
                        .into_iter()
                        .map(|section| render_section(self, section)),
                ),
        )
    }

    fn phone_settings_sections(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Vec<Section> {
        let project = &library.project_path;
        let library_name = self
            .project_name()
            .map(str::to_owned)
            .or_else(|| {
                project
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| project.display().to_string());
        let cloud = self.project_cloud.label().unwrap_or("Off").to_owned();

        vec![
            Section::new("Project")
                .row(
                    Row::new("settings-library", self.project_icon().glyph(), "Library")
                        .value(library_name),
                )
                .row(
                    Row::new("settings-switch-library", "exchange", "Switch Project")
                        .on_click(cx.listener(|this, _, _, cx| this.show_library_chooser(cx))),
                )
                .row(
                    Row::new("settings-trash", "trash", "Trash")
                        .on_click(cx.listener(|this, _, _, cx| this.show_trash(cx))),
                )
                .row(
                    Row::new("settings-cloud", "globe-network", "Sync & devices")
                        .value(cloud)
                        .on_click(cx.listener(|this, _, _, cx| this.show_cloud(cx))),
                ),
            Section::new("Appearance").row(self.phone_motion_settings(cx)),
            Section::new("Tab Bar")
                .row(
                    Row::new("settings-arrange-tabs", "grid-view", "Arrange Tabs").on_click(
                        cx.listener(|this, _, window, cx| {
                            this.edit_phone_tabs_from_settings(window, cx)
                        }),
                    ),
                )
                .footer("Pin four tabs. Find the others under More."),
            Section::new("Dictation")
                .row(
                    Row::new("settings-dictation-language", "globe-network", "Language")
                        .value(self.dictation.preferences.language_label().to_owned())
                        .on_click(cx.listener(|this, _, _, cx| this.cycle_language(cx))),
                )
                .footer("On-device speech models download on first use."),
            Section::new("Help").row(
                Row::new("settings-markdown-help", "markdown", "Markdown Help").on_click(
                    cx.listener(|this, _, window, cx| {
                        this.follow_reader_route(
                            Route::Note(markdown_help::NOTE_ID.into()),
                            None,
                            window,
                            cx,
                        );
                    }),
                ),
            ),
            Section::new("About").row(
                Row::new("settings-version", "properties", "Version")
                    .value(env!("CARGO_PKG_VERSION")),
            ),
        ]
    }

    fn phone_motion_settings(&self, cx: &mut Context<Self>) -> Div {
        let open = self.phone.as_ref().is_some_and(|phone| phone.motion_open);
        let place = Place::Choice("phone-motion".into());
        let inks = self.brick.inks(&place);
        div()
            .flex()
            .flex_col()
            .gap(px(brick::GAP))
            .child(
                div()
                    .id("phone-motion")
                    .debug_selector(|| "phone-motion".into())
                    .relative()
                    .h(px(ROW_HEIGHT))
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .cursor_pointer()
                    .role(gpui::Role::Button)
                    .aria_label("Motion")
                    .child(self.brick.stone(open.then_some(place)))
                    .child(row_icon("time", inks.body))
                    .child(div().flex_1().text_color(rgb(inks.title)).child("Motion"))
                    .child(
                        div()
                            .text_color(rgb(inks.body))
                            .child(if cx.reduce_motion() {
                                "Reduced"
                            } else {
                                brick::Glitch::current(cx).label()
                            }),
                    )
                    .child(icon(
                        if open {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        },
                        16,
                        inks.body,
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(phone) = this.phone.as_mut() {
                            phone.motion_open = !phone.motion_open;
                        }
                        cx.notify();
                    })),
            )
            .when(open, |column| {
                column.child(self.brick.slab().child(self.motion_settings(cx)))
            })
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

fn render_section(app: &CastleApp, section: Section) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!(
            "phone-settings-{}",
            section.title
        )))
        .pb_2()
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(30.))
                .px_3()
                .flex()
                .items_end()
                .pb_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(MUTED))
                .child(section.title.to_uppercase()),
        )
        .gap(px(brick::GAP))
        .children(
            section
                .rows
                .into_iter()
                .map(|row| app.brick.slab().child(row)),
        )
        .children(section.footer.map(|footer| {
            div()
                .px_3()
                .pt_2()
                .text_xs()
                .text_color(rgb(MUTED))
                .child(footer)
        }))
}

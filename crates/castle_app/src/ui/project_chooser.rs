//! Pages in place of a project: the one to choose a project, the castle while
//! one opens, and the frame around the trash and the devices.

use std::{ops::Range, path::Path};

use castle_runtime::RecentLibrary;
use gpui::{
    AnyElement, Context, Corners, Div, FontWeight, SharedString, div, prelude::*, px, relative, rgb,
};
use gpui_kit::component::button::Button;

use super::{
    CastleApp, ProjectSave,
    brick::{CORNER, GAP, INK, OUTER_CORNER, Place},
    controls::{choice_button, primary_action, stone_button, words},
};
use crate::ui::elastic::ElasticScrollExt;
use crate::{route::Route, theme::*};

/// The least room for the castle above the projects.
const SKY: f32 = 300.;
/// The heights of a course of projects, and how many lie in one at most.
const FIRST_COURSE: (f32, usize) = (104., 3);
const NEXT_COURSE: (f32, usize) = (62., 4);
const NARROWEST: f32 = 210.;

/// The courses of recent projects on a page of this width.
fn courses(width: f32, projects: usize) -> Vec<(f32, Range<usize>)> {
    let fit = (((width + GAP) / (NARROWEST + GAP)) as usize).max(1);
    let mut wall = Vec::new();
    let mut next = 0;
    while next < projects {
        let (height, most) = if next == 0 { FIRST_COURSE } else { NEXT_COURSE };
        let end = (next + most.min(fit)).min(projects);
        wall.push((height, next..end));
        next = end;
    }
    wall
}

/// Where a project is kept, with the home folder the way people write it.
fn kept_at(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(inside) => format!("~/{}", inside.display()),
        None => path.display().to_string(),
    }
}

impl CastleApp {
    pub(super) fn render_library_chooser(
        &self,
        message: Option<&str>,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(panel) = &self.trash {
            return self.render_trash(panel, cx);
        }
        if let Some(panel) = &self.cloud {
            return self.render_cloud(panel, cx);
        }
        let open = self.library_state.snapshot().is_some();
        let title = if open {
            "Switch project"
        } else {
            "Welcome to Castle"
        };
        let message = message
            .unwrap_or("Castle keeps your notes and media together in one .castle project file.");
        let mut page = div()
            .id("library-chooser-page")
            .size_full()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .bg(rgb(CANVAS))
            .child(
                self.sky(title, message.to_owned(), None, false)
                    .min_h(px(SKY)),
            );
        for (height, range) in courses(width, self.recent_libraries.len()) {
            let stones = range.map(|index| self.recent_project(index, height, cx));
            let course = div().flex_none().h(px(height)).flex().gap(px(GAP));
            page = page.child(course.children(stones));
        }
        let action = |button: Button| self.on_stone(button.flex_1()).flex_1().min_w(px(150.));
        let browse = if cfg!(target_os = "ios") {
            "Open a copy from Files…"
        } else {
            "Open project…"
        };
        page.child(
            self.course()
                .child(action(
                    choice_button("new-project", "New project…", true, cx).on_click(
                        cx.listener(|app, _, _, cx| app.save_project_as(ProjectSave::Create, cx)),
                    ),
                ))
                .child(action(
                    choice_button("browse-library", browse, true, cx)
                        .on_click(cx.listener(|app, _, _, cx| app.choose_library(false, cx))),
                ))
                .child(action(
                    choice_button("open-cloud", "Sync & devices…", false, cx).on_click(
                        cx.listener(|app, _, _, cx| {
                            app.show_cloud(cx);
                            cx.notify();
                        }),
                    ),
                ))
                .child(action(
                    choice_button("import-recovery", "Import recovery archive…", false, cx)
                        .on_click(cx.listener(|app, _, _, cx| app.choose_library(true, cx))),
                )),
        )
        .when(open, |page| {
            page.child(
                self.course()
                    .child(action(
                        choice_button("add-project-media", "Add media…", false, cx)
                            .on_click(cx.listener(|app, _, _, cx| app.add_project_media(cx))),
                    ))
                    .child(action(
                        choice_button("save-project-copy", "Save a copy…", false, cx).on_click(
                            cx.listener(|app, _, _, cx| app.save_project_as(ProjectSave::Copy, cx)),
                        ),
                    ))
                    .child(action(
                        choice_button("cancel-library-chooser", "Cancel", false, cx)
                            .on_click(cx.listener(|app, _, _, cx| app.hide_library_chooser(cx))),
                    )),
            )
        })
        .elastic_scroll()
        .into_any_element()
    }

    /// A project that was open lately. It opens when it is clicked.
    fn recent_project(&self, index: usize, height: f32, cx: &mut Context<Self>) -> Div {
        let RecentLibrary {
            name,
            path,
            available,
            ..
        } = &self.recent_libraries[index];
        let (available, tall) = (*available, height == FIRST_COURSE.0);
        let home = std::env::var_os("HOME");
        let place = kept_at(path, home.as_ref().map(Path::new));
        let title = div()
            .w_full()
            .truncate()
            .text_color(rgb(if available { TEXT } else { STILL }))
            .map(|title| match tall {
                true => title
                    .font_family(HEAD_FONT)
                    .text_size(px(19.))
                    .line_height(px(24.)),
                false => title.font_weight(FontWeight::SEMIBOLD),
            })
            .child(name.clone());
        let about = div()
            .mt_auto()
            .w_full()
            .flex()
            .gap(px(8.))
            .text_size(px(12.5))
            .line_height(px(17.))
            .text_color(rgb(MUTED))
            .child(div().min_w_0().flex_1().truncate().child(place))
            .when(!available, |about| {
                about.child(div().text_color(rgb(DANGER)).child("Missing"))
            });
        let content = div()
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .items_start()
            .px(px(if tall { 18. } else { 14. }))
            .py(px(if tall { 14. } else { 10. }))
            .child(title)
            .child(about);
        let id = SharedString::from(format!("recent-library-{index}"));
        let stone = self.brick.slab().h_full().flex_1().min_w_0().flex();
        if !available {
            return stone.child(content);
        }
        let path = path.clone();
        stone.child(
            stone_button(id, cx)
                .accessibility_label(format!("Open {name}"))
                .flex_1()
                .min_w_0()
                .p_0()
                .child(content)
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.begin_library_switch(path.clone(), cx);
                })),
        )
    }

    /// The castle beside a few words, above a wall or alone on its page.
    fn sky(
        &self,
        title: &'static str,
        message: String,
        way_out: Option<Button>,
        restless: bool,
    ) -> Div {
        let phone = self.on_phone();
        div()
            .relative()
            .flex_1()
            .overflow_hidden()
            .child(self.brick.keep(restless))
            .child(
                div()
                    .absolute()
                    .left(px(22.))
                    .map(|words| match phone {
                        true => words.top(px(22.)).right(px(22.)),
                        false => words.bottom(px(22.)).w(relative(0.42)).max_w(px(440.)),
                    })
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(8.))
                    .child(
                        div()
                            .font_family(TITLE_FONT)
                            .text_size(px(28.))
                            .line_height(px(34.))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(23.))
                            .text_color(rgb(QUIET))
                            .child(message),
                    )
                    .children(way_out.map(|button| div().mt(px(6.)).child(button))),
            )
    }

    /// The castle in the middle of the page while a project opens.
    pub(super) fn render_opening(&self) -> AnyElement {
        div()
            .relative()
            .size_full()
            .child(self.brick.castle())
            .child(
                div()
                    .absolute()
                    .bottom(relative(0.12))
                    .w_full()
                    .px(px(22.))
                    .text_center()
                    .text_color(rgb(MUTED))
                    .child(self.library_state.status().to_owned()),
            )
            .into_any_element()
    }

    /// A page for a place that isn't there.
    pub(super) fn render_missing(
        &self,
        title: &'static str,
        message: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let home = primary_action("return-from-missing-route", "Go home", cx).on_click(
            cx.listener(|app, _, window, cx| {
                app.navigate(Route::library_root(), cx);
                app.focus_shell(window, cx);
            }),
        );
        self.sky(title, message.into(), Some(home), true)
            .size_full()
            .into_any_element()
    }

    /// A page in place of the project. Its name has the white, beside the
    /// `tools` it needs.
    pub(super) fn room(
        &self,
        id: &'static str,
        name: &'static str,
        about: impl IntoElement,
        tools: impl IntoIterator<Item = Button>,
        content: impl IntoElement,
    ) -> AnyElement {
        let place = Place::Choice(id.into());
        let ink = if self.brick.is_on(&place) { INK } else { TEXT };
        let title = self
            .brick
            .slab_of(self.brick.stone(Some(place)))
            .h(self.metrics().course)
            .flex_none()
            .flex()
            .items_center()
            .px(px(15.))
            .child(words(name).text_color(rgb(ink)));
        let corners = Corners {
            bottom_left: OUTER_CORNER,
            bottom_right: OUTER_CORNER,
            ..Corners::all(CORNER)
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .when(self.on_phone(), |page| page.p(px(GAP)))
            .child(
                self.course()
                    .child(title)
                    .child(
                        self.on_stone(div().truncate().text_color(rgb(MUTED)).child(about))
                            .flex_1()
                            .min_w(px(60.))
                            .px(px(15.)),
                    )
                    .children(tools.into_iter().map(|tool| self.on_stone(tool))),
            )
            .child(
                self.brick
                    .slab_of(self.brick.stone(None).back().corners(corners))
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id(id)
                            .debug_selector(move || id.into())
                            .size_full()
                            .px(px(22.))
                            .child(
                                div()
                                    .mx_auto()
                                    .w_full()
                                    .max_w(px(640.))
                                    .pt(px(26.))
                                    .pb(px(26.))
                                    .child(content),
                            )
                            .elastic_scroll(),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_lie_in_as_many_courses_as_they_need() {
        assert_eq!(courses(1_440., 0), []);
        assert_eq!(courses(1_440., 2), [(104., 0..2)]);
        assert_eq!(courses(1_440., 9), [(104., 0..3), (62., 3..7), (62., 7..9)]);
        assert_eq!(courses(375., 3), [(104., 0..1), (62., 1..2), (62., 2..3)]);
    }

    #[test]
    fn projects_below_the_home_folder_have_short_paths() {
        let home = Path::new("/Users/robin");
        let path = Path::new("/Users/robin/Documents/Field.castle");
        assert_eq!(kept_at(path, Some(home)), "~/Documents/Field.castle");
        let elsewhere = Path::new("/Volumes/Archive/Field.castle");
        assert_eq!(
            kept_at(elsewhere, Some(home)),
            "/Volumes/Archive/Field.castle"
        );
        assert_eq!(kept_at(path, None), "/Users/robin/Documents/Field.castle");
    }
}

//! The sidebar beside each app. The frame here owns its width, visibility and
//! rows; the app on screen supplies the contents from its own `sidebar` module.

mod motion;

use castle_runtime::UpdateViewPreference;
use gpui::{
    AnyElement, Context, Corners, Div, FontWeight, Role, SharedString, Stateful, Window, div,
    prelude::*, px, rgb, rgba,
};
use gpui_kit::{
    base::{Checkbox, CheckboxIndicator},
    component::{
        Disableable,
        button::{Button, ButtonVariants},
    },
};

pub(super) use motion::SidebarMotion;

use super::{
    CastleApp, actions,
    brick::{self, Place},
    icons::motion as glyph,
};
use crate::{route::Route, theme::*};

/// The sidebar and the gap to its left.
pub(super) const SIDEBAR_WIDTH: f32 = 240.;
/// Below this width the sidebar opens over the page instead of beside it.
const BESIDE_MIN_WIDTH: f32 = 800.;
/// How dark the page gets under an open sidebar, out of 255.
const BACKDROP_ALPHA: u8 = 0x99;

/// An app in the top bar. Each has a sidebar of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SidebarApp {
    Library,
    People,
    Tasks,
    Calendar,
    Canvas,
    Code,
}

impl SidebarApp {
    pub(super) const ALL: [Self; 6] = [
        Self::Library,
        Self::People,
        Self::Tasks,
        Self::Calendar,
        Self::Canvas,
        Self::Code,
    ];

    pub(super) fn available() -> &'static [Self] {
        &Self::ALL
    }

    /// The app a page belongs to. Notes, sheets and insights are part of the
    /// library.
    pub(super) fn for_route(route: &Route) -> Option<Self> {
        match route {
            Route::Library { .. }
            | Route::Note(_)
            | Route::Sheet(_)
            | Route::SheetLibrary(_)
            | Route::KnowledgeInsights => Some(Self::Library),
            Route::RelationshipGraph => Some(Self::People),
            Route::Tasks => Some(Self::Tasks),
            Route::Calendar { .. } => Some(Self::Calendar),
            Route::Canvas => Some(Self::Canvas),
            Route::Code => Some(Self::Code),
            Route::NotFound => None,
        }
    }

    /// The app's name in Castle's settings file.
    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Library => "library",
            Self::People => "people",
            Self::Tasks => "tasks",
            Self::Calendar => "calendar",
            Self::Canvas => "canvas",
            Self::Code => "code",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Library => "Library",
            Self::People => "People",
            Self::Tasks => "Tasks",
            Self::Calendar => "Calendar",
            Self::Canvas => "Canvas",
            Self::Code => "Agents",
        }
    }

    pub(super) fn icon(self) -> &'static str {
        match self {
            Self::Library => "folder-open",
            Self::People => "graph",
            Self::Tasks => "tick-circle",
            Self::Calendar => "calendar",
            Self::Canvas => "grid-view",
            Self::Code => "diagram-tree",
        }
    }

    pub(super) fn start_page(self) -> Route {
        match self {
            Self::Library => Route::library_root(),
            Self::People => Route::RelationshipGraph,
            Self::Tasks => Route::Tasks,
            Self::Calendar => Route::Calendar {
                date: None,
                event: None,
            },
            Self::Canvas => Route::Canvas,
            Self::Code => Route::Code,
        }
    }
}

impl CastleApp {
    /// The app whose sidebar this page can show, whether or not it is hidden.
    pub(super) fn sidebar_app(&self) -> Option<SidebarApp> {
        if self.on_phone()
            || self.library_chooser_visible
            || self.library_state.error().is_some()
            || self.library_state.snapshot().is_none()
        {
            return None;
        }
        // The people map ignores the filters and lists its own locations.
        SidebarApp::for_route(&self.route)
            .filter(|app| *app != SidebarApp::People || !self.people.shows_map())
    }

    pub(super) fn sidebar_visible(&self) -> bool {
        let Some(app) = self.sidebar_app() else {
            return false;
        };
        let preferences = self.library_state.preferences();
        if preferences.auto_hide_sidebar || self.view_settings.narrow {
            self.view_settings.sidebar_revealed
        } else {
            !preferences
                .sidebar_hidden_apps
                .iter()
                .any(|hidden| hidden == app.id())
        }
    }

    /// The room the sidebar takes from the page, which changes as it slides.
    pub(super) fn sidebar_width(&self) -> f32 {
        if self.view_settings.narrow {
            0.
        } else {
            (SIDEBAR_WIDTH * self.view_settings.sidebar_motion.shown()).round()
        }
    }

    /// The width left for the page.
    pub(super) fn page_width(&self, window: &Window) -> f32 {
        f32::from(window.viewport_size().width) - self.sidebar_width()
    }

    /// Closes a sidebar that is covering the page.
    pub(super) fn close_sidebar_overlay(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.view_settings.narrow && self.sidebar_visible();
        if open {
            self.view_settings.sidebar_revealed = false;
            cx.notify();
        }
        open
    }

    pub(super) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        let Some(app) = self.sidebar_app() else {
            return;
        };
        if self.library_state.preferences().auto_hide_sidebar || self.view_settings.narrow {
            self.view_settings.sidebar_revealed = !self.view_settings.sidebar_revealed;
            cx.notify();
        } else {
            let saving =
                self.update_preference(UpdateViewPreference::ToggleAppSidebar(app.id().into()), cx);
            if saving {
                self.library_state.toggle_app_sidebar(app.id());
                cx.notify();
            }
        }
    }

    /// Reveals an auto-hidden sidebar while the pointer is at the left edge.
    pub(super) fn move_sidebar_pointer(
        &mut self,
        pointer: gpui::Point<gpui::Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if pointer.x < px(0.)
            || pointer.y < px(0.)
            || !self.library_state.preferences().auto_hide_sidebar
            || self.sidebar_app().is_none()
            || self.people_search_focused(window, cx)
        {
            return;
        }
        let revealed = sidebar_at_pointer(
            self.view_settings.sidebar_revealed,
            pointer.x.into(),
            f32::from(pointer.y) - self.top_bar_height(),
            window.viewport_size().width.into(),
        );
        if revealed != self.view_settings.sidebar_revealed {
            self.view_settings.sidebar_revealed = revealed;
            cx.notify();
        }
    }

    /// The top bar button that shows or hides the sidebar. It keeps its place on pages without a
    /// sidebar, so the app names beside it stay put.
    pub(super) fn sidebar_toggle(&self, cx: &Context<Self>) -> Button {
        let available = self.sidebar_app().is_some();
        let visible = self.sidebar_visible();
        let label = if !available {
            "This page has no sidebar"
        } else if visible {
            "Hide sidebar"
        } else {
            "Show sidebar"
        };
        Button::new("sidebar-toggle")
            .debug_selector(|| "sidebar-toggle".into())
            .ghost()
            .flex_none()
            .size(px(if self.on_tablet() { 44. } else { 28. }))
            .p_0()
            .rounded(px(5.))
            .accessibility_label(label)
            .aria_expanded(visible)
            .tooltip(label)
            .disabled(!available)
            .child(
                glyph::sidebar(self.view_settings.sidebar_motion.shown(), MUTED)
                    .when(!available, |glyph| glyph.opacity(0.4)),
            )
            .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx)))
    }

    /// The sidebar beside the page. It slides off the left edge as the page
    /// takes its room.
    pub(super) fn render_sidebar_beside(&self, cx: &mut Context<Self>) -> Option<Div> {
        let sidebar = self.render_sidebar(cx)?;
        Some(
            div()
                .relative()
                .h_full()
                .flex_none()
                .w(px(self.sidebar_width()))
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom(px(brick::GAP))
                        .right_0()
                        .child(sidebar),
                ),
        )
    }

    /// The sidebar in a narrow window, over a backdrop that closes it.
    pub(super) fn render_sidebar_overlay(&self, cx: &mut Context<Self>) -> Option<Div> {
        let sidebar = self.render_sidebar(cx)?;
        let shown = self.view_settings.sidebar_motion.shown();
        Some(
            div()
                .absolute()
                .inset_0()
                .overflow_hidden()
                .child(
                    div()
                        .id("sidebar-backdrop")
                        .debug_selector(|| "sidebar-backdrop".into())
                        .absolute()
                        .inset_0()
                        .bg(rgba((f32::from(BACKDROP_ALPHA) * shown) as u32))
                        // The page is usable again as soon as the sidebar starts to close.
                        .when(self.sidebar_visible(), |backdrop| {
                            backdrop
                                .occlude()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_sidebar_overlay(cx);
                                    this.focus_shell(window, cx);
                                }))
                        }),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom(px(brick::GAP))
                        .left(px((SIDEBAR_WIDTH * (shown - 1.)).round() + brick::GAP))
                        .occlude()
                        .child(sidebar),
                ),
        )
    }

    pub(super) fn render_sidebar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        // A closing sidebar stays until it has slid away.
        if !self.sidebar_visible() && self.view_settings.sidebar_motion.shown() == 0. {
            return None;
        }
        let library = self.library_state.snapshot()?;
        let sidebar = self.sidebar_app()?;
        let inset = |actions: Div| Some(actions.px_2().pt_3());
        let (actions, body) = match sidebar {
            SidebarApp::Library => (None, self.library_sidebar(library, cx)),
            SidebarApp::People => (
                inset(self.people_sidebar_search(library, cx)),
                self.people_sidebar(library, cx),
            ),
            SidebarApp::Tasks => (None, self.tasks_sidebar(library, cx)),
            SidebarApp::Calendar => (None, self.calendar_sidebar(library, cx)),
            SidebarApp::Code if self.policy().remote_agents => (None, self.remote_threads(cx)),
            SidebarApp::Code => (Some(self.code_sidebar_actions(cx)), self.code_sidebar(cx)),
            SidebarApp::Canvas => (
                inset(self.canvas_sidebar_actions(cx)),
                self.canvas_sidebar(cx),
            ),
        };
        let footer = match sidebar {
            SidebarApp::Library => Some(self.library_sidebar_notes(library, cx)),
            SidebarApp::Code if !self.policy().remote_agents => self.code_usage_footer(cx),
            _ => None,
        };
        Some(
            div()
                .id("castle-sidebar")
                .when(sidebar == SidebarApp::Library, |panel| {
                    self.library_context_target(panel, self.route.clone(), true, cx)
                })
                .debug_selector(|| "castle-sidebar".into())
                .when(
                    self.on_tablet() && self.sidebar_visible() && self.can_navigate_from_shell(),
                    |panel| panel.on_scroll(cx.listener(Self::swipe_sidebar)),
                )
                .track_focus(&self.focus_regions.sidebar)
                .on_action(cx.listener(|_, _: &actions::OpenSelected, _, cx| cx.stop_propagation()))
                .relative()
                .w(px(SIDEBAR_WIDTH - brick::GAP))
                .h_full()
                .flex_none()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(self.brick.stone(None).back().corners(Corners {
                    bottom_left: brick::OUTER_CORNER,
                    ..Corners::all(brick::CORNER)
                }))
                .children(actions.map(|actions| actions.flex_none()))
                .child(
                    div()
                        .id("castle-sidebar-body")
                        .track_scroll(&self.focus_regions.sidebar_scroll)
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px_2()
                        .pb_4()
                        .child(body),
                )
                .children(footer.map(|footer| footer.flex_none()))
                .into_any_element(),
        )
    }

    /// One line of a sidebar. The selected row is where F6 lands.
    pub(super) fn sidebar_row(
        &self,
        id: impl Into<gpui::ElementId>,
        glyph: Option<AnyElement>,
        label: impl Into<SharedString>,
        selected: bool,
    ) -> Stateful<Div> {
        let label = label.into();
        let id = id.into();
        let place = Place::Row(id.clone());
        let on_white = selected && self.brick.is_on(&place);
        div()
            .id(id)
            .relative()
            .role(Role::Button)
            .aria_label(label.clone())
            .tab_index(0)
            .when(selected, |row| {
                row.track_focus(&self.focus_regions.sidebar_selected)
                    .anchor_scroll(Some(self.focus_regions.sidebar_selected_anchor.clone()))
            })
            .flex()
            .items_center()
            .gap_2()
            .min_h(self.metrics().sidebar_row)
            .px(px(10.))
            .rounded(px(7.))
            .cursor_pointer()
            .text_size(px(UI_SIZE))
            .text_color(rgb(match (on_white, selected) {
                (true, _) => brick::INK,
                (_, true) => TEXT,
                _ => QUIET,
            }))
            .when(selected, |row| row.child(self.brick.row(place)))
            .when(!selected, |row| {
                row.hover(|style| style.bg(rgb(ROW_POINTED)).text_color(rgb(TEXT)))
            })
            .when(!on_white, |row| {
                row.focus_visible(|style| style.bg(rgb(LINE)).text_color(rgb(TEXT)))
            })
            .children(glyph)
            .child(div().min_w_0().flex_1().truncate().child(label))
    }

    /// Shows or hides something on the page. The brick in front of its name is
    /// whole while it is shown.
    pub(super) fn sidebar_filter(
        &self,
        id: impl Into<gpui::ElementId>,
        label: impl Into<SharedString>,
        count: Option<usize>,
        shown: bool,
    ) -> Checkbox {
        let label = label.into();
        let brick = CheckboxIndicator::new()
            .checked(shown)
            .flex_none()
            .size(px(11.))
            .rounded(px(2.5))
            .border(px(1.5))
            .border_color(rgb(if shown { QUIET } else { FAINT }))
            .when(shown, |brick| brick.bg(rgb(QUIET)));
        Checkbox::new(id)
            .accessibility_label(label.clone())
            .checked(shown)
            .flex()
            .items_center()
            .gap(px(11.))
            .min_h(self.metrics().sidebar_row)
            .px(px(10.))
            .rounded(px(7.))
            .cursor_pointer()
            .text_size(px(UI_SIZE))
            .text_color(rgb(if shown { QUIET } else { STILL }))
            .hover(|row| row.bg(rgb(ROW_POINTED)).text_color(rgb(TEXT)))
            .focus_visible(|row| row.bg(rgb(LINE)).text_color(rgb(TEXT)))
            .child(brick)
            .child(div().min_w_0().flex_1().truncate().child(label))
            .when_some(count, |row, count| {
                row.child(
                    div()
                        .figures()
                        .flex_none()
                        .text_color(rgb(if shown { MUTED } else { FAINT }))
                        .child(count.to_string()),
                )
            })
    }

    /// Makes a row the fallback for F6 when the sidebar has no selection.
    pub(super) fn first_sidebar_row(
        &self,
        row: Stateful<Div>,
        first: bool,
        selected: bool,
    ) -> Stateful<Div> {
        row.when(first && !selected, |row| {
            row.track_focus(&self.focus_regions.sidebar_first)
        })
    }
}

/// A heading above a group of sidebar rows, with room for a control beside it.
pub(super) fn sidebar_label(label: impl Into<SharedString>) -> Div {
    div()
        .min_h(px(28.))
        .mt_3()
        .px(px(10.))
        .flex()
        .items_center()
        .justify_between()
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(MUTED))
        .child(label.into())
}

pub(super) fn sidebar_message(message: impl Into<SharedString>) -> Div {
    div()
        .px(px(10.))
        .py_1()
        .text_size(px(13.))
        .text_color(rgb(MUTED))
        .child(message.into())
}

pub(super) fn sidebar_overlaps(window_width: f32) -> bool {
    window_width < BESIDE_MIN_WIDTH
}

/// Whether the pointer shows the sidebar, with `y` measured from the top bar.
fn sidebar_at_pointer(revealed: bool, x: f32, y: f32, width: f32) -> bool {
    if sidebar_overlaps(width) {
        return revealed;
    }
    if revealed {
        x <= SIDEBAR_WIDTH
    } else {
        x <= 24. && y > 0.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_reveals_from_the_edge_and_hides_beyond_its_bounds() {
        assert!(sidebar_at_pointer(false, 24., 300., 1_000.));
        assert!(!sidebar_at_pointer(false, 25., 300., 1_000.));
        assert!(sidebar_at_pointer(true, SIDEBAR_WIDTH, 300., 1_000.));
        assert!(!sidebar_at_pointer(true, SIDEBAR_WIDTH + 1., 300., 1_000.));
        assert!(!sidebar_at_pointer(false, 0., 300., 760.));
    }

    #[test]
    fn the_top_bar_does_not_reveal_the_sidebar() {
        assert!(!sidebar_at_pointer(false, 0., 0., 1_000.));
        assert!(sidebar_at_pointer(false, 0., 1., 1_000.));
    }

    #[test]
    fn every_page_belongs_to_the_app_that_opens_it() {
        for app in SidebarApp::ALL {
            assert_eq!(SidebarApp::for_route(&app.start_page()), Some(app));
        }
        for route in [
            Route::Note("notes/a".into()),
            Route::Library {
                section: Some("notes".into()),
                directory: Vec::new(),
            },
            Route::Sheet(vec!["a.csv".into()]),
            Route::SheetLibrary(Vec::new()),
            Route::KnowledgeInsights,
        ] {
            assert_eq!(SidebarApp::for_route(&route), Some(SidebarApp::Library));
        }
        assert_eq!(SidebarApp::for_route(&Route::NotFound), None);
    }

    #[test]
    fn apps_use_the_names_saved_in_settings() {
        assert_eq!(
            SidebarApp::ALL.map(SidebarApp::id),
            castle_runtime::SIDEBAR_APPS
        );
    }
}

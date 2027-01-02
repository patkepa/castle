//! The bar across the top of the window. It switches between Castle's apps
//! and doubles as the window's title bar on macOS.

mod scrub;

use gpui::{
    Context, Corners, Div, Entity, FontWeight, MouseButton, Pixels, Point, Stateful, Window,
    deferred, div, prelude::*, px, rgb,
};
use gpui_kit::component::{
    Disableable, Selectable,
    button::{Button, ButtonVariants},
};

use super::{
    CastleApp,
    actions::ToggleSearchPalette,
    brick::{self, GAP, Place},
    controls,
    icons::{icon, motion},
    route_history::{Destination, Navigation},
    search_palette::{Host, SEARCH_PROMPT},
    sidebar::{SIDEBAR_WIDTH, SidebarApp},
};
use crate::{route::Route, theme::*};

/// The stones in the bar and the gaps above and below them.
/// From this width the section names have all the room they want.
const WIDE: f32 = 1240.;
/// Below this width app names give way to icons, as in iPad Split View.
const NAMES_MIN_WIDTH: f32 = 720.;
/// Below this width the buttons sit closer, as in the narrowest iPad window.
const ROOMY_MIN_WIDTH: f32 = 360.;
/// Keep the section buttons visible even with a long project name.
const PROJECT_NAME_MIN_WIDTH: f32 = 920.;
/// Room for the macOS window buttons, from the edge of the first stone.
const WINDOW_BUTTONS_WIDTH: f32 = 72.;

impl CastleApp {
    pub(super) fn project_name(&self) -> Option<&str> {
        let name = self.library_state.preferences().project_name.trim();
        if !name.is_empty() && self.library_state.snapshot().is_some() {
            return Some(name);
        }
        self.default_project_name()
    }

    pub(super) fn default_project_name(&self) -> Option<&str> {
        let path = &self.library_state.snapshot()?.project_path;
        self.project_cloud
            .replica_title
            .as_deref()
            .or_else(|| {
                self.recent_libraries
                    .iter()
                    .find(|r| r.path == *path)
                    .map(|r| r.name.as_str())
            })
            .or_else(|| path.file_stem()?.to_str())
    }

    /// The stones of the bar are as high as those above a page.
    pub(super) fn top_bar_height(&self) -> f32 {
        f32::from(self.metrics().course) + 2. * GAP
    }

    pub(super) fn render_top_bar(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let width = f32::from(window.viewport_size().width);
        let reserved = if self.library_chooser_visible {
            0.
        } else {
            self.document_tabs.reserved_width(cx)
        };
        let tabs = reserved > 0.;
        let document = self.selected_document_tab();
        let tablet = self.on_tablet();
        let names = width >= NAMES_MIN_WIDTH + reserved;
        let roomy = width >= if tablet { 520. } else { ROOMY_MIN_WIDTH };
        let active = self.library_state.snapshot().is_some();
        let named = width >= PROJECT_NAME_MIN_WIDTH + reserved;
        let press = window.use_keyed_state("top-bar-press", cx, |_, _| None);
        let bar = div()
            .id("top-bar")
            .h(px(self.top_bar_height()))
            .w_full()
            .flex_none()
            .flex()
            .gap(px(GAP))
            .p(px(GAP))
            .bg(rgb(brick::GROUND));
        moves_window(bar, press)
            .child(self.project_stone(named, window, cx))
            .when(active, |bar| {
                bar.child({
                    let spacing = if !roomy {
                        Spacing::Tight
                    } else if width >= WIDE + reserved {
                        Spacing::Wide
                    } else {
                        Spacing::Close
                    };
                    self.app_tabs(names, spacing, document.is_none(), window, cx)
                })
            })
            .when(tabs, |bar| {
                bar.child(self.render_document_tabs(window_drag_area(), document, cx))
            })
            .when(!active, |bar| {
                bar.child(self.brick.slab().flex_1().child(window_drag_area()))
            })
            .when(active, |bar| {
                bar.child(self.search_stone(!tabs && names, window, cx))
            })
    }

    /// The first stone: the window buttons, the project and the sidebar's
    /// toggle. It is as wide as the sidebar below it.
    fn project_stone(&self, named: bool, window: &Window, cx: &mut Context<Self>) -> Div {
        let inset = top_bar_inset(window, self.on_tablet(), cx);
        let active = self.library_state.snapshot().is_some();
        let drag = window_drag_area().flex_none().w(px(inset));
        div()
            .relative()
            .h_full()
            .flex()
            .flex_none()
            .items_center()
            .when(named, |stone| stone.w(px(SIDEBAR_WIDTH - GAP)))
            .child(self.brick.stone(None).corners(Corners {
                top_left: brick::OUTER_CORNER,
                ..Corners::all(brick::CORNER)
            }))
            .child(drag)
            .when(active, |stone| {
                let trigger = self.castle_button(named);
                let settings =
                    self.lift("project-target", self.settings_popover(trigger, window, cx));
                let toggle = if self.sidebar_app().is_some() {
                    self.lift("sidebar-target", self.sidebar_toggle(cx))
                } else {
                    self.sidebar_toggle(cx).into_any_element()
                };
                stone
                    .child(div().flex().flex_1().min_w_0().child(settings))
                    .child(toggle)
                    .pr(px(6.))
            })
    }

    /// The project menu stays available even when its name doesn't fit.
    fn castle_button(&self, show_name: bool) -> Button {
        let open = self.view_settings.open;
        let name = self.project_name().unwrap_or("Castle");
        let touch = self.on_tablet();
        Button::new("castle-settings")
            .debug_selector(|| "castle-settings".into())
            .track_focus(self.view_settings.trigger())
            .ghost()
            .flex_none()
            .when(!show_name, |button| {
                button.size(px(if touch { 44. } else { 28. })).p_0()
            })
            .rounded(px(5.))
            .when(open, |button| button.bg(rgb(ACTIVE)))
            .aria_expanded(open)
            .tooltip(format!("{name} · Project menu"))
            .child(self.project_icon().render(TEXT))
            .when(show_name, |button| {
                button.h(px(if touch { 44. } else { 28. })).px_2().child(
                    div()
                        .debug_selector(|| "top-bar-project-name".into())
                        .max_w(px(if touch { 144. } else { 88. }))
                        .truncate()
                        .text_size(px(UI_SIZE))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(TEXT))
                        .child(name.to_owned()),
                )
            })
    }

    fn current_app_index(&self) -> Option<usize> {
        if self.library_chooser_visible {
            return None;
        }
        let current = SidebarApp::for_route(&self.route)?;
        SidebarApp::available()
            .iter()
            .position(|app| *app == current)
    }

    fn app_tabs(
        &self,
        names: bool,
        spacing: Spacing,
        highlight_app: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // The scroll position and hold belong to the bar. Changing apps
        // resets the gestures of the page underneath it.
        let strip = self
            .policy()
            .hold_to_scrub_apps
            .then(|| window.use_keyed_state("top-bar-apps", cx, |_, _| scrub::Strip::default()));
        // The parent app remains a drag source and the origin of app shortcuts.
        // Only one button in the whole bar owns the selection highlight.
        let current = self.current_app_index();
        let selected = current.filter(|_| highlight_app);
        let buttons = div().flex().h_full().gap(px(GAP)).children(
            SidebarApp::available()
                .iter()
                .copied()
                .enumerate()
                .map(|(index, app)| {
                    let is_selected = selected == Some(index);
                    let on_white = self.brick.is_on(&Place::App(index));
                    let button = self.app_button(app, names, spacing, is_selected, on_white, cx);
                    div()
                        .id(("app-source", index))
                        .h_full()
                        .flex()
                        // Lifting a button fills it, which would hide the white.
                        .child(if is_selected {
                            button.into_any_element()
                        } else {
                            self.lift("app-target", button)
                        })
                        .when(current == Some(index), |bar| {
                            self.document_drag_source(bar, cx)
                        })
                        .when_some(strip.as_ref(), |bar, strip| {
                            bar.child(scrub::target(app, strip.clone(), cx))
                        })
                }),
        );
        let apps = self
            .brick
            .tabs(buttons, selected, self.preview_app(selected))
            .h_full();
        // Measure the full row as a non-shrinking flex item. In Split View
        // only the icons scroll, leaving Search and the drop target in place.
        div()
            .id("scrollable-apps")
            .flex()
            .h_full()
            .min_w(px(40.))
            .overflow_x_scroll()
            .child(apps)
            .when_some(strip, |apps, strip| {
                let scroll = strip.read(cx).scroll.clone();
                apps.track_scroll(&scroll)
                    .on_scroll(cx.listener(move |this, event, window, cx| {
                        this.swipe_apps(&scroll, event, window, cx)
                    }))
            })
    }

    fn app_button(
        &self,
        app: SidebarApp,
        names: bool,
        spacing: Spacing,
        current: bool,
        on_white: bool,
        cx: &mut Context<Self>,
    ) -> Button {
        let available = self.library_state.snapshot().is_some() && !self.switching_library;
        let color = if on_white {
            brick::INK
        } else if current {
            TEXT
        } else {
            QUIET
        };
        controls::stone_button(app.id(), cx)
            .debug_selector(move || format!("app-{}", app.id()))
            .flex_none()
            .accessibility_label(app.label())
            .selected(current)
            .aria_selected(current)
            .disabled(!available)
            .when(current, |button| button.bg(gpui::transparent_black()))
            .when(names, |button| {
                button
                    .px(px(if spacing == Spacing::Wide { 17. } else { 12. }))
                    .child(controls::words(app.label()).text_color(rgb(color)))
            })
            .when(!names, |button| {
                button
                    .p_0()
                    .w(px(match (spacing, self.on_tablet()) {
                        (_, true) => 44.,
                        (Spacing::Tight, false) => 28.,
                        _ => 38.,
                    }))
                    .tooltip(app.label())
                    .child(icon(app.icon(), 16, color))
            })
            .when_some(
                (app == SidebarApp::Code)
                    .then(|| self.code_activity())
                    .flatten(),
                |button, (status, tone)| {
                    let color = tone.ink(on_white);
                    button
                        .accessibility_label(format!("Agents, {status}"))
                        .tooltip(format!("Agents · {status}"))
                        .child(if names {
                            brick::mark(tone == StatusTone::Progress, color).into_any_element()
                        } else {
                            div()
                                .size(px(6.))
                                .rounded(px(1.5))
                                .bg(rgb(color))
                                .into_any_element()
                        })
                },
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_app(app, window, cx);
                if app == SidebarApp::Code {
                    this.focus_code_activity(window, cx);
                }
            }))
    }

    pub(super) fn adjacent_app(&self, step: isize) -> Option<SidebarApp> {
        if self.on_phone()
            || self.library_state.snapshot().is_none()
            || !self.can_navigate_from_shell()
        {
            return None;
        }
        let current = self.current_app_index()?;
        let tabs = SidebarApp::available();
        let next = (current as isize + step).rem_euclid(tabs.len() as isize) as usize;
        Some(tabs[next])
    }

    pub(super) fn step_app_tab(
        &mut self,
        step: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.adjacent_app(step)
            .is_some_and(|app| self.open_app(app, window, cx))
    }

    pub(super) fn open_app(
        &mut self,
        app: SidebarApp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.library_chooser_visible {
            self.hide_library_chooser(cx);
        }
        // Library resumes its last untabbed page. A second click goes home.
        let navigation = if app == SidebarApp::Library && self.sidebar_app() != Some(app) {
            Navigation::Resume(Destination {
                route: self
                    .last_library_route()
                    .unwrap_or_else(Route::library_root),
                heading: None,
            })
        } else {
            self.app_start_navigation(app.start_page())
        };
        if !self.navigate_with_history(navigation, cx) {
            return false;
        }
        self.focus_shell(window, cx);
        true
    }

    fn last_library_route(&self) -> Option<Route> {
        let library = self.library_state.snapshot()?;
        self.desktop_history
            .recent_routes()
            .filter(|route| !self.route_has_document_tab(route))
            .find(|route| match route {
                Route::Note(id) => super::notes::reader_note(library, id).is_some(),
                Route::Library {
                    section: Some(_), ..
                } => self.library_creation_directory(route).is_some(),
                _ => SidebarApp::for_route(route) == Some(SidebarApp::Library),
            })
            .cloned()
    }

    /// Search takes the rest of the bar, or only an icon beside document tabs.
    /// While it is open, it lies over its stone and has a button of its own.
    fn search_stone(&self, wide: bool, window: &Window, cx: &mut Context<Self>) -> Div {
        let open = self.search_palette.is_some();
        let search = self.search_panel(Host::Stone { wide }, window, cx);
        let button = self
            .top_bar_icon("top-bar-search", "Search", false, cx)
            .aria_expanded(false)
            .when(wide, |button| {
                button.w_full().px(px(13.)).child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(motion::search(self.search_reveal.shown(), MUTED))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(UI_SIZE))
                                .text_color(rgb(MUTED))
                                .child(SEARCH_PROMPT),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(12.5))
                                .text_color(rgb(MUTED))
                                .child("⌘K"),
                        ),
                )
            })
            .when(!wide, |button| {
                button.child(motion::search(self.search_reveal.shown(), MUTED))
            })
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_search_palette(&ToggleSearchPalette, window, cx);
            }));
        // It shows through what is left of a search that folds back.
        let button = if search.is_some() {
            deferred(button).with_priority(2).into_any_element()
        } else {
            button.into_any_element()
        };
        div()
            .relative()
            .h_full()
            .when(wide, |stone| stone.flex_1().min_w(px(120.)))
            .when(!wide, |stone| {
                // Keep room for the palette to unfold to the left even when
                // the row of icons doesn't fill the window.
                stone
                    .ml_auto()
                    .flex_none()
                    .w(px(if self.on_tablet() { 44. } else { 42. }))
            })
            .child(self.brick.stone(None).corners(Corners {
                top_right: brick::OUTER_CORNER,
                ..Corners::all(brick::CORNER)
            }))
            .child(self.search_unfolding.measure_stone())
            .when(!open, |stone| {
                stone.child(self.lift("search-target", button))
            })
            .children(search.map(|search| deferred(search).with_priority(1)))
    }

    pub(super) fn top_bar_icon(
        &self,
        id: &'static str,
        label: &'static str,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> Button {
        controls::stone_button(id, cx)
            .debug_selector(move || id.into())
            .flex_none()
            .w(px(if self.on_tablet() { 44. } else { 42. }))
            .p_0()
            .accessibility_label(label)
            .tooltip(label)
            .selected(selected)
            .disabled(self.library_state.snapshot().is_none() || self.library_chooser_visible)
    }
}

/// How much room the section names have.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spacing {
    Wide,
    Close,
    Tight,
}

/// Lets any stone in the bar drag the window along, once the pointer has moved
/// too far for a click.
fn moves_window(bar: Stateful<Div>, press: Entity<Option<Point<Pixels>>>) -> Stateful<Div> {
    let started = press.clone();
    bar.capture_any_mouse_down(move |event, _, cx| {
        let at = (event.button == MouseButton::Left).then_some(event.position);
        started.update(cx, |press, _| *press = at);
    })
    .on_mouse_move(move |event, window, cx| {
        let Some(from) = *press.read(cx) else {
            return;
        };
        let moved = event.position - from;
        if event.pressed_button != Some(MouseButton::Left) || cx.has_active_drag() {
            press.update(cx, |press, _| *press = None);
        } else if f32::from(moved.x).hypot(f32::from(moved.y)) > 4. {
            press.update(cx, |press, _| *press = None);
            window.start_window_move();
        }
    })
}

/// Where the Castle button starts: past the window buttons, when shown.
fn top_bar_inset(window: &Window, tablet: bool, cx: &gpui::App) -> f32 {
    if !tablet && cfg!(target_os = "macos") && !window.is_fullscreen() {
        WINDOW_BUTTONS_WIDTH / super::zoom::factor(cx)
    } else {
        6.
    }
}

/// Empty space in the bar. It moves the window, and a double-click does what
/// macOS is set to do for title bars.
fn window_drag_area() -> Div {
    div()
        .h_full()
        .on_mouse_down(MouseButton::Left, |event, window, _| {
            if event.click_count == 2 {
                window.titlebar_double_click();
            } else {
                window.start_window_move();
            }
        })
}

#[cfg(test)]
pub(super) mod tests {
    use std::{fs, path::Path, time::Duration};

    use castle_app::SessionLauncher;
    use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
    use gpui::{Entity, Focusable, Modifiers, TestAppContext, VisualTestContext, size};
    use gpui_kit::test::TestWindowExt;

    use super::*;
    use crate::ui::{form_factor::FormFactor, people};

    mod phone;
    mod tablet;

    struct Fixture {
        session: LibrarySession,
        events: std::sync::mpsc::Receiver<RuntimeEvent>,
        _folder: tempfile::TempDir,
    }

    impl Fixture {
        /// Hands the app the settings the library saved.
        fn receive_settings(&self, app: &Entity<CastleApp>, cx: &mut VisualTestContext) {
            loop {
                let event = self.events.recv_timeout(Duration::from_secs(30)).unwrap();
                if matches!(event, RuntimeEvent::ViewPreferencesChanged { .. }) {
                    app.update(cx, |app, cx| {
                        app.library_state.apply(event);
                        cx.notify();
                    });
                    cx.run_until_parked();
                    return;
                }
            }
        }
    }

    fn open(cx: &mut TestAppContext) -> (Entity<CastleApp>, &mut VisualTestContext, Fixture) {
        open_with(cx, |_| {})
    }

    fn open_with(
        cx: &mut TestAppContext,
        add_notes: impl FnOnce(&Path),
    ) -> (Entity<CastleApp>, &mut VisualTestContext, Fixture) {
        open_layout(cx, FormFactor::Desktop, add_notes)
    }

    fn open_layout(
        cx: &mut TestAppContext,
        layout: FormFactor,
        add_notes: impl FnOnce(&Path),
    ) -> (Entity<CastleApp>, &mut VisualTestContext, Fixture) {
        let folder = tempfile::tempdir().unwrap();
        let library = folder.path().join("library");
        let cache = folder.path().join("cache");
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        fs::create_dir_all(library.join("notes")).unwrap();
        fs::write(library.join("notes/trip.md"), "# Trip\n").unwrap();
        add_notes(&library);
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            crate::ui::import_test_project(&library),
            &repo,
            &cache,
        ));
        let ready = loop {
            let event = events.recv_timeout(Duration::from_secs(30)).unwrap();
            if matches!(event, RuntimeEvent::LibraryReady { .. }) {
                break event;
            }
        };
        cx.update(crate::theme::init_kit);
        cx.update(crate::ui::bind_keys);
        cx.update(|cx| cx.set_reduce_motion(true));
        let mut content = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                let mut app = CastleApp::with_layout(
                    SessionLauncher::new(&repo, &cache),
                    Ok(vec![]),
                    Ok(None),
                    layout,
                    cx,
                );
                app.library_chooser_visible = false;
                app.library_state.activate(session.epoch());
                app.library_state.apply(ready);
                app.client = Some(session.client());
                app.focus_shell(window, cx);
                app
            });
            content = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        cx.simulate_resize(size(px(1240.), px(800.)));
        let fixture = Fixture {
            session,
            events,
            _folder: folder,
        };
        (content.unwrap(), cx, fixture)
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        cx.run_until_parked();
        let target = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not on screen"))
            .center();
        cx.simulate_click(target, Modifiers::default());
        cx.run_until_parked();
    }

    fn draw_frames(cx: &mut VisualTestContext, count: usize) {
        for _ in 0..count {
            crate::ui::motion::advance_frame(cx, 16);
        }
    }

    #[gpui::test]
    fn feedback_rises_and_then_leaves_after_its_timer_expires(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        cx.update(|_, cx| cx.set_reduce_motion(false));
        app.update(cx, |app, cx| app.show_context_feedback("Copied", cx));
        cx.run_until_parked();
        let entering = cx.debug_bounds("feedback-toast").expect("entering").top();
        draw_frames(cx, 10);
        let shown = cx.debug_bounds("feedback-toast").expect("settled").top();
        assert!(shown < entering);
        // Stop exactly at the three-second deadline, including the entrance.
        cx.executor()
            .advance_clock(Duration::from_millis(3000 - 10 * 16));
        cx.run_until_parked();
        assert!(app.read_with(cx, |app, _| app.library_context_feedback.is_none()));
        draw_frames(cx, 5);
        assert!(cx.debug_bounds("feedback-toast").expect("leaving").top() > shown);
        draw_frames(cx, 6);
        assert!(cx.debug_bounds("feedback-toast").is_none());
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn the_sidebar_and_its_button_slide_together(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        click(cx, "app-tasks");
        cx.update(|_, cx| cx.set_reduce_motion(false));
        let pane = |cx: &mut VisualTestContext| {
            f32::from(cx.debug_bounds("sidebar-glyph-pane").unwrap().size.width)
        };
        let open_pane = pane(cx);
        let button = cx.debug_bounds("sidebar-toggle").unwrap();
        assert_eq!(button.size, size(px(28.), px(28.)));

        // The slide starts before the setting is saved.
        click(cx, "sidebar-toggle");
        draw_frames(cx, 4);
        let sliding = cx.debug_bounds("castle-sidebar").unwrap();
        let room = cx.read(|cx| app.read(cx).sidebar_width());
        assert!(room > 0. && room < 240., "{room}");
        assert_eq!(sliding.size.width, px(SIDEBAR_WIDTH - GAP));
        assert_eq!(sliding.right(), px(room));
        let sliding_pane = pane(cx);
        assert!(sliding_pane < open_pane);
        assert_eq!(cx.debug_bounds("sidebar-toggle").unwrap(), button);

        fixture.receive_settings(&app, cx);
        // The white leaves its row in the sidebar once that is gone.
        draw_frames(cx, 60);
        assert!(cx.debug_bounds("castle-sidebar").is_none());
        assert!(pane(cx) < sliding_pane);
        assert_eq!(open_pane - pane(cx), 2.);
        assert_eq!(cx.debug_bounds("sidebar-toggle").unwrap(), button);
        assert_eq!(
            cx.update(|window, cx| window.simulate_next_frame(cx)),
            0,
            "a sidebar at rest must not keep drawing"
        );

        // An app with an open sidebar shows it at once.
        click(cx, "app-calendar");
        assert_eq!(cx.debug_bounds("castle-sidebar").unwrap().left(), px(GAP));
        assert_eq!(pane(cx), open_pane);
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn the_tab_background_moves_between_stationary_buttons(cx: &mut TestAppContext) {
        let (_, cx, fixture) = open(cx);
        cx.update(|_, cx| cx.set_reduce_motion(false));
        click(cx, "app-people");
        draw_frames(cx, 40);
        let from = cx.debug_bounds("app-people").unwrap();
        let to = cx.debug_bounds("app-canvas").unwrap();
        let white = |cx: &mut VisualTestContext| {
            cx.update(|window, _| crate::ui::brick::tests::white(window))
        };
        assert_eq!(white(cx), [from]);
        click(cx, "app-canvas");
        draw_frames(cx, 4);
        let strips = white(cx);
        assert!(
            strips
                .iter()
                .any(|strip| strip.left() > from.left() && strip.left() < to.left()),
            "{strips:?}"
        );
        assert_eq!(cx.debug_bounds("app-canvas").unwrap(), to);
        draw_frames(cx, 28);
        assert_eq!(white(cx), [to]);
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn switching_library_layout_resizes_the_visible_tiles(cx: &mut TestAppContext) {
        use crate::ui::library::ViewMode;
        let (app, cx, fixture) = open_with(cx, |library| {
            fs::write(library.join("notes/home.md"), "# Home\n").unwrap();
        });
        app.update(cx, |app, cx| {
            app.navigate(Route::browse("notes", vec![]), cx)
        });
        let layout = |cx: &mut VisualTestContext, mode| {
            app.update(cx, |app, cx| {
                let mut preferences = app.library_state.preferences().clone();
                preferences.library_view_mode = mode;
                app.apply_runtime_event(
                    RuntimeEvent::ViewPreferencesChanged {
                        epoch: fixture.session.epoch(),
                        preferences: Ok(preferences),
                    },
                    cx,
                );
            });
            cx.run_until_parked();
        };
        let width = |cx: &mut VisualTestContext| {
            cx.debug_bounds("note-tile-notes/trip").unwrap().size.width
        };
        layout(cx, ViewMode::List);
        let list = width(cx);
        cx.update(|_, cx| cx.set_reduce_motion(false));
        layout(cx, ViewMode::Grid);
        draw_frames(cx, 4);
        let between = width(cx);
        draw_frames(cx, 28);
        let grid = width(cx);
        assert!(
            list > between && between > grid,
            "{list:?} {between:?} {grid:?}"
        );
        cx.update(|_, cx| cx.set_reduce_motion(true));
        layout(cx, ViewMode::List);
        assert_eq!(width(cx), list);
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn search_unfolds_from_its_stone_and_folds_back(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        cx.update(|_, cx| cx.set_reduce_motion(false));
        let stone = cx.debug_bounds("top-bar-search").unwrap();
        let palette = |cx: &mut VisualTestContext| cx.debug_bounds("search-palette").unwrap();
        click(cx, "top-bar-search");
        draw_frames(cx, 4);
        let unfolding = palette(cx);
        assert_eq!(unfolding.top_right(), stone.top_right());
        assert!(unfolding.left() <= stone.left() && unfolding.size.height > stone.size.height);
        assert!(cx.debug_bounds("search-glyph-search").is_some());
        assert!(cx.debug_bounds("search-glyph-cross").is_some());
        // The magnifier turns into a cross, where the words begin.
        let dismiss = cx.debug_bounds("top-bar-search").unwrap();
        assert_eq!(dismiss.origin, unfolding.origin);
        assert_eq!(dismiss.size.height, stone.size.height);
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("top-bar-search").label(), Some("Close search"));
        });
        draw_frames(cx, 40);
        let open = palette(cx);
        assert!(open.size.height > unfolding.size.height);

        // It closes from the same place, and folds back without its contents.
        click(cx, "top-bar-search");
        draw_frames(cx, 2);
        app.read_with(cx, |app, _| {
            assert!(app.search_palette.is_none() && app.search_shows());
        });
        draw_frames(cx, 40);
        assert!(app.read_with(cx, |app, _| !app.search_shows()));
        assert!(cx.debug_bounds("search-glyph-search").is_some());
        assert!(cx.debug_bounds("search-glyph-cross").is_none());
        assert_eq!(cx.debug_bounds("top-bar-search").unwrap(), stone);

        cx.update(|_, cx| cx.set_reduce_motion(true));
        click(cx, "top-bar-search");
        assert_eq!(palette(cx).size, open.size);
        assert!(cx.debug_bounds("search-glyph-search").is_none());
        assert!(cx.debug_bounds("search-glyph-cross").is_some());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(cx.debug_bounds("search-glyph-cross").is_none());
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn the_sidebar_button_keeps_its_place_on_the_people_map(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        click(cx, "app-people");
        let before = cx.debug_bounds("app-library").unwrap();
        app.update(cx, |app, cx| app.set_people_mode(people::Mode::Map, cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("castle-sidebar").is_none());
        assert_eq!(cx.debug_bounds("app-library").unwrap(), before);
        click(cx, "sidebar-toggle");
        assert!(cx.debug_bounds("castle-sidebar").is_none());
        let project = cx.debug_bounds("castle-settings").unwrap();
        let toggle = cx.debug_bounds("sidebar-toggle").unwrap();
        assert!(project.right() <= toggle.left() && toggle.right() <= before.left());
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn every_button_fits_the_narrowest_ipad_window(cx: &mut TestAppContext) {
        let (_, cx, fixture) = open(cx);
        // iPad has no window buttons, like a full-screen Mac window.
        cx.update(|window, _| window.toggle_fullscreen());
        cx.simulate_resize(size(px(320.), px(800.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("top-bar-search").unwrap().right() <= px(320.));
        fixture.session.shutdown();
    }

    fn assert_tab_preview_follows_cursor(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        let (cursor, width) =
            cx.update(|window, _| (window.mouse_position(), window.viewport_size().width));
        let preview = cx
            .debug_bounds("tab-drag-preview")
            .expect("visible tab preview");
        // A wide date label can reach the right edge over the last drop target.
        // TabPreview snaps it inside the window with a 4 px margin.
        let mut expected = cursor + gpui::point(px(10.), px(12.));
        if expected.x + preview.size.width > width {
            expected.x = width - preview.size.width - px(4.);
        }
        let delta = preview.origin - expected;
        assert!(
            delta.x.abs() <= px(1.) && delta.y.abs() <= px(1.),
            "{preview:?} at {cursor:?}"
        );
    }

    pub(in crate::ui) fn drag_first_tab_to(
        cx: &mut VisualTestContext,
        to: gpui::Point<gpui::Pixels>,
    ) {
        let from = cx.debug_bounds("document-tab-0").unwrap().center();
        cx.simulate_mouse_down(from, MouseButton::Left, Default::default());
        cx.simulate_mouse_move(to, MouseButton::Left, Default::default());
        assert_tab_preview_follows_cursor(cx);
        cx.simulate_mouse_up(to, MouseButton::Left, Default::default());
        cx.run_until_parked();
        assert!(cx.debug_bounds("document-tab-0").is_some());
    }

    pub(in crate::ui) fn drag_into_tabs(cx: &mut VisualTestContext, source: &'static str) {
        cx.run_until_parked();
        let from = cx.debug_bounds(source).unwrap().center();
        cx.simulate_mouse_down(from, MouseButton::Left, Default::default());
        cx.simulate_mouse_move(
            from + gpui::point(px(12.), px(-8.)),
            MouseButton::Left,
            Default::default(),
        );
        assert_tab_preview_follows_cursor(cx);
        let to = cx
            .debug_bounds("tab-drop-ready")
            .unwrap_or_else(|| panic!("missing drop target for {source}"))
            .center();
        cx.simulate_mouse_move(to, MouseButton::Left, Default::default());
        assert_tab_preview_follows_cursor(cx);
        cx.simulate_mouse_up(to, MouseButton::Left, Default::default());
        cx.run_until_parked();
        assert!(cx.debug_bounds("tab-drop-ready").is_none());
    }

    #[gpui::test]
    fn document_tabs_only_appear_after_a_drop_and_share_space_with_search(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        cx.simulate_resize(size(px(640.), px(720.)));
        app.update(cx, |app, cx| {
            app.navigate(Route::Note("notes/trip".into()), cx)
        });
        cx.run_until_parked();
        let from = cx.debug_bounds("note-toolbar").unwrap().center();
        let outside = from + gpui::point(px(10.), px(70.));
        cx.simulate_mouse_down(from, MouseButton::Left, Default::default());
        cx.simulate_mouse_move(outside, MouseButton::Left, Default::default());
        cx.run_until_parked();
        let target = cx.debug_bounds("tab-drop-ready").unwrap();
        assert!(target.left() >= cx.debug_bounds("app-code").unwrap().right());
        assert!(target.right() <= cx.debug_bounds("top-bar-search").unwrap().left());
        cx.simulate_mouse_up(outside, MouseButton::Left, Default::default());
        cx.run_until_parked();
        assert!(cx.debug_bounds("tab-drop-ready").is_none());
        assert!(cx.debug_bounds("document-tab-0").is_none());
        drag_into_tabs(cx, "note-toolbar");
        drag_into_tabs(cx, "note-toolbar");
        assert!(cx.debug_bounds("document-tab-1").is_none());
        assert!(cx.debug_bounds("top-bar-search").unwrap().right() <= px(640.));
        cx.update(|window, _| window.toggle_fullscreen());
        cx.simulate_resize(size(px(320.), px(720.)));
        cx.run_until_parked();
        drag_into_tabs(cx, "note-toolbar");
        assert!(cx.debug_bounds("top-bar-search").unwrap().right() <= px(320.));
        assert!(
            cx.debug_bounds("document-tab-0").unwrap().center().x
                < cx.debug_bounds("top-bar-search").unwrap().left()
        );
        cx.simulate_resize(size(px(640.), px(720.)));
        click(cx, "app-tasks");
        // The cross of another tab appears under the pointer.
        let close = cx.debug_bounds("close-document-0").unwrap().center();
        cx.simulate_mouse_move(close, None, Modifiers::default());
        click(cx, "close-document-0");
        assert_eq!(app.read_with(cx, |app, _| app.route.clone()), Route::Tasks);
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn document_tabs_reuse_drag_switch_and_close(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open_with(cx, |library| {
            fs::write(library.join("notes/home.md"), "# Home\n").unwrap();
        });
        let trip = Route::Note("notes/trip".into());
        let home = Route::Note("notes/home".into());
        for route in [trip.clone(), home.clone()] {
            app.update(cx, |app, cx| app.navigate(route, cx));
            cx.run_until_parked();
        }
        assert!(cx.debug_bounds("document-tab-0").is_none());
        app.update(cx, |app, cx| app.navigate(trip.clone(), cx));
        drag_into_tabs(cx, "note-toolbar");
        app.update(cx, |app, cx| app.navigate(home.clone(), cx));
        drag_into_tabs(cx, "app-library");
        app.update(cx, |app, cx| app.navigate(trip.clone(), cx));
        let current = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.route.clone());
        assert!(cx.debug_bounds("document-tab-2").is_none());
        click(cx, "document-tab-1");
        assert_eq!(current(cx), home);
        let to = cx.debug_bounds("close-document-1").unwrap().center();
        drag_first_tab_to(cx, to);
        assert_eq!(current(cx), home);
        click(cx, "document-tab-1");
        assert_eq!(current(cx), trip);
        cx.simulate_keystrokes("ctrl-tab");
        cx.run_until_parked();
        assert_eq!(current(cx), home);
        click(cx, "close-document-0");
        assert_eq!(current(cx), trip);
        click(cx, "close-document-0");
        assert_eq!(current(cx), Route::library_root());
        assert!(cx.debug_bounds("document-tab-0").is_none());
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn document_shortcuts_highlight_only_the_destination_tab(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open_with(cx, |library| {
            fs::write(library.join("notes/home.md"), "# Home\n").unwrap();
        });
        for id in ["notes/trip", "notes/home"] {
            app.update(cx, |app, cx| app.navigate(Route::Note(id.into()), cx));
            drag_into_tabs(cx, "note-toolbar");
        }
        click(cx, "app-tasks");
        for (key, id, selector) in [
            ("shift-cmd-right", "notes/trip", "document-tab-0"),
            ("shift-cmd-left", "notes/home", "document-tab-1"),
            ("shift-cmd-right", "notes/trip", "document-tab-0"),
        ] {
            cx.simulate_keystrokes(key);
            cx.run_until_parked();
            assert_eq!(
                app.read_with(cx, |app, _| app.route.clone()),
                Route::Note(id.into())
            );
            let tab = cx.debug_bounds(selector).unwrap().center();
            let library = cx.debug_bounds("app-library").unwrap().center();
            cx.update(|window, _| {
                let gray = |point| brick::tests::gray(window, point);
                assert!(gray(tab) > gray(library) + 10.);
            });
        }
        // Once the text has been worked on, the same keys select in it.
        click(cx, "note-editor");
        cx.simulate_keystrokes("shift-cmd-left");
        cx.run_until_parked();
        assert_eq!(
            app.read_with(cx, |app, _| app.route.clone()),
            Route::Note("notes/trip".into())
        );
        cx.simulate_keystrokes("alt-cmd-right");
        cx.run_until_parked();
        assert_eq!(
            app.read_with(cx, |app, _| app.route.clone()),
            Route::RelationshipGraph
        );
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn dropping_a_note_tab_on_canvas_targets_the_board_or_its_text_editor(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        app.update(cx, |app, cx| {
            app.navigate(Route::Note("notes/trip".into()), cx)
        });
        drag_into_tabs(cx, "note-toolbar");
        let client = fixture.session.client();
        let path = client
            .create_canvas("Roadmap".into())
            .unwrap()
            .file
            .relative_path;
        click(cx, "app-canvas");
        app.update(cx, |app, cx| app.open_canvas(path.clone(), cx));
        cx.run_until_parked();
        let to = cx.debug_bounds("canvas-scroll").unwrap().center();
        drag_first_tab_to(cx, to);
        app.update(cx, |app, cx| {
            assert_eq!(app.route, Route::Canvas);
            app.save_canvas_action(cx);
        });
        cx.run_until_parked();
        let board = client.open_canvas(path.clone()).unwrap();
        assert_eq!(board.data.nodes.len(), 1);
        assert_eq!(board.data.nodes[0].text("file"), Some("notes/trip.md"));

        // An inline Markdown editor gets first chance at the same drop.
        cx.simulate_keystrokes("cmd-z t");
        cx.simulate_click(to, Modifiers::default());
        cx.run_until_parked();
        let text = cx.debug_bounds("note-editor").unwrap().center();
        drag_first_tab_to(cx, text);
        app.update(cx, |app, cx| app.save_canvas_action(cx));
        cx.run_until_parked();
        let board = client.open_canvas(path).unwrap();
        assert_eq!(board.data.nodes.len(), 1);
        assert_eq!(
            board.data.nodes[0].text("text").unwrap().trim(),
            "[[notes/trip]]"
        );
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn dropping_a_board_tab_creates_an_internal_link_on_another_board(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        let client = fixture.session.client();
        let [one, two] = ["One", "Two"].map(|name| {
            client
                .create_canvas(name.into())
                .unwrap()
                .file
                .relative_path
        });
        click(cx, "app-canvas");
        app.update(cx, |app, cx| app.open_canvas(one.clone(), cx));
        drag_into_tabs(cx, "board-toolbar");
        app.update(cx, |app, cx| app.open_canvas(two.clone(), cx));
        cx.run_until_parked();
        let to = cx.debug_bounds("canvas-scroll").unwrap().center();
        drag_first_tab_to(cx, to);
        click(cx, "close-document-0");
        cx.simulate_event(gpui::MouseDownEvent {
            position: to,
            modifiers: Modifiers::default(),
            button: MouseButton::Left,
            click_count: 2,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            position: to,
            modifiers: Modifiers::default(),
            button: MouseButton::Left,
            click_count: 2,
        });
        cx.run_until_parked();
        assert_eq!(app.read_with(cx, |app, _| app.current_board()), Some(one));
        let board = client.open_canvas(two).unwrap();
        assert!(
            board.data.nodes[0]
                .text("url")
                .unwrap()
                .starts_with("/canvas?file=")
        );
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn canvas_app_opens_home_without_reopening_the_board_tab(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        let path = fixture
            .session
            .client()
            .create_canvas("Roadmap".into())
            .unwrap()
            .file
            .relative_path;
        click(cx, "app-canvas");
        app.update(cx, |app, cx| app.open_canvas(path.clone(), cx));
        drag_into_tabs(cx, "board-toolbar");

        for via_tasks in [false, true] {
            if via_tasks {
                click(cx, "app-tasks");
            }
            click(cx, "app-canvas");
            app.read_with(cx, |app, _| {
                assert_eq!(app.route, Route::Canvas);
                assert!(app.current_board().is_none());
                assert!(app.selected_document_tab().is_none());
            });
            assert!(cx.debug_bounds("canvas-new").is_some());
            click(cx, "document-tab-0");
            app.read_with(cx, |app, _| {
                assert_eq!(app.current_board(), Some(path.clone()));
                assert_eq!(app.selected_document_tab(), Some(0));
            });
        }
        click(cx, "app-canvas");
        click(cx, "welcome-create");
        cx.simulate_input("Discarded");
        click(cx, "cancel-create-canvas");
        click(cx, "welcome-create");
        cx.simulate_input("Second board");
        click(cx, "confirm-create-canvas");
        let other = app.read_with(cx, |app, _| app.current_board().unwrap());
        assert_eq!(crate::ui::canvas::board_title(&other), "Second board");
        assert!(cx.debug_bounds("document-tab-1").is_none());
        click(cx, "document-tab-0");
        assert_eq!(app.read_with(cx, |app, _| app.current_board()), Some(path));
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn library_app_skips_a_note_kept_in_a_tab(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        let folder = Route::browse("notes", vec![]);
        app.update(cx, |app, cx| {
            app.navigate(folder.clone(), cx);
            app.navigate(Route::Note("notes/trip".into()), cx);
        });
        drag_into_tabs(cx, "note-toolbar");
        click(cx, "app-tasks");
        click(cx, "app-library");
        assert_eq!(app.read_with(cx, |app, _| app.route.clone()), folder);
        click(cx, "document-tab-0");
        assert_eq!(
            app.read_with(cx, |app, _| app.route.clone()),
            Route::Note("notes/trip".into())
        );
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn document_tabs_restore_specific_profiles_and_boards(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open_with(cx, |library| {
            fs::create_dir_all(library.join("people")).unwrap();
            for name in ["alice", "bob"] {
                fs::write(library.join(format!("people/{name}.md")), format!("---\ntype: person\nschema_version: 1\nid: person_{name}\nname: {name}\nalignment: [friend]\nrelation: positive\nknown_from: [unknown]\nlocation: unknown\ntags: [relationship]\n---\n\n# {name}\n")).unwrap();
            }
        });
        click(cx, "app-people");
        for name in ["alice", "bob"] {
            app.update(cx, |app, cx| {
                let graph = app
                    .library_state
                    .snapshot()
                    .unwrap()
                    .relationship_views()
                    .unwrap();
                let id = graph.views["known_from"]
                    .nodes
                    .iter()
                    .find(|node| node.label == name)
                    .unwrap()
                    .note_id
                    .clone();
                assert!(app.open_person_profile(&id, cx))
            });
            drag_into_tabs(cx, "people-toolbar");
        }
        click(cx, "document-tab-0");
        app.read_with(cx, |app, _| {
            assert_eq!(app.selected_person().unwrap().label, "alice")
        });
        click(cx, "app-people");
        app.read_with(cx, |app, _| {
            assert!(app.selected_person().is_none());
            assert!(app.selected_document_tab().is_none());
        });
        click(cx, "app-canvas");
        let boards = ["One", "Two"].map(|name| {
            fixture
                .session
                .client()
                .create_canvas(name.into())
                .unwrap()
                .file
                .relative_path
        });
        for board in &boards {
            app.update(cx, |app, cx| app.open_canvas(board.clone(), cx));
            cx.run_until_parked();
            drag_into_tabs(cx, "board-toolbar");
        }
        click(cx, "document-tab-2");
        app.read_with(cx, |app, _| {
            assert_eq!(app.current_board(), Some(boards[0].clone()))
        });
        click(cx, "close-document-2");
        app.read_with(cx, |app, _| {
            assert_eq!(app.current_board(), Some(boards[1].clone()))
        });
        click(cx, "document-tab-1");
        app.read_with(cx, |app, _| {
            assert_eq!(app.selected_person().unwrap().label, "bob")
        });
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn library_resumes_a_note_and_a_second_click_goes_home(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        let note = Route::Note("notes/trip".into());
        app.update(cx, |app, cx| app.navigate(note.clone(), cx));
        click(cx, "app-tasks");
        click(cx, "app-library");
        assert_eq!(app.read_with(cx, |app, _| app.route.clone()), note);
        click(cx, "app-library");
        assert_eq!(
            app.read_with(cx, |app, _| app.route.clone()),
            Route::library_root()
        );
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn app_shortcuts_follow_the_tab_order_and_wrap_at_both_ends(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        let note = Route::Note("notes/trip".into());
        app.update(cx, |app, cx| app.navigate(note.clone(), cx));
        cx.run_until_parked();

        for (keys, expected) in [
            ("alt-cmd-left", Route::Code),
            ("alt-cmd-left", Route::Canvas),
            ("alt-cmd-right", Route::Code),
            ("alt-cmd-right", note.clone()),
            ("alt-cmd-right", Route::RelationshipGraph),
            ("alt-cmd-right", Route::Tasks),
            ("alt-cmd-left", Route::RelationshipGraph),
            ("alt-cmd-left", note),
        ] {
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
            assert_eq!(app.read_with(cx, |app, _| app.route.clone()), expected);
        }
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn app_shortcuts_work_on_the_people_map_after_dismissing_search(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        click(cx, "app-people");
        app.update(cx, |app, cx| app.set_people_mode(people::Mode::Map, cx));
        cx.run_until_parked();

        cx.simulate_keystrokes("cmd-k alt-cmd-right");
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert!(app.search_palette.is_some());
            assert_eq!(app.route, Route::RelationshipGraph);
        });

        cx.simulate_keystrokes("escape alt-cmd-right");
        cx.run_until_parked();
        assert_eq!(app.read_with(cx, |app, _| app.route.clone()), Route::Tasks);
        fixture.session.shutdown();
    }

    #[cfg(not(target_os = "ios"))]
    #[gpui::test]
    fn interface_zoom_works_from_the_keyboard_and_project_menu(cx: &mut TestAppContext) {
        use crate::ui::zoom::{self, UiScale};

        let (app, cx, fixture) = open(cx);
        let root = app.read_with(cx, |app, _| app.launcher.cache_root().to_owned());
        cx.update(|_, cx| {
            cx.set_global(UiScale::load(&root));
            zoom::bind_keys(cx);
        });
        cx.simulate_keystrokes("+ shift-= -");
        assert_eq!(cx.read(zoom::factor), 1.1);
        click(cx, "app-tasks");
        cx.simulate_keystrokes("cmd-f");
        cx.simulate_input("+-");
        cx.simulate_keystrokes("secondary-= secondary-+ secondary--");
        assert_eq!(cx.read(zoom::factor), 1.2);
        cx.read(|cx| assert_eq!(app.read(cx).task_search_input.read(cx).text(), "+-"));
        cx.simulate_keystrokes("secondary-0 escape");
        assert_eq!(cx.read(zoom::factor), 1.);

        click(cx, "castle-settings");
        for _ in 0..6 {
            click(cx, "ui-zoom-in");
        }
        assert_eq!(cx.read(zoom::factor), 1.5);
        click(cx, "ui-zoom-reset");
        assert_eq!(cx.read(zoom::factor), 1.);
        for _ in 0..3 {
            click(cx, "ui-zoom-out");
        }
        assert_eq!(cx.read(zoom::factor), 0.8);
        cx.update(|_, cx| cx.set_global(UiScale::load(&root)));
        assert_eq!(cx.read(zoom::factor), 0.8);
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn project_shortcuts_open_settings_and_create_in_notes(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        cx.update(|_, cx| super::super::app_menu::install(cx));
        cx.simulate_keystrokes("cmd-,");
        cx.run_until_parked();
        assert!(app.read_with(cx, |app, _| app.view_settings.open));
        assert!(cx.debug_bounds("settings-modal").is_some());
        cx.simulate_keystrokes("escape cmd-n");
        cx.run_until_parked();
        assert!(app.read_with(cx, |app, _| app.library_creation.is_some()));
        cx.simulate_input("First note");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(
            app.read_with(cx, |app, _| app.route.clone()),
            Route::Note("notes/first_note".into())
        );
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn app_names_switch_apps_at_every_width(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        for width in [1240., 500.] {
            cx.simulate_resize(size(px(width), px(800.)));
            for (selector, expected) in [
                ("app-people", SidebarApp::People),
                ("app-tasks", SidebarApp::Tasks),
                ("app-calendar", SidebarApp::Calendar),
                ("app-canvas", SidebarApp::Canvas),
                ("app-code", SidebarApp::Code),
                ("app-library", SidebarApp::Library),
            ] {
                click(cx, selector);
                let route = cx.read(|cx| app.read(cx).route.clone());
                assert_eq!(SidebarApp::for_route(&route), Some(expected));
                let sidebar = cx.debug_bounds("castle-sidebar").is_some();
                assert_eq!(sidebar, width == 1240., "{selector}");
            }
            assert_eq!(
                cx.debug_bounds("top-bar-project-name").is_some(),
                width == 1240.
            );
            assert!(cx.debug_bounds("top-bar-search").unwrap().right() <= px(width));
        }
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn hiding_one_sidebar_keeps_the_others_and_a_button_to_bring_it_back(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        click(cx, "app-tasks");
        click(cx, "sidebar-toggle");
        assert!(cx.debug_bounds("castle-sidebar").is_none());
        fixture.receive_settings(&app, cx);
        assert!(cx.debug_bounds("castle-sidebar").is_none());
        click(cx, "app-calendar");
        assert!(cx.debug_bounds("castle-sidebar").is_some());
        click(cx, "app-tasks");
        assert!(cx.debug_bounds("castle-sidebar").is_none());
        click(cx, "sidebar-toggle");
        fixture.receive_settings(&app, cx);
        assert!(cx.debug_bounds("castle-sidebar").is_some());
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn a_narrow_window_opens_the_sidebar_over_the_page(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        cx.simulate_resize(size(px(700.), px(800.)));
        click(cx, "app-tasks");
        assert!(cx.debug_bounds("castle-sidebar").is_none());

        // The page keeps its width, and a click outside closes the sidebar.
        click(cx, "sidebar-toggle");
        assert!(cx.debug_bounds("castle-sidebar").is_some());
        cx.read(|cx| assert_eq!(app.read(cx).sidebar_width(), 0.));
        cx.simulate_click(gpui::point(px(600.), px(500.)), Modifiers::default());
        cx.run_until_parked();
        assert!(cx.debug_bounds("castle-sidebar").is_none());

        // So does Escape.
        click(cx, "sidebar-toggle");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(cx.debug_bounds("castle-sidebar").is_none());

        // So does opening another page.
        click(cx, "sidebar-toggle");
        click(cx, "app-calendar");
        assert!(cx.debug_bounds("castle-sidebar").is_none());

        // The saved setting is untouched.
        cx.simulate_resize(size(px(1240.), px(800.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("castle-sidebar").is_some());
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn an_app_name_closes_the_library_chooser(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        app.update(cx, |app, cx| app.show_library_chooser(cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("castle-sidebar").is_none());
        click(cx, "app-library");
        cx.read(|cx| {
            let app = app.read(cx);
            assert!(!app.library_chooser_visible);
            assert_eq!(app.route, Route::library_root());
        });
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn finding_people_shows_a_hidden_sidebar_first(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        click(cx, "app-people");
        click(cx, "sidebar-toggle");
        fixture.receive_settings(&app, cx);
        cx.simulate_keystrokes("cmd-f");
        fixture.receive_settings(&app, cx);
        assert!(cx.debug_bounds("castle-sidebar").is_some());
        cx.update(|window, cx| {
            assert!(
                app.read(cx)
                    .people
                    .search
                    .focus_handle(cx)
                    .is_focused(window)
            );
        });
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn f6_moves_into_each_sidebar_and_shift_right_leaves_it(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        for selector in [
            "app-library",
            "app-tasks",
            "app-calendar",
            "app-canvas",
            "app-code",
        ] {
            click(cx, selector);
            cx.simulate_keystrokes("f6");
            cx.run_until_parked();
            let inside = |cx: &mut VisualTestContext| {
                cx.update(|window, cx| {
                    let regions = &app.read(cx).focus_regions;
                    regions.sidebar.contains_focused(window, cx)
                })
            };
            assert!(inside(cx), "{selector}");
            cx.simulate_keystrokes("shift-right");
            cx.run_until_parked();
            assert!(!inside(cx), "{selector}");
        }
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn project_icon_can_be_chosen_and_reset_in_compact_settings(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        cx.run_until_parked();
        assert!(cx.debug_bounds("castle-icon").is_some());
        click(cx, "castle-settings");
        click(cx, "view-project");
        click(cx, "view-project-icon");
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("project-icon-tc").is_none());
            assert_eq!(window.find("project-icon-castle").checked(), Some(true));
            assert_eq!(window.find("project-icon-open-book").checked(), Some(false));
        });
        click(cx, "project-icon-heart");
        fixture.receive_settings(&app, cx);
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("project-icon-heart").checked(), Some(true));
            assert_eq!(window.find("project-icon-castle").checked(), Some(false));
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(cx.debug_bounds("castle-icon").is_none());
        cx.simulate_resize(size(px(500.), px(800.)));
        click(cx, "castle-settings");
        click(cx, "view-project");
        assert!(cx.debug_bounds("project-icon-castle").is_none());
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find("view-project-icon").label(),
                Some("Project icon, Heart")
            );
        });
        click(cx, "view-project-icon");
        click(cx, "project-icon-castle");
        fixture.receive_settings(&app, cx);
        app.read_with(cx, |app, _| {
            assert_eq!(app.library_state.preferences().project_icon, "castle")
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(cx.debug_bounds("castle-icon").is_some());
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn editing_the_project_display_name_in_settings_keeps_the_file_path(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        let path = app.read_with(cx, |app, _| {
            app.library_state.snapshot().unwrap().project_path.clone()
        });
        click(cx, "castle-settings");
        assert!(cx.debug_bounds("view-project-icon").is_none());
        click(cx, "view-open-settings");
        click(cx, "view-project-name");
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input("Field notes");
        click(cx, "save-project-name");
        fixture.receive_settings(&app, cx);
        app.read_with(cx, |app, _| {
            assert_eq!(app.project_name(), Some("Field notes"));
            assert_eq!(app.library_state.snapshot().unwrap().project_path, path);
        });
        click(cx, "app-calendar");
        app.read_with(cx, |app, _| {
            assert!(!app.view_settings.open);
            assert_eq!(app.route, Route::library_root());
        });
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn motion_settings_respect_reduce_motion_and_remember_the_choice(cx: &mut TestAppContext) {
        use crate::ui::brick::Glitch;
        let (_, cx, fixture) = open(cx);
        cx.update(|_, cx| cx.set_reduce_motion(false));
        click(cx, "castle-settings");
        click(cx, "view-open-settings");
        click(cx, "settings-motion");
        assert_eq!(cx.read(Glitch::current), Glitch::Medium);
        click(cx, "glitch-High");
        assert_eq!(cx.read(Glitch::current), Glitch::High);
        cx.update(|window, cx| {
            cx.set_reduce_motion(true);
            window.render_frame(cx);
        });
        assert_eq!(cx.read(Glitch::current), Glitch::Off);
        click(cx, "glitch-Low");
        cx.update(|_, cx| cx.set_reduce_motion(false));
        assert_eq!(cx.read(Glitch::current), Glitch::High);
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn tablet_batches_index_work_and_resumes_it_after_backgrounding(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open_layout(cx, FormFactor::Tablet, |_| {});
        app.update(cx, |app, cx| app.update_search_index(true, cx));
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(750));
        let client = fixture.session.client();
        let created = client
            .create_titled_note("notes".into(), "Cobalt chevron".into())
            .unwrap();
        let change = loop {
            let event = fixture
                .events
                .recv_timeout(Duration::from_secs(30))
                .unwrap();
            if matches!(event, RuntimeEvent::ContentChanged { .. }) {
                break event;
            }
        };
        app.update(cx, |app, cx| {
            assert!(app.search_index_update.is_some());
            app.apply_runtime_event(change, cx);
            app.lifecycle_changed(gpui::AppLifecyclePhase::Background, cx);
        });
        cx.executor().advance_clock(Duration::from_millis(250));
        cx.run_until_parked();
        app.update(cx, |app, cx| {
            assert!(app.search_index_update.is_none());
            assert!(app.search_index_pending);
            app.lifecycle_changed(gpui::AppLifecyclePhase::Active, cx);
            assert!(!app.search_index_pending);
            assert!(app.search_index_update.is_some());
        });
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert!(app.search_index_update.is_none());
            let indexed = client
                .search_if_ready(
                    app.library_state.snapshot().unwrap(),
                    castle_runtime::SearchRequest {
                        query: "cobalt chevron".into(),
                        ..Default::default()
                    },
                    castle_runtime::SearchScope::AllNotes,
                )
                .unwrap()
                .unwrap();
            assert_eq!(indexed.results[0].note_id, created.note_id);
        });
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn sync_events_only_update_the_current_project(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open_layout(cx, FormFactor::Tablet, |_| {});
        let offline = |epoch| RuntimeEvent::CloudStatusChanged {
            epoch,
            status: serde_json::json!({"enabled":true, "project":"test", "error":"offline"}),
        };
        app.update(cx, |app, cx| {
            app.apply_runtime_event(offline(castle_runtime::SessionEpoch::next()), cx);
            assert!(!app.project_cloud.linked());
            app.apply_runtime_event(offline(fixture.session.epoch()), cx);
            assert!(app.project_cloud.offline());
        });
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn project_menu_shows_live_sync_and_opens_devices(cx: &mut TestAppContext) {
        use castle_runtime::{LivePeer, LiveView};

        let (app, cx, fixture) = open(cx);
        cx.run_until_parked();
        assert!(cx.debug_bounds("live-peers").is_none());
        let search = cx.debug_bounds("top-bar-search").unwrap();
        assert_eq!(search.right(), px(1240. - GAP));
        click(cx, "castle-settings");
        let sync = cx.debug_bounds("view-cloud").unwrap();
        assert!(cx.debug_bounds("view-project").unwrap().bottom() <= sync.top());
        assert!(sync.bottom() <= cx.debug_bounds("view-open-settings").unwrap().top());
        assert!(sync.contains(&cx.debug_bounds("live-peers").unwrap().center()));
        cx.update(|window, cx| {
            window.render_frame(cx);
            let row = window.find("view-cloud");
            assert_eq!(row.label(), Some("Sync & devices"));
            assert_eq!(row.description(), Some("Not connected"));
        });
        app.update(cx, |app, cx| {
            app.project_cloud.simulate_linked_project();
            app.project_cloud.peers.push(LivePeer {
                id: "tablet".into(),
                label: "Alex".into(),
                device: Some("iPad".into()),
                view: LiveView::Tasks,
            });
            cx.notify();
        });
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find("view-cloud").description(),
                Some("Synced\nAlex · iPad · Tasks")
            );
        });
        click(cx, "live-peers");
        assert!(cx.debug_bounds("view-cloud").is_none());
        assert!(cx.debug_bounds("cloud-projects").is_some());
        cx.update(|window, cx| window.click("cloud-back", cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("live-peers").is_none());
        assert_eq!(cx.debug_bounds("top-bar-search").unwrap(), search);
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn settings_show_available_sections_and_escape_restores_focus(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        click(cx, "castle-settings");
        click(cx, "view-project");
        for id in [
            "view-project-icon",
            "view-switch-library",
            "view-cloud",
            "open-trash",
            "view-project-name",
        ] {
            assert!(cx.debug_bounds(id).is_some(), "{id}");
        }
        for id in [
            "view-sidebar",
            "view-auto-hide",
            "view-reading-progress",
            "view-note-outline",
            "view-knowledge-insights",
            "dictation-terms",
            "dictation-clean",
            "view-markdown-help",
        ] {
            assert!(cx.debug_bounds(id).is_none(), "{id}");
        }
        click(cx, "view-back");
        click(cx, "view-open-settings");
        assert!(cx.debug_bounds("settings-modal").is_some());
        click(cx, "settings-dictation");
        assert!(cx.debug_bounds("dictation-language").is_some());
        assert!(cx.debug_bounds("dictation-shortcut").is_some());
        #[cfg(target_os = "macos")]
        {
            click(cx, "settings-controller");
            assert!(cx.debug_bounds("controller-status").is_some());
        }
        cx.simulate_keystrokes("escape");
        cx.update(|window, cx| {
            let settings = &app.read(cx).view_settings;
            assert!(!settings.open);
            assert!(settings.trigger().is_focused(window));
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(app.read_with(cx, |app, _| app.view_settings.open));
        // The first click outside closes Settings without changing apps.
        click(cx, "app-calendar");
        app.read_with(cx, |app, _| {
            assert!(!app.view_settings.open);
            assert_eq!(app.route, Route::library_root());
        });
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn toolbar_buttons_expose_view_and_history_state(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        click(cx, "sidebar-section-notes");
        cx.update(|window, cx| {
            window.render_frame(cx);
            let forward = window.find("chrome-Forward");
            assert_eq!(forward.role(), Some(gpui::Role::Button));
            assert_eq!(forward.label(), Some("Forward"));
            assert_eq!(forward.disabled(), Some(true));
            window.click("grid-view", cx);
        });
        fixture.receive_settings(&app, cx);
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("grid-view").checked(), Some(true));
            assert_eq!(window.find("list-view").checked(), Some(false));
        });
        click(cx, "chrome-Back");
        assert_eq!(
            app.read_with(cx, |app, _| app.route.clone()),
            Route::library_root()
        );
        click(cx, "chrome-Forward");
        assert_eq!(
            app.read_with(cx, |app, _| app.route.clone()),
            Route::browse("notes", vec![])
        );
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn calendar_keeps_its_view_when_switching_sections(cx: &mut TestAppContext) {
        let (_app, cx, fixture) = open(cx);
        click(cx, "app-calendar");
        cx.update(|window, cx| window.click("Year", cx));
        click(cx, "app-tasks");
        click(cx, "app-calendar");
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("Year").checked(), Some(true));
        });
        fixture.session.shutdown();
    }

    /// Opens the calendar on 23 December 2026, which has eight events. The
    /// 11th has a task.
    fn open_december(
        cx: &mut TestAppContext,
    ) -> (Entity<CastleApp>, &mut VisualTestContext, Fixture) {
        let (app, cx, fixture) = open_with(cx, |library| {
            fs::create_dir_all(library.join("events/2026")).unwrap();
            fs::create_dir_all(library.join("tasks")).unwrap();
            for hour in 10..18 {
                fs::write(
                    library.join(format!("events/2026/event_{hour}.md")),
                    format!(
                        "---\ntype: calendar_event\nschema_version: 1\nid: event_{hour}\n\
                         title: Event {hour}\ndate: \"2026-12-23\"\nstart: \"{hour}:00\"\n\
                         kind: work\n---\n\n# Event {hour}\n"
                    ),
                )
                .unwrap();
            }
            fs::write(
                library.join("tasks/call.md"),
                "---\ntype: task\nschema_version: 1\nid: task_call\ntitle: Call\n\
                 status: todo\ndue_date: \"2026-12-11\"\n---\n\n# Call\n",
            )
            .unwrap();
        });
        app.update(cx, |app, cx| {
            let date = chrono::NaiveDate::from_ymd_opt(2026, 12, 23);
            app.navigate(Route::Calendar { date, event: None }, cx);
        });
        cx.run_until_parked();
        (app, cx, fixture)
    }

    fn choose_view(cx: &mut VisualTestContext, view: &'static str) {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click(view, cx);
        });
        cx.run_until_parked();
    }

    fn shows_view(cx: &mut VisualTestContext, view: &'static str) -> bool {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.find(view).checked() == Some(true)
        })
    }

    #[gpui::test]
    fn calendar_tabs_restore_dates_and_views_without_replacing_the_app(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open_december(cx);
        let period =
            |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.calendar.period().label());
        let selected =
            |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.selected_document_tab());
        for (index, view) in ["Day", "Week", "Month", "Year"].into_iter().enumerate() {
            choose_view(cx, view);
            assert_eq!(selected(cx), None);
            drag_into_tabs(
                cx,
                if view == "Week" {
                    "app-calendar"
                } else {
                    "calendar-toolbar"
                },
            );
            assert_eq!(selected(cx), Some(index));
        }
        click(cx, "calendar-next");
        assert_eq!(period(cx), "2027");
        assert_eq!(selected(cx), None);
        click(cx, "app-tasks");
        for (selector, label) in [
            ("document-tab-0", "Wed 23 Dec 2026"),
            ("document-tab-1", "21 to 27 December 2026"),
            ("document-tab-2", "December 2026"),
            ("document-tab-3", "2026"),
        ] {
            let button = cx.debug_bounds(selector).unwrap();
            assert!(
                button.center().x > cx.debug_bounds("app-code").unwrap().right(),
                "{selector} hidden at {button:?}"
            );
            click(cx, selector);
            assert_eq!(period(cx), label, "{selector}");
        }
        click(cx, "app-calendar");
        assert_eq!(period(cx), "2027");
        assert_eq!(selected(cx), None);
        click(cx, "document-tab-2");
        click(cx, "calendar-next");
        assert_eq!(period(cx), "January 2027");
        drag_into_tabs(cx, "calendar-toolbar");
        assert_eq!(selected(cx), Some(4));
        cx.simulate_keystrokes("ctrl-tab");
        cx.run_until_parked();
        assert_eq!(period(cx), "Wed 23 Dec 2026");
        click(cx, "close-document-0");
        assert_eq!(period(cx), "21 to 27 December 2026");
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn dragging_the_same_calendar_month_from_another_day_reuses_its_tab(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open_december(cx);
        choose_view(cx, "Month");
        drag_into_tabs(cx, "calendar-toolbar");
        click(cx, "app-calendar");
        assert_eq!(
            app.read_with(cx, |app, _| app.selected_document_tab()),
            None
        );
        choose_view(cx, "Day");
        click(cx, "calendar-next");
        choose_view(cx, "Month");
        drag_into_tabs(cx, "calendar-toolbar");
        assert!(cx.debug_bounds("document-tab-1").is_none());
        click(cx, "app-tasks");
        click(cx, "document-tab-0");
        choose_view(cx, "Day");
        assert_eq!(
            app.read_with(cx, |app, _| app.calendar.period().label()),
            "Thu 24 Dec 2026"
        );
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn a_month_fits_the_window_whatever_its_days_hold(cx: &mut TestAppContext) {
        let (_app, cx, fixture) = open_december(cx);
        choose_view(cx, "Month");
        for (width, height) in [(1240., 800.), (1240., 1100.), (500., 800.)] {
            cx.simulate_resize(size(px(width), px(height)));
            cx.run_until_parked();
            let grid = cx.debug_bounds("calendar-month-grid").unwrap();
            let busy = cx.debug_bounds("month-create-2026-12-23").unwrap();
            let last = cx.debug_bounds("month-create-2027-01-03").unwrap();
            assert_eq!(grid.bottom(), px(height - GAP));
            assert_eq!(busy.size.height, last.size.height);
            assert!(last.bottom() <= grid.bottom() && last.right() <= px(width) + px(1.));
            assert!(
                grid.bottom() - last.bottom() < px(5.),
                "the weeks fill the grid"
            );
            let more = cx.debug_bounds("month-more-2026-12-23").unwrap();
            assert!(more.bottom() <= busy.bottom(), "the count is not cut off");
        }
        // Too short for five weeks of two lines: the month scrolls instead.
        cx.simulate_resize(size(px(1240.), px(360.)));
        cx.run_until_parked();
        let week = cx.debug_bounds("month-create-2026-12-02").unwrap();
        assert_eq!(week.size.height, px(83.));
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn the_calendar_moves_in_date_order_and_expands_a_selected_day(cx: &mut TestAppContext) {
        let (_, cx, fixture) = open_december(cx);
        choose_view(cx, "Month");
        let grid = cx.debug_bounds("calendar-month-grid").unwrap();
        cx.update(|_, cx| cx.set_reduce_motion(false));
        click(cx, "calendar-next");
        draw_frames(cx, 2);
        assert!(cx.debug_bounds("calendar-month-grid").unwrap().left() > grid.left());
        click(cx, "calendar-previous");
        draw_frames(cx, 2);
        assert!(cx.debug_bounds("calendar-month-grid").unwrap().left() < grid.left());
        draw_frames(cx, 20);
        assert_eq!(cx.debug_bounds("calendar-month-grid").unwrap(), grid);
        click(cx, "month-day-2026-12-10");
        draw_frames(cx, 2);
        let partial = cx.debug_bounds("calendar-time-grid").unwrap();
        assert!(partial.left() > grid.left() && partial.size.width < grid.size.width);
        assert!(cx.debug_bounds("calendar-month-grid").is_some());
        draw_frames(cx, 20);
        assert!(cx.debug_bounds("calendar-month-grid").is_none());
        assert_eq!(
            cx.debug_bounds("calendar-time-grid").unwrap().size.width,
            grid.size.width
        );
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn a_month_opens_days_and_starts_events(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open_december(cx);
        for day in ["month-day-2026-12-10", "month-more-2026-12-23"] {
            choose_view(cx, "Month");
            click(cx, day);
            assert!(shows_view(cx, "Day"), "{day}");
        }
        choose_view(cx, "Month");
        click(cx, "month-create-2026-12-10");
        assert!(shows_view(cx, "Month"));
        cx.update(|window, _| {
            assert_eq!(window.find("calendar-date").value(), Some("2026-12-10"));
            assert_eq!(window.find("calendar-start").value(), Some("09:00"));
        });
        cx.simulate_keystrokes("escape");
        // An entry opens itself, not a new event beneath it.
        let task = app.read_with(cx, |app, _| {
            app.library_state.snapshot().unwrap().tasks[0]
                .note_id
                .clone()
        });
        click(cx, format!("calendar-entry-2026-12-11-{task}").leak());
        app.read_with(cx, |app, _| {
            assert_eq!(app.route, Route::Tasks);
        });
        fixture.session.shutdown();
    }

    fn press(cx: &mut VisualTestContext, from: &'static str) {
        let from = cx.debug_bounds(from).unwrap().center();
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
    }

    fn drag_to(cx: &mut VisualTestContext, to: &'static str) {
        let to = cx.debug_bounds(to).unwrap().center();
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
    }

    fn release(cx: &mut VisualTestContext, over: &'static str) {
        let over = cx.debug_bounds(over).unwrap().center();
        cx.simulate_mouse_up(over, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
    }

    /// The date, start, end date and end in the open event form.
    fn event_times(cx: &mut VisualTestContext) -> [String; 4] {
        cx.update(|window, cx| {
            window.render_frame(cx);
            [
                "calendar-date",
                "calendar-start",
                "calendar-end-date",
                "calendar-end",
            ]
            .map(|field| window.find(field).value().unwrap_or_default().to_owned())
        })
    }

    fn open_calendar_trip(cx: &mut TestAppContext) -> (&mut VisualTestContext, Fixture, String) {
        let (app, cx, fixture) = open_with(cx, |library| {
            fs::create_dir_all(library.join("events/2026")).unwrap();
            fs::write(
                library.join("events/2026/trip.md"),
                "---\ntype: calendar_event\nschema_version: 1\nid: event_trip\n\
                 title: Trip\ndate: \"2026-12-22\"\nstart: \"09:00\"\n\
                 end_date: \"2026-12-24\"\nend: \"12:00\"\nkind: work\n---\n\n# Trip\n",
            )
            .unwrap();
        });
        let note = app.update(cx, |app, cx| {
            let date = chrono::NaiveDate::from_ymd_opt(2026, 12, 23);
            app.navigate(Route::Calendar { date, event: None }, cx);
            app.library_state.snapshot().unwrap().calendar_events[0]
                .note_id
                .clone()
        });
        cx.simulate_resize(size(px(1240.), px(1700.)));
        cx.run_until_parked();
        (cx, fixture, note)
    }

    #[gpui::test]
    fn moving_a_multi_day_event_from_the_middle_saves_both_dates(cx: &mut TestAppContext) {
        let (cx, fixture, note) = open_calendar_trip(cx);
        let wed = format!("calendar-entry-2026-12-23-{note}").leak();
        press(cx, wed);
        let to = cx.debug_bounds("calendar-slot-2026-12-24-720").unwrap();
        // The middle segment fills Wednesday, so its center is noon.
        let noon = gpui::point(to.center().x, to.top());
        cx.simulate_mouse_move(noon, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        cx.simulate_mouse_up(noon, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        assert!(cx.debug_bounds("calendar-date").is_none());
        let (saved, _) = fixture.session.client().read_calendar_event(note).unwrap();
        assert_eq!(saved.date, "2026-12-23");
        assert_eq!(saved.start_time, "09:00");
        assert_eq!(saved.end_date.as_deref(), Some("2026-12-25"));
        assert_eq!(saved.end_time.as_deref(), Some("12:00"));
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn a_multi_day_event_can_be_dragged_between_week_columns(cx: &mut TestAppContext) {
        let (cx, fixture, note) = open_calendar_trip(cx);
        let entry = |day| -> &'static str { format!("calendar-entry-2026-12-{day}-{note}").leak() };
        let (tue, wed, thu, fri) = (entry(22), entry(23), entry(24), entry(25));
        let modifiers = Modifiers::default();
        let wednesday = cx.debug_bounds(wed).unwrap();
        let thursday = cx.debug_bounds(thu).unwrap();
        let width = thursday.center().x - wednesday.center().x;

        // Grab the middle day and move the entire span one column right.
        press(cx, wed);
        let over = wednesday.center() + gpui::point(width, px(0.));
        cx.simulate_mouse_move(over, MouseButton::Left, modifiers);
        cx.run_until_parked();
        assert!(cx.debug_bounds(tue).is_none());
        assert_eq!(cx.debug_bounds(fri).unwrap().bottom(), thursday.bottom());
        cx.simulate_keystrokes("escape");
        cx.simulate_mouse_up(over, MouseButton::Left, modifiers);
        cx.run_until_parked();
        assert!(cx.debug_bounds(fri).is_none());
        assert!(cx.debug_bounds("calendar-date").is_none());

        // Pull the end back over the already occupied middle column.
        let end = gpui::point(thursday.center().x, thursday.bottom() - px(2.));
        let earlier = end - gpui::point(width, px(0.));
        cx.simulate_mouse_down(end, MouseButton::Left, modifiers);
        cx.run_until_parked();
        cx.simulate_mouse_move(earlier, MouseButton::Left, modifiers);
        cx.run_until_parked();
        assert!(cx.debug_bounds(thu).is_none());
        assert_eq!(cx.debug_bounds(wed).unwrap().bottom(), thursday.bottom());
        cx.simulate_mouse_up(earlier, MouseButton::Left, modifiers);
        cx.run_until_parked();
        let (saved, _) = fixture.session.client().read_calendar_event(note).unwrap();
        assert_eq!(saved.date, "2026-12-22");
        assert_eq!(saved.start_time, "09:00");
        assert_eq!(saved.end_date.as_deref(), Some("2026-12-23"));
        assert_eq!(saved.end_time.as_deref(), Some("12:00"));
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn resizing_a_calendar_event_previews_cancels_and_saves(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open_december(cx);
        cx.simulate_resize(size(px(1240.), px(1700.)));
        cx.run_until_parked();
        let note = app.read_with(cx, |app, _| {
            app.library_state
                .snapshot()
                .unwrap()
                .calendar_events
                .iter()
                .find(|event| event.id == "event_10")
                .unwrap()
                .note_id
                .clone()
        });
        let entry: &'static str = format!("calendar-entry-2026-12-23-{note}").leak();
        let bounds = cx.debug_bounds(entry).unwrap();
        let modifiers = Modifiers::default();
        // Extend across the next event, then abandon the change.
        let bottom = gpui::point(bounds.center().x, bounds.bottom() - px(2.));
        let later = bottom + gpui::point(px(0.), px(28.));
        cx.simulate_mouse_down(bottom, MouseButton::Left, modifiers);
        cx.run_until_parked();
        cx.simulate_mouse_move(later, MouseButton::Left, modifiers);
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds(entry).unwrap().size.height, px(84.));
        cx.simulate_keystrokes("escape");
        cx.simulate_mouse_up(later, MouseButton::Left, modifiers);
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds(entry).unwrap(), bounds);
        assert!(cx.debug_bounds("calendar-date").is_none());

        choose_view(cx, "Day");
        let bounds = cx.debug_bounds(entry).unwrap();
        let top = gpui::point(bounds.center().x, bounds.top() + px(2.));
        let earlier = top - gpui::point(px(0.), px(15.));
        cx.simulate_mouse_down(top, MouseButton::Left, modifiers);
        cx.run_until_parked();
        cx.simulate_mouse_move(earlier, MouseButton::Left, modifiers);
        cx.run_until_parked();
        let preview = cx.debug_bounds(entry).unwrap();
        assert_eq!(preview.top(), bounds.top() - px(14.));
        assert_eq!(preview.bottom(), bounds.bottom());
        cx.simulate_mouse_up(earlier, MouseButton::Left, modifiers);
        cx.run_until_parked();
        assert!(cx.debug_bounds("calendar-date").is_none());
        let (saved, _) = fixture.session.client().read_calendar_event(note).unwrap();
        assert_eq!(saved.start_time, "09:45");
        assert_eq!(saved.end_time.as_deref(), Some("11:00"));
        click(cx, entry);
        assert_eq!(event_times(cx), ["2026-12-23", "09:45", "", "11:00"]);
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn event_popovers_leave_the_week_and_month_grids_in_place(cx: &mut TestAppContext) {
        let (_, cx, fixture) = open_december(cx);
        for (view, grid, spot, draft, right) in [
            (
                "Week",
                "calendar-time-grid",
                "calendar-slot-2026-12-21-555",
                "calendar-entry-2026-12-21-new-event",
                true,
            ),
            (
                "Month",
                "calendar-month-grid",
                "month-create-2027-01-03",
                "calendar-entry-2027-01-03-new-event",
                false,
            ),
        ] {
            choose_view(cx, view);
            let before = cx.debug_bounds(grid).unwrap();
            let slot = cx.debug_bounds(spot).unwrap();
            click(cx, spot);
            let popup = cx.debug_bounds("calendar-event-popover").unwrap();
            let entry = cx.debug_bounds(draft).unwrap();
            assert_eq!(cx.debug_bounds(grid).unwrap(), before);
            assert_eq!(cx.debug_bounds(spot).unwrap(), slot);
            if right {
                assert!(popup.left() > entry.right());
            } else {
                assert!(popup.right() < entry.left());
            }
            assert!(popup.top() < entry.bottom() && popup.bottom() > entry.top());
            // Clicking outside dismisses without starting a replacement draft.
            click(cx, spot);
            assert!(cx.debug_bounds("calendar-event-popover").is_none());
            assert!(cx.debug_bounds(draft).is_none());
            assert_eq!(cx.debug_bounds(grid).unwrap(), before);
        }
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn an_event_popover_saves_while_open_and_flushes_typing_on_outside_click(
        cx: &mut TestAppContext,
    ) {
        let (app, cx, fixture) = open_december(cx);
        let note = app.read_with(cx, |app, _| {
            app.library_state
                .snapshot()
                .unwrap()
                .calendar_events
                .iter()
                .find(|event| event.id == "event_10")
                .unwrap()
                .note_id
                .clone()
        });
        let grid = cx.debug_bounds("calendar-time-grid").unwrap();
        let entry: &'static str = format!("calendar-entry-2026-12-23-{note}").leak();
        click(cx, entry);
        assert_eq!(cx.debug_bounds("calendar-time-grid").unwrap(), grid);
        let popup = cx.debug_bounds("calendar-event-popover").unwrap();
        assert!(popup.left() > cx.debug_bounds(entry).unwrap().right());
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input("Review");
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
        let client = fixture.session.client();
        assert_eq!(
            client.read_calendar_event(note.clone()).unwrap().0.title,
            "Review"
        );
        assert!(app.read_with(cx, |app, cx| app.may_close(cx)));
        cx.simulate_resize(size(px(500.), px(360.)));
        cx.run_until_parked();
        let popup = cx.debug_bounds("calendar-event-popover").unwrap();
        assert!(popup.left() >= px(0.) && popup.right() <= px(500.));
        assert!(popup.top() >= px(0.) && popup.bottom() <= px(360.));
        cx.update(|window, _| {
            assert_eq!(window.find("calendar-title").value(), Some("Review"));
            assert!(window.try_find("calendar-save-event").is_none());
        });
        cx.simulate_resize(size(px(1240.), px(800.)));
        cx.simulate_input(" notes");
        click(cx, "calendar-slot-2026-12-21-555");
        assert!(cx.debug_bounds("calendar-event-popover").is_none());
        let (saved, _) = client.read_calendar_event(note).unwrap();
        assert_eq!(saved.title, "Review notes");
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn a_drag_across_a_week_shows_the_event_it_makes(cx: &mut TestAppContext) {
        let (_app, cx, fixture) = open_december(cx);
        // Tall enough to show every hour.
        cx.simulate_resize(size(px(1240.), px(1700.)));
        cx.run_until_parked();
        const TUESDAY: &str = "calendar-entry-2026-12-22-new-event";
        const WEDNESDAY: &str = "calendar-entry-2026-12-23-new-event";
        const HOUR: f32 = 56.;

        press(cx, "calendar-slot-2026-12-22-540");
        let start = cx.debug_bounds("calendar-slot-2026-12-22-540").unwrap();
        let draft = cx.debug_bounds(TUESDAY).unwrap();
        assert_eq!((draft.top(), draft.size.height), (start.top(), px(HOUR)));

        // Wednesday has an event at 10:00, which the drag passes over.
        drag_to(cx, "calendar-slot-2026-12-23-645");
        let tuesday = cx.debug_bounds(TUESDAY).unwrap();
        let wednesday = cx.debug_bounds(WEDNESDAY).unwrap();
        assert_eq!(tuesday.size.height, px(15. * HOUR));
        assert_eq!(wednesday.size.height, px(11. * HOUR));
        cx.simulate_keystrokes("escape");
        assert!(cx.debug_bounds(TUESDAY).is_none());
        release(cx, "calendar-slot-2026-12-23-645");
        assert!(cx.debug_bounds("calendar-date").is_none());

        press(cx, "calendar-slot-2026-12-22-540");
        drag_to(cx, "calendar-slot-2026-12-23-645");
        release(cx, "calendar-slot-2026-12-23-645");
        assert_eq!(
            event_times(cx),
            ["2026-12-22", "09:00", "2026-12-23", "11:00"]
        );

        // The form opens next to the day where the drag ended.
        let popup = cx.debug_bounds("calendar-event-popover").unwrap();
        assert!(popup.left() > wednesday.right());
        let grid = cx.debug_bounds("calendar-time-grid").unwrap();
        let sunday = cx.debug_bounds("calendar-slot-2026-12-27-540").unwrap();
        assert!(sunday.right() <= grid.right());
        // The draft stays while the form is open, and follows it.
        assert_eq!(
            cx.debug_bounds(WEDNESDAY).unwrap().size.height,
            px(11. * HOUR)
        );
        click(cx, "calendar-end");
        cx.update(|window, cx| {
            window.click("picker-hour-plus", cx);
            window.click("picker-apply", cx);
        });
        cx.run_until_parked();
        assert_eq!(
            cx.debug_bounds(WEDNESDAY).unwrap().size.height,
            px(12. * HOUR)
        );
        // Now that it holds changes, a press elsewhere leaves it alone.
        press(cx, "calendar-slot-2026-12-25-540");
        assert!(
            cx.debug_bounds("calendar-entry-2026-12-25-new-event")
                .is_none()
        );
        assert!(cx.debug_bounds(TUESDAY).is_some());
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn a_drag_across_a_month_makes_one_event_of_its_days(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open_december(cx);
        choose_view(cx, "Month");
        press(cx, "month-create-2026-12-24");
        drag_to(cx, "month-create-2026-12-22");
        // The 23rd has more events than fit, and still shows this one.
        for day in 22..=24 {
            let draft = format!("calendar-entry-2026-12-{day}-new-event");
            assert!(cx.debug_bounds(draft.leak()).is_some(), "{day}");
        }
        release(cx, "month-create-2026-12-22");
        assert_eq!(
            event_times(cx),
            ["2026-12-22", "09:00", "2026-12-24", "17:00"]
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();

        // Neither a day's number nor its entries get in the way of a drag.
        let task = app.read_with(cx, |app, _| {
            app.library_state.snapshot().unwrap().tasks[0]
                .note_id
                .clone()
        });
        let task: &'static str = format!("calendar-entry-2026-12-11-{task}").leak();
        for over in [task, "month-day-2026-12-11"] {
            press(cx, "month-create-2026-12-09");
            drag_to(cx, over);
            release(cx, over);
            assert_eq!(
                event_times(cx),
                ["2026-12-09", "09:00", "2026-12-11", "17:00"]
            );
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
        }
        // Pressing a day's number opens the day and starts nothing.
        click(cx, "month-day-2026-12-10");
        assert!(shows_view(cx, "Day"));
        assert!(cx.debug_bounds("calendar-date").is_none());
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn calendar_now_line_stays_with_today_and_its_time_label(cx: &mut TestAppContext) {
        let (_, cx, fixture) = open(cx);
        click(cx, "app-calendar");
        for view in ["Week", "Day"] {
            choose_view(cx, view);
            let today = cx.debug_bounds("calendar-today-heading").unwrap();
            let label = cx.debug_bounds("calendar-now-label").unwrap();
            let line = cx.debug_bounds("calendar-now-line").unwrap();
            assert_eq!(line.left(), today.left());
            if view == "Week" {
                assert_eq!(line.right(), today.right());
            }
            assert!((line.top() - label.center().y).abs() <= px(1.));
        }
        click(cx, "calendar-next");
        assert!(cx.debug_bounds("calendar-now-line").is_none());
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn the_calendar_arrows_stay_under_the_pointer(cx: &mut TestAppContext) {
        let (_app, cx, fixture) = open_december(cx);
        choose_view(cx, "Month");
        let next = cx.debug_bounds("calendar-next").unwrap();
        for _ in 0..12 {
            click(cx, "calendar-next");
            assert_eq!(cx.debug_bounds("calendar-next").unwrap(), next);
        }
        assert!(cx.debug_bounds("month-day-2027-12-23").is_some());
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn a_year_opens_its_months_and_days(cx: &mut TestAppContext) {
        let (_app, cx, fixture) = open_december(cx);
        choose_view(cx, "Year");
        cx.update(|window, cx| window.click("year-month-2026-02-01", cx));
        assert!(shows_view(cx, "Month"));
        assert!(cx.debug_bounds("month-day-2026-02-14").is_some());
        choose_view(cx, "Year");
        click(cx, "year-day-2026-03-05");
        assert!(shows_view(cx, "Day"));
        choose_view(cx, "Month");
        assert!(cx.debug_bounds("month-day-2026-03-05").is_some());
        fixture.session.shutdown();
    }

    #[gpui::test]
    fn calendar_buttons_keep_grid_and_form_interactions(cx: &mut TestAppContext) {
        let (app, cx, fixture) = open(cx);
        click(cx, "app-calendar");
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("Year", cx);
            window.render_frame(cx);
            assert_eq!(window.find("Year").checked(), Some(true));
            let year = chrono::Local::now().format("%Y").to_string();
            let month = gpui::SharedString::from(format!("year-month-{year}-01-01"));
            window.click(month, cx);
            window.render_frame(cx);
            assert_eq!(window.find("Month").checked(), Some(true));
            window.click("calendar-create-event", cx);
            window.render_frame(cx);
            assert_eq!(window.find("Work").checked(), Some(true));
            window.click("Every week", cx);
            window.render_frame(cx);
            assert_eq!(window.find("Every week").checked(), Some(true));
        });
        cx.simulate_keystrokes("escape");
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("calendar-save-event").is_none());
            window.click("calendar-keep-editing", cx);
            window.render_frame(cx);
            assert_eq!(window.find("Every week").checked(), Some(true));
            assert!(window.try_find("calendar-save-event").is_some());
        });
        cx.simulate_keystrokes("escape");
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("calendar-discard", cx);
            window.render_frame(cx);
            assert!(window.try_find("calendar-discard").is_none());
            assert!(window.try_find("calendar-save-event").is_none());
            assert!(app.read(cx).shell_focus.is_focused(window));
        });
        fixture.session.shutdown();
    }
}

mod actions;
mod canvas_tab;
mod dock;
mod documents;
mod more_menu;
mod navigation;
mod search;
mod settings;
mod stack;
mod tab_bar;
mod top_bar;
use actions::ActionRow;
use dock::{Dock, dock};
pub(super) use more_menu::load_phone_navigation;
pub(super) use navigation::{PhoneNavigation, PhoneTab};
pub(super) use search::PhoneSearch;
pub(in crate::ui) use top_bar::{TopBar, icon_action, text_action};

use navigation::POP_FROM;
use std::time::Duration;

use super::{
    CastleApp,
    brick::GAP,
    calendar::{AfterEdit, CalendarState},
    route_history::{Destination, Navigation},
};
use crate::{route::Route, theme::*};
use gpui::{
    AnimationExt, Context, Div, SpringAnimation, SpringConfig, Window, div, prelude::*, px,
    relative, rgb,
};

/// Slides a pushed or revealed screen into place without overshooting,
/// like `UINavigationController`.
const SCREEN_SLIDE: SpringConfig = SpringConfig::new(300.0, 34.6, 1.0);
/// Shows behind the screens, should a slide ever uncover the stage.
const BACKDROP: u32 = 0x050505;
/// How dark the screen beneath gets while it sits fully covered.
const BENEATH_SHADE: f32 = 0.12;
/// How long a push or a spring-back runs, near enough for the eye; the screen
/// beneath is drawn only for this long.
const SLIDE_DURATION: Duration = Duration::from_millis(600);

impl CastleApp {
    pub(super) fn select_phone_tab(&mut self, tab: PhoneTab, cx: &mut Context<Self>) {
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        let old = phone.active;
        if old != tab {
            phone.search_path = None;
        }
        self.route = phone.select(tab);
        self.library_context = None;
        self.search_palette = None;
        if old != tab {
            self.save_open_note(cx);
            if old == PhoneTab::Canvas {
                self.leave_canvas_surface();
            }
            if old == PhoneTab::Canvas || tab == PhoneTab::Canvas {
                self.refresh_canvas_web_previews(cx);
            }
            if tab == PhoneTab::Calendar {
                self.calendar.start_clock(cx);
            }
            if old == PhoneTab::Calendar {
                self.flush_calendar_edits(AfterEdit::Stay, cx);
                self.calendar.stop_clock();
            }
            self.stop_playback(cx);
        }
        cx.notify();
    }

    pub(super) fn open_phone_destination(
        &mut self,
        destination: Destination,
        cx: &mut Context<Self>,
    ) -> bool {
        let tab = PhoneTab::for_route(&destination.route);
        if tab == PhoneTab::Calendar && self.calendar.busy() {
            return false;
        }
        self.select_phone_tab(tab, cx);
        if let Route::Calendar { date, event } = &destination.route {
            if date.is_some() || event.is_some() {
                if !self.can_leave_calendar_form(
                    AfterEdit::Navigate(Navigation::Push(destination.clone())),
                    cx,
                ) {
                    return false;
                }
                self.calendar = CalendarState::phone_day(*date, event.clone(), cx);
            }
            self.route = destination.route.clone();
            self.history_mut().commit(Navigation::Replace(destination));
            return true;
        }
        // Document pushes still use the shared editor's save/discard guards.
        if tab == PhoneTab::Documents {
            self.navigate_workspace(Navigation::Push(destination), cx)
        } else {
            true
        }
    }

    /// Whether the phone shows its tabs, which it does once a library opens.
    pub(super) fn phone_shows_tabs(&self) -> bool {
        self.on_phone()
            && self.library_state.snapshot().is_some()
            && !self.library_chooser_visible
            && self.library_state.error().is_none()
    }

    pub(super) fn render_phone(
        &self,
        phone: &PhoneNavigation,
        heading: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let tab = phone.active;
        let library = self
            .library_state
            .snapshot()
            .filter(|_| self.phone_shows_tabs());
        let Some(library) = library else {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(self.render_content(heading, window, cx));
        };
        let insets = window.insets();
        // The keyboard covers the tab bar, as it does in UIKit.
        let keyboard = insets.ime.bottom > insets.safe_area.bottom;
        let dock = dock();
        dock::hold_still_when_turning();
        // Turns the tab icons upright after the phone turns.
        let turn = if cx.reduce_motion() {
            0.
        } else {
            dock::icon_turn(dock, window)
        };
        let depth = self.screen_depth(tab);
        let (serial, from) = phone.screen.borrow_mut().advance((tab, depth));
        let screen = |layer: usize, window: &mut Window, cx: &mut Context<Self>| {
            let beneath = layer < depth;
            let content = match tab {
                _ if beneath && self.returning_to_results() => self
                    .render_phone_search(library, window, cx)
                    .into_any_element(),
                PhoneTab::Search if beneath => match self.phone_search_origin() {
                    Some(PhoneTab::Todo) => self
                        .render_phone_todo(library, false, window, cx)
                        .into_any_element(),
                    Some(PhoneTab::People) => self
                        .render_phone_people(library, false, cx)
                        .into_any_element(),
                    Some(PhoneTab::Calendar) => self
                        .render_phone_calendar(library, false, window, cx)
                        .into_any_element(),
                    _ => {
                        let route = &phone.history(PhoneTab::Documents).current().route;
                        self.phone_documents_bar(library, route, cx)
                            .over(self.render_library(
                                library,
                                route,
                                &self.library_scroll,
                                window,
                                cx,
                            ))
                            .into_any_element()
                    }
                },
                PhoneTab::Todo => self
                    .render_phone_todo(library, beneath, window, cx)
                    .into_any_element(),
                PhoneTab::Calendar => self
                    .render_phone_calendar(library, beneath, window, cx)
                    .into_any_element(),
                PhoneTab::Documents if beneath => self
                    .render_phone_documents_beneath(library, phone, window, cx)
                    .into_any_element(),
                PhoneTab::Documents => self
                    .render_phone_documents(library, heading, window, cx)
                    .into_any_element(),
                PhoneTab::Agents => self
                    .render_remote_agents(beneath, window, cx)
                    .into_any_element(),
                PhoneTab::People => self
                    .render_phone_people(library, beneath, cx)
                    .into_any_element(),
                PhoneTab::Canvas => self.render_canvas(library, window, cx).into_any_element(),
                PhoneTab::Search => self
                    .render_phone_search(library, window, cx)
                    .into_any_element(),
                PhoneTab::Settings => self.render_phone_settings(library, cx).into_any_element(),
            };
            // The previous screen can be visible during an edge swipe but
            // cannot take the white, even when it contains the same item.
            div()
                .id(("phone-layer", layer))
                .absolute()
                .top_0()
                .bottom_0()
                .w_full()
                .flex()
                .flex_col()
                .bg(rgb(CANVAS))
                .when(beneath, |page| page.child(self.brick.passive_layer(true)))
                .child(content)
                .when(beneath, |page| page.child(self.brick.passive_layer(false)))
        };
        // The screen beneath shifts aside and darkens as the top one covers
        // it, and comes back as the top one leaves.
        let shade = |screen: gpui::Stateful<Div>, offset: f32| {
            screen.left(relative(offset)).child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(gpui::black().opacity(BENEATH_SHADE * offset / POP_FROM)),
            )
        };
        // A swipe or a pop needs a screen beneath; at the root, any left
        // over from a gesture that never finished is ignored.
        let below = depth.checked_sub(1);
        let swipe = phone.back_progress.zip(below);
        let pop = phone.popping.zip(below);
        let (beneath, top) = match (swipe, pop) {
            (Some((progress, below)), _) => (
                Some(
                    shade(screen(below, window, cx), POP_FROM * (1. - progress)).into_any_element(),
                ),
                screen(depth, window, cx)
                    .left(relative(progress))
                    .into_any_element(),
            ),
            (None, Some((pop, below))) => {
                let progress = pop.position(pop.started.elapsed()).unwrap_or(1.);
                (
                    Some(
                        shade(screen(below, window, cx), POP_FROM * (1. - progress))
                            .into_any_element(),
                    ),
                    screen(depth, window, cx)
                        .left(relative(progress))
                        .into_any_element(),
                )
            }
            (None, None) if serial == 0 || cx.reduce_motion() => {
                (None, screen(depth, window, cx).left_0().into_any_element())
            }
            (None, None) => {
                // A pushed screen, or one a cancelled swipe let go of,
                // slides over the screen beneath while it can still be seen.
                let beneath = below
                    .filter(|_| from > 0. && phone.screen.borrow().sliding(SLIDE_DURATION))
                    .map(|below| {
                        screen(below, window, cx)
                            .with_spring(
                                ("phone-beneath", serial),
                                SpringAnimation::new(SCREEN_SLIDE)
                                    .to(POP_FROM)
                                    .from(POP_FROM * (1. - from))
                                    .with_epsilon(0.0005),
                                shade,
                            )
                            .into_any_element()
                    });
                let top = screen(depth, window, cx)
                    .with_spring(
                        ("phone-screen", serial),
                        SpringAnimation::new(SCREEN_SLIDE)
                            .to(0.0_f32)
                            .from(from)
                            .with_epsilon(0.0005),
                        |screen, offset: f32| {
                            screen
                                .left(relative(offset))
                                // A screen revealed without the one that
                                // covered it brightens as it settles.
                                .when(offset < 0., |screen| screen.opacity(1. + offset))
                        },
                    )
                    .into_any_element();
                (beneath, top)
            }
        };
        let quick_task = (tab == PhoneTab::Todo)
            .then(|| self.render_phone_quick_task(library, window, cx))
            .flatten();
        let show_dock = !keyboard && quick_task.is_none();
        let stable = phone.back_progress.is_none() && phone.popping.is_none();
        let toast = (tab == PhoneTab::Todo && stable)
            .then(|| self.render_phone_task_toast(window, cx))
            .flatten();
        let stage = div()
            .id("phone-stage")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(rgb(BACKDROP))
            .children(beneath)
            .child(top)
            .when(depth > 0 && phone.popping.is_none(), |stage| {
                stage.on_back_gesture(cx.listener(Self::phone_back_gesture))
            });
        let side = |edge| {
            px(if show_dock && dock == edge {
                dock::GUTTER
            } else {
                GAP
            })
        };
        let editing = phone.editing_tabs();
        let tab_height = if editing {
            px(58.)
        } else {
            self.metrics().course
        };
        let above_tabs = tab_height + px(dock::EDGE + GAP);
        let actions = if show_dock && !dock.is_side() {
            let row = if editing {
                ActionRow::EditingTabs
            } else {
                ActionRow::Bottom
            };
            self.phone_actions(tab, row, cx)
        } else {
            None
        };
        // While arranging tabs, keep the labeled preview of both rows visible.
        let menu_bottom = if editing && actions.is_some() {
            above_tabs + self.metrics().course + px(GAP)
        } else {
            above_tabs
        };
        let page = div()
            .relative()
            .size_full()
            // The tabs offer their position first so a page selection wins.
            .when(show_dock, |page| {
                page.child(self.render_phone_tab_bar(phone, dock, turn, tab_height, cx))
            })
            .child(
                div()
                    .absolute()
                    .top(px(GAP))
                    .left(side(Dock::Left))
                    .right(side(Dock::Right))
                    .bottom(if show_dock && !dock.is_side() {
                        above_tabs
                    } else {
                        px(GAP)
                    })
                    .flex()
                    .flex_col()
                    .gap(px(GAP))
                    .child(stage)
                    .when_some(toast, |page, toast| {
                        page.child(div().id("phone-toast").flex_none().child(toast))
                    })
                    .children(actions),
            )
            .when(show_dock, |page| {
                page.when_some(phone.more, |page, menu| {
                    page.child(self.render_phone_more_menu(phone, menu, dock, menu_bottom, cx))
                })
            });
        page.children(quick_task)
    }
}

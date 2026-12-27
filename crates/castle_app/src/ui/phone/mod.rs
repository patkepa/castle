mod canvas_tab;
mod dock;
mod documents;
mod more_menu;
mod navigation;
mod orb;
mod search;
mod settings;
mod stack;
mod tab_bar;
mod top_bar;
pub(in crate::ui) use dock::{Dock, dock};
pub(super) use more_menu::load_phone_navigation;
pub(super) use navigation::{PhoneNavigation, PhoneTab};
pub(super) use search::PhoneSearch;
pub(in crate::ui) use top_bar::{TOP_BAR_HEIGHT, TopBar, icon_action, text_action};

use navigation::POP_FROM;
use std::time::Duration;

use super::{
    CastleApp,
    calendar::CalendarState,
    route_history::{Destination, Navigation},
};
use crate::{route::Route, theme::*};
use gpui::{
    AnimationExt, Context, Div, Pixels, SpringAnimation, SpringConfig, Window, div, prelude::*, px,
    relative, rgb,
};

/// How far scrolling content must reach past the tab bar floating over it,
/// so its last row can scroll clear of the bar.
pub(in crate::ui) const TAB_BAR_CLEARANCE: f32 = 96.;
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

/// The bottom padding that keeps a phone scroll view's last row clear of the
/// tab bar floating over it; zero in landscape, where the bar stands at the
/// side.
pub(in crate::ui) fn tab_bar_clearance() -> Pixels {
    px(if dock().is_side() {
        0.
    } else {
        TAB_BAR_CLEARANCE
    })
}

impl CastleApp {
    /// Shows the chat in its own tab.
    pub(super) fn open_phone_chat(&mut self, cx: &mut Context<Self>) {
        self.select_phone_tab(PhoneTab::Chat, cx);
    }

    /// Returns from the chat to the tab it was opened from.
    pub(super) fn close_phone_chat(&mut self, cx: &mut Context<Self>) {
        if let Some(origin) = self.phone.as_ref().map(|phone| phone.chat_origin) {
            self.select_phone_tab(origin, cx);
        }
    }

    pub(super) fn select_phone_tab(&mut self, tab: PhoneTab, cx: &mut Context<Self>) {
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        let old = phone.active;
        self.route = phone.select(tab);
        if tab == PhoneTab::Chat {
            self.load_chat_key(cx);
        } else if old == PhoneTab::Chat {
            self.ai_chat.dismiss_chat_panels();
        }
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
                if !self.can_leave_calendar_form(cx) {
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
        // Turns the bar's and the orb's icons upright after the phone turns.
        let turn = dock::icon_turn(dock, window);
        let depth = self.phone_depth(tab);
        let (serial, from) = phone.screen.borrow_mut().advance((tab, depth));
        let screen = |layer: usize, window: &mut Window, cx: &mut Context<Self>| {
            let beneath = layer < depth;
            let content = match tab {
                PhoneTab::Todo => self
                    .render_phone_todo(library, beneath, cx)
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
                PhoneTab::Chat => self
                    .render_chat_content("Castle chat", cx)
                    .into_any_element(),
                PhoneTab::People => self
                    .render_phone_people(library, beneath, cx)
                    .into_any_element(),
                PhoneTab::Canvas => self
                    .render_phone_canvas(library, window, cx)
                    .into_any_element(),
                PhoneTab::Search => self
                    .render_phone_search(library, window, cx)
                    .into_any_element(),
                PhoneTab::Settings => self.render_phone_settings(library, cx).into_any_element(),
            };
            // Content runs to the bottom of the screen, under the floating
            // tab bar. Screens that do not scroll stop above it instead. The
            // screen beneath must not occlude: the stage hears the back
            // swipe only while the finger is over its own hitbox.
            div()
                .id(("phone-layer", layer))
                .absolute()
                .top_0()
                .bottom_0()
                .w_full()
                .flex()
                .flex_col()
                .bg(rgb(CANVAS))
                .when(
                    !keyboard
                        && !dock.is_side()
                        && !(if beneath {
                            self.phone_scrolls_under_tabs_beneath(tab)
                        } else {
                            self.phone_scrolls_under_tabs(tab)
                        }),
                    |screen| screen.pb(px(TAB_BAR_CLEARANCE)),
                )
                .child(content)
        };
        // The screen beneath shifts aside and darkens as the top one covers
        // it, and comes back as the top one leaves, like UIKit's.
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
                    .shadow_lg()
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
                        .shadow_lg()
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
                                // covered it brightens as it settles; a
                                // pushed one casts a shadow over the one
                                // beneath.
                                .when(offset < 0., |screen| screen.opacity(1. + offset))
                                .when(offset > 0., |screen| screen.shadow_lg())
                        },
                    )
                    .into_any_element();
                (beneath, top)
            }
        };
        // In landscape the bar's column keeps its strip of the screen's width
        // clear, and the screen keeps its full height.
        let gutter = |edge: Dock| px(if dock == edge { dock::GUTTER } else { 0. });
        // Sit low, inside the home indicator's safe area, like iOS 26.
        let bottom = (insets.safe_area.bottom - px(12.)).max(px(10.));
        let stage = div()
            .id("phone-stage")
            .absolute()
            .top_0()
            .bottom_0()
            .left(gutter(Dock::Left))
            .right(gutter(Dock::Right))
            .overflow_hidden()
            .bg(rgb(BACKDROP))
            .children(beneath)
            .child(top)
            .when(tab != PhoneTab::Canvas, |stage| {
                stage.when_some(self.attrea.visit(cx), |stage, player| {
                    let clearance = if dock.is_side() {
                        px(0.)
                    } else {
                        bottom + px(tab_bar::TAB_BAR_HEIGHT)
                    };
                    stage.child(
                        div()
                            .absolute()
                            .inset_0()
                            .top(px(TOP_BAR_HEIGHT))
                            .bottom(clearance)
                            .child(player),
                    )
                })
            })
            .when(depth > 0 && phone.popping.is_none(), |stage| {
                stage.on_back_gesture(cx.listener(Self::phone_back_gesture))
            });
        // Hidden while a swipe or a pop moves the screen it belongs to.
        let orb = self
            .phone_orb(tab, cx)
            .filter(|_| phone.back_progress.is_none() && phone.popping.is_none())
            .map(|orb| orb.turned(turn));
        // Rises with the keyboard over the list, hiding the bar beneath it.
        let quick_task = (tab == PhoneTab::Todo)
            .then(|| self.render_phone_quick_task(library, window, cx))
            .flatten();
        let toast = (tab == PhoneTab::Todo)
            .then(|| self.render_phone_task_toast(window, cx))
            .flatten()
            .filter(|_| phone.back_progress.is_none() && phone.popping.is_none());
        div()
            .relative()
            .size_full()
            .child(stage)
            .when(!keyboard && quick_task.is_none(), |page| {
                // Beneath the "More" menu, whose backdrop dims it.
                page.when_some(toast, |page, toast| {
                    page.child(orb::place_beside(toast, dock, bottom))
                })
                .when_some(orb, |page, orb| page.child(orb::place(orb, dock, bottom)))
                .when_some(phone.more, |page, menu| {
                    page.child(self.render_phone_more_menu(phone, menu, dock, bottom, cx))
                })
                .child(self.render_phone_tab_bar(phone, dock, turn, bottom, cx))
            })
            .children(quick_task)
    }
}

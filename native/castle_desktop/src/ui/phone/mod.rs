mod canvas_tab;
mod dock;
mod documents;
mod more_menu;
mod navigation;
mod orb;
mod stack;
mod tab_bar;
mod top_bar;
pub(in crate::ui) use dock::{Dock, dock};
pub(super) use more_menu::load_phone_navigation;
pub(super) use navigation::{PhoneNavigation, PhoneTab};
pub(in crate::ui) use top_bar::{TopBar, icon_action, text_action};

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
/// Shows behind a screen while a back swipe drags it aside.
const BACKDROP: u32 = 0x050505;

/// The bottom padding that keeps a phone scroll view's last row clear of the
/// tab bar; zero on desktop and iPad, and in landscape, where the bar stands
/// at the side.
pub(in crate::ui) fn scroll_clearance(on_phone: bool) -> Pixels {
    px(if on_phone && !dock().is_side() {
        TAB_BAR_CLEARANCE
    } else {
        0.
    })
}

pub(super) fn is_phone() -> bool {
    #[cfg(target_os = "ios")]
    {
        unsafe extern "C" {
            fn castle_is_phone() -> bool;
        }
        // UIKit's interface idiom is stable for the lifetime of the process.
        unsafe { castle_is_phone() }
    }
    #[cfg(not(target_os = "ios"))]
    {
        false
    }
}

impl CastleApp {
    pub(super) fn select_phone_tab(&mut self, tab: PhoneTab, cx: &mut Context<Self>) {
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        let old = phone.active;
        self.route = phone.select(tab);
        self.library_context = None;
        self.search_palette = None;
        if old != tab {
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
        if tab == PhoneTab::Calendar && self.calendar.busy {
            return false;
        }
        self.select_phone_tab(tab, cx);
        if let Route::Calendar { date, event } = &destination.route {
            if date.is_some() || event.is_some() {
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
        self.phone.is_some()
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
        let content = match library {
            None => {
                return div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(self.render_content(heading, window, cx));
            }
            Some(library) => match tab {
                PhoneTab::Todo => self.render_phone_todo(library, cx).into_any_element(),
                PhoneTab::Calendar => self.render_phone_calendar(library, cx).into_any_element(),
                PhoneTab::Documents => self
                    .render_phone_documents(library, heading, window, cx)
                    .into_any_element(),
                PhoneTab::Chat => self
                    .render_chat_content("Agents Chat", cx)
                    .into_any_element(),
                PhoneTab::People => self.render_phone_people(library, cx).into_any_element(),
                PhoneTab::Canvas => self
                    .render_phone_canvas(library, window, cx)
                    .into_any_element(),
            },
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
        // Content runs to the bottom of the screen, under the floating tab
        // bar. Screens that do not scroll stop above it instead.
        let screen = div()
            .absolute()
            .top_0()
            .bottom_0()
            .w_full()
            .flex()
            .flex_col()
            .bg(rgb(CANVAS))
            .when(
                !keyboard && !dock.is_side() && !self.phone_scrolls_under_tabs(tab),
                |screen| screen.pb(px(TAB_BAR_CLEARANCE)),
            )
            .child(content);
        let screen = match phone.back_progress {
            Some(progress) => screen
                .left(relative(progress))
                .shadow_lg()
                .into_any_element(),
            None if serial == 0 => screen.left_0().into_any_element(),
            None => screen
                .with_spring(
                    ("phone-screen", serial),
                    SpringAnimation::new(SCREEN_SLIDE)
                        .to(0.0_f32)
                        .from(from)
                        .with_epsilon(0.0005),
                    |screen, offset: f32| {
                        screen
                            .left(relative(offset))
                            // A revealed screen brightens as it settles; a
                            // pushed one casts a shadow over the one beneath.
                            .when(offset < 0., |screen| screen.opacity(1. + offset))
                            .when(offset > 0., |screen| screen.shadow_lg())
                    },
                )
                .into_any_element(),
        };
        // In landscape the bar's column keeps its strip of the screen's width
        // clear, and the screen keeps its full height.
        let gutter = |edge: Dock| px(if dock == edge { dock::GUTTER } else { 0. });
        let stage = div()
            .id("phone-stage")
            .absolute()
            .top_0()
            .bottom_0()
            .left(gutter(Dock::Left))
            .right(gutter(Dock::Right))
            .overflow_hidden()
            .bg(rgb(BACKDROP))
            .child(screen)
            .when(depth > 0, |stage| {
                stage.on_back_gesture(cx.listener(Self::phone_back_gesture))
            });
        // Sit low, inside the home indicator's safe area, like iOS 26.
        let bottom = (insets.safe_area.bottom - px(12.)).max(px(10.));
        // Hidden while a swipe drags the screen it belongs to.
        let orb = self
            .phone_orb(tab, cx)
            .filter(|_| phone.back_progress.is_none())
            .map(|orb| orb.turned(turn));
        // Rises with the keyboard over the list, hiding the bar beneath it.
        let quick_task = library
            .filter(|_| tab == PhoneTab::Todo)
            .and_then(|library| self.render_phone_quick_task(library, window, cx));
        div()
            .relative()
            .size_full()
            .child(stage)
            .when(!keyboard && quick_task.is_none(), |page| {
                // Beneath the "More" menu, whose backdrop dims it.
                page.when_some(orb, |page, orb| page.child(orb::place(orb, dock, bottom)))
                    .when_some(phone.more, |page, menu| {
                        page.child(self.render_phone_more_menu(phone, menu, dock, bottom, cx))
                    })
                    .child(self.render_phone_tab_bar(phone, dock, turn, bottom, cx))
            })
            .children(quick_task)
    }
}

mod documents;
mod navigation;
pub(super) use navigation::{PhoneNavigation, PhoneTab};

use super::{
    CastleApp,
    calendar::CalendarState,
    route_history::{Destination, Navigation},
};
use crate::{route::Route, theme::*};
use gpui::{Context, Div, Window, div, prelude::*, px, rgb};
use gpui_kit::component::button::{Button, ButtonVariants};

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
            .filter(|_| !self.library_chooser_visible && self.library_state.error().is_none());
        let content = match library {
            None => self.render_content(heading, window, cx),
            Some(library) => match tab {
                PhoneTab::Todo => self.render_phone_todo(library, cx).into_any_element(),
                PhoneTab::Calendar => self.render_phone_calendar(library, cx).into_any_element(),
                PhoneTab::Documents => self
                    .render_phone_documents(heading, window, cx)
                    .into_any_element(),
                PhoneTab::Chat => self
                    .render_chat_content("Agents Chat", cx)
                    .into_any_element(),
            },
        };
        let tabs = div()
            .flex_none()
            .flex()
            .w_full()
            .border_t_1()
            .border_color(rgb(LINE))
            .bg(rgb(NAV))
            .children(PhoneTab::ALL.map(|item| {
                let active = item == tab;
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .justify_center()
                    .items_center()
                    .h(px(52.))
                    .border_t_2()
                    .border_color(rgb(if active { ACCENT } else { NAV }))
                    .child(
                        Button::new(item.label())
                            .ghost()
                            .compact()
                            .label(item.label())
                            .toggled(active)
                            .w_full()
                            .h(px(48.))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select_phone_tab(item, cx);
                                this.focus_shell(window, cx);
                            })),
                    )
            }));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .min_h_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(content),
            )
            .when(library.is_some(), |page| page.child(tabs))
    }
}

pub(in crate::ui) fn header(tab: PhoneTab) -> Div {
    div()
        .flex_none()
        .min_h(px(48.))
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .child(div().flex_1().text_lg().child(tab.label()))
}

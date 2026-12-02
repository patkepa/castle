mod documents;
mod navigation;
pub(super) use navigation::{PhoneNavigation, PhoneTab};

use super::{
    CastleApp,
    calendar::CalendarState,
    route_history::{Destination, Navigation},
};
use crate::{route::Route, theme::*};
use gpui::{
    AnimationExt, AnimationPhase, Context, Div, Rgba, SpringAnimation, SpringConfig,
    Transformation, Window, div, prelude::*, px, relative, rgb, rgba, size,
};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};

/// Glides the selection capsule between tabs with a slight settle.
const TAB_SLIDE: SpringConfig = SpringConfig::new(420.0, 34.0, 1.0);
/// Underdamped so the selected icon pops past its resting size, like UIKit.
const TAB_POP: SpringConfig = SpringConfig::new(520.0, 18.0, 1.0);
const TAB_BAR_HEIGHT: f32 = 54.0;
const TAB_BAR_INSET: f32 = 5.0;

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
                PhoneTab::People => self.render_phone_people(library, cx).into_any_element(),
            },
        };
        let tabs = self.render_phone_tab_bar(tab, cx);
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

impl CastleApp {
    /// A floating capsule tab bar in the style of iOS: icons only, with a
    /// spring-driven highlight that slides to the selected tab.
    fn render_phone_tab_bar(&self, active: PhoneTab, cx: &mut Context<Self>) -> Div {
        let count = PhoneTab::ALL.len() as f32;
        let highlight = div()
            .absolute()
            .top_0()
            .bottom_0()
            .w(relative(1.0 / count))
            .p(px(1.))
            .child(
                div()
                    .size_full()
                    .rounded_full()
                    .bg(rgba(0x4f91df24))
                    .border_1()
                    .border_color(rgba(0x4f91df33)),
            )
            .with_spring(
                "phone-tab-highlight",
                SpringAnimation::new(TAB_SLIDE)
                    .to(active.index() as f32)
                    .with_epsilon(0.002),
                move |this, index| this.left(relative(index / count)),
            );
        let tabs = PhoneTab::ALL.map(|item| {
            let selected = item == active;
            let muted: Rgba = rgb(MUTED);
            let accent: Rgba = rgb(ACCENT_HOVER);
            let index = item.index();
            let glyph = super::icons::icon(item.icon(), 24, MUTED).with_spring(
                ("phone-tab-icon", index),
                SpringAnimation::new(TAB_POP).to(selected),
                move |icon, phase: AnimationPhase| {
                    let scale = phase.interpolate(1.0_f32, 1.1);
                    icon.with_transformation(Transformation::scale(size(scale, scale)))
                        .text_color(phase.interpolate_clamped(muted, accent))
                },
            );
            Button::new(("phone-tab", index))
                .custom(ButtonCustomVariant::new(cx))
                .accessibility_label(item.label())
                .toggled(selected)
                .flex_1()
                .min_w_0()
                .h_full()
                .rounded_full()
                .child(glyph)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.select_phone_tab(item, cx);
                    this.focus_shell(window, cx);
                }))
        });
        div().flex_none().w_full().px_4().pt_1p5().pb_1().child(
            div()
                .h(px(TAB_BAR_HEIGHT))
                .p(px(TAB_BAR_INSET))
                .rounded_full()
                .bg(rgba(0x161616f5))
                .border_1()
                .border_color(rgba(0xffffff14))
                .shadow_lg()
                .child(
                    div()
                        .relative()
                        .size_full()
                        .flex()
                        .child(highlight)
                        .children(tabs),
                ),
        )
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

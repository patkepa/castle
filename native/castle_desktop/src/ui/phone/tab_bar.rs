//! The floating capsule tab bar in the style of iOS 26: icons only, with a
//! spring-driven highlight that slides to the selected tab.
//!
//! A finger on the bar owns the whole touch. Lifting it in place taps the
//! tab beneath it; tapping the tab already showing returns it to its root.
//! Sliding it along the bar switches tabs as it passes over them while the
//! highlight follows the finger.
//!
//! The bar holds the first four tabs of the user's order. Its fifth place,
//! "More", opens a menu of the remaining tabs; while one of those shows, or
//! while the menu is open, "More" holds the highlight.

use super::{
    PhoneNavigation, PhoneTab,
    navigation::{Slot, TabScrub},
};
use crate::{theme::*, ui::CastleApp};
use gpui::{
    AnimationExt, AnimationPhase, Bounds, Context, DispatchPhase, Div, Pixels, Rgba,
    SpringAnimation, SpringConfig, TouchDragEvent, TouchPhase, Transformation, Window, canvas, div,
    prelude::*, px, relative, rgb, rgba, size,
};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};

/// Glides the selection capsule between tabs with a slight settle.
const TAB_SLIDE: SpringConfig = SpringConfig::new(420.0, 34.0, 1.0);
/// Stiff enough that the highlight stays under a sliding finger.
const TAB_FOLLOW: SpringConfig = SpringConfig::new(900.0, 60.0, 1.0);
/// Underdamped so the selected icon pops past its resting size, like UIKit.
const TAB_POP: SpringConfig = SpringConfig::new(520.0, 18.0, 1.0);
pub(super) const TAB_BAR_HEIGHT: f32 = 62.0;
const TAB_BAR_INSET: f32 = 6.0;
/// How far a finger travels before a press on the bar becomes a slide.
const SLIDE_SLOP: f32 = 6.0;

impl CastleApp {
    /// Opens `tab`, or returns it to its root when it is already showing.
    pub(super) fn tap_phone_tab(
        &mut self,
        tab: PhoneTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        if phone.active == tab {
            phone.more = None;
            self.phone_pop_to_root(window, cx);
        } else {
            self.select_phone_tab(tab, cx);
        }
        self.focus_shell(window, cx);
    }

    fn tap_phone_slot(&mut self, slot: Slot, window: &mut Window, cx: &mut Context<Self>) {
        match slot {
            Slot::Tab(tab) => self.tap_phone_tab(tab, window, cx),
            Slot::More => self.toggle_phone_more_menu(window, cx),
        }
    }

    fn scrub_phone_tabs(
        &mut self,
        event: &TouchDragEvent,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        let order = phone.order;
        let slot_at = |x: Pixels| {
            let fraction = ((x - bounds.left()) / bounds.size.width).clamp(0., 1.);
            let count = Slot::COUNT;
            let index = ((fraction * count as f32) as usize).min(count - 1);
            (fraction, Slot::at(&order, index))
        };
        match event.phase {
            TouchPhase::Started => {
                if !bounds.contains(&event.start_position) {
                    return;
                }
                // Claim the touch so it neither taps nor scrolls what lies
                // under the bar, and keep the graph from panning with it.
                window.prevent_default();
                cx.stop_propagation();
                phone.scrub = Some(TabScrub {
                    start: event.start_position,
                    sliding: None,
                });
            }
            TouchPhase::Moved => {
                let Some(scrub) = phone.scrub.as_mut() else {
                    return;
                };
                let travel = event.position - scrub.start;
                if scrub.sliding.is_none()
                    && f32::from(travel.x).abs() < SLIDE_SLOP
                    && f32::from(travel.y).abs() < SLIDE_SLOP
                {
                    return;
                }
                let (fraction, slot) = slot_at(event.position.x);
                scrub.sliding = Some(fraction);
                // Sliding onto "More" leaves the tab showing until a tap.
                if let Slot::Tab(tab) = slot
                    && tab != phone.active
                {
                    self.select_phone_tab(tab, cx);
                }
            }
            TouchPhase::Ended => {
                let Some(scrub) = phone.scrub.take() else {
                    return;
                };
                if scrub.sliding.is_none() {
                    self.tap_phone_slot(slot_at(event.position.x).1, window, cx);
                } else {
                    self.focus_shell(window, cx);
                }
            }
            TouchPhase::Cancelled => {
                if phone.scrub.take().is_none() {
                    return;
                }
            }
        }
        cx.notify();
    }

    pub(super) fn render_phone_tab_bar(
        &self,
        phone: &PhoneNavigation,
        bottom: Pixels,
        cx: &mut Context<Self>,
    ) -> Div {
        let active = phone.active;
        let order = phone.order;
        let selected_slot = if phone.more.is_some() {
            Slot::COUNT - 1
        } else {
            Slot::index_of(&order, active)
        };
        let count = Slot::COUNT as f32;
        let pressed = phone.scrub.is_some();
        let sliding = phone.scrub.and_then(|scrub| scrub.sliding);
        // While sliding, the highlight centers under the finger.
        let (spring, target) = match sliding {
            Some(fraction) => (TAB_FOLLOW, (fraction * count - 0.5).clamp(0., count - 1.)),
            None => (TAB_SLIDE, selected_slot as f32),
        };
        let highlight = div()
            .absolute()
            .top_0()
            .bottom_0()
            .w(relative(1.0 / count))
            .p(px(if pressed { 0. } else { 1. }))
            .child(
                div()
                    .size_full()
                    .rounded_full()
                    .bg(rgba(if pressed { 0x4f91df40 } else { 0x4f91df24 }))
                    .border_1()
                    .border_color(rgba(if pressed { 0x8bbcf070 } else { 0x4f91df33 })),
            )
            .with_spring(
                "phone-tab-highlight",
                SpringAnimation::new(spring).to(target).with_epsilon(0.002),
                move |this, index| this.left(relative(index / count)),
            );
        let tabs = (0..Slot::COUNT).map(|place| {
            let slot = Slot::at(&order, place);
            let selected = place == selected_slot;
            let muted: Rgba = rgb(MUTED);
            let accent: Rgba = rgb(ACCENT_HOVER);
            // Keyed by tab, so a tab's icon keeps its state when it moves.
            let (index, icon_name, label) = match slot {
                Slot::Tab(tab) => (tab.index(), tab.icon(), tab.label()),
                Slot::More => (PhoneTab::ALL.len(), "more", "More"),
            };
            let glyph = super::super::icons::icon(icon_name, 24, MUTED).with_spring(
                ("phone-tab-icon", index),
                SpringAnimation::new(TAB_POP).to(selected),
                move |icon, phase: AnimationPhase| {
                    let scale = phase.interpolate(1.0_f32, 1.1);
                    icon.with_transformation(Transformation::scale(size(scale, scale)))
                        .text_color(phase.interpolate_clamped(muted, accent))
                },
            );
            // Touches are handled by the bar itself; this click serves
            // VoiceOver, keyboards and pointers.
            Button::new(("phone-tab", index))
                .custom(ButtonCustomVariant::new(cx))
                .accessibility_label(label)
                .toggled(selected)
                .flex_1()
                .min_w_0()
                .h_full()
                .rounded_full()
                .child(glyph)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.tap_phone_slot(slot, window, cx);
                }))
        });
        let owner = cx.entity().downgrade();
        let touches = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let owner = owner.clone();
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    owner
                        .update(cx, |this, cx| {
                            this.scrub_phone_tabs(event, bounds, window, cx)
                        })
                        .ok();
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(bottom)
            .px_4()
            .child(
                div()
                    .id("phone-tab-bar")
                    .occlude()
                    .h(px(TAB_BAR_HEIGHT))
                    .p(px(TAB_BAR_INSET))
                    .rounded_full()
                    // Translucent, so content scrolling beneath shows through.
                    .bg(rgba(0x1c1c1ed0))
                    .border_1()
                    .border_color(rgba(if pressed { 0xffffff2e } else { 0xffffff1a }))
                    .shadow_lg()
                    .child(
                        div()
                            .relative()
                            .size_full()
                            .flex()
                            .child(highlight)
                            .children(tabs)
                            .child(touches),
                    ),
            )
    }
}

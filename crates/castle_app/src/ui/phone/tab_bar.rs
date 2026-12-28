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
//!
//! In landscape the bar stands upright on the phone's physical bottom edge;
//! see [`super::dock`].

use super::{
    PhoneNavigation, PhoneTab,
    dock::{self, COLUMN, Dock, EDGE, END},
    navigation::{Slot, TabScrub},
};
use crate::{theme::*, ui::CastleApp};
use gpui::{
    AnimationExt, AnimationPhase, Bounds, Context, DispatchPhase, Div, FontWeight, HitboxBehavior,
    Pixels, Point, Rgba, SpringAnimation, SpringConfig, TouchDragEvent, TouchPhase, Transformation,
    Window, canvas, div, prelude::*, px, radians, relative, rgb, rgba, size,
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
/// iOS's badge red.
const BADGE: u32 = 0xff453a;

impl CastleApp {
    /// Opens `tab`, or returns it to its root when it is already showing.
    pub(in crate::ui) fn tap_phone_tab(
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
        // Opening Search, or tapping it again, raises the keyboard.
        if tab == PhoneTab::Search {
            self.focus_phone_search(window, cx);
        } else {
            self.focus_shell(window, cx);
        }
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
        let dock = dock::dock();
        let count = Slot::COUNT;
        // How far along the bar a point lies, in slot order.
        let slot_at = |point: Point<Pixels>| {
            let along = match dock {
                Dock::Bottom => (point.x - bounds.left()) / bounds.size.width,
                Dock::Left | Dock::Right => (point.y - bounds.top()) / bounds.size.height,
            }
            .clamp(0., 1.);
            let fraction = match dock {
                Dock::Right => 1. - along,
                Dock::Bottom | Dock::Left => along,
            };
            let index = ((fraction * count as f32) as usize).min(count - 1);
            (fraction, Slot::at(&order, index))
        };
        match event.phase {
            TouchPhase::Started => {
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
                let (fraction, slot) = slot_at(event.position);
                let travel = event.position - scrub.start;
                let along = if dock.is_side() { travel.y } else { travel.x };
                if scrub.sliding.is_none()
                    && (slot == slot_at(scrub.start).1 || along.abs() < px(SLIDE_SLOP))
                {
                    return;
                }
                scrub.sliding = Some(fraction);
                // Sliding onto "More" leaves the tab showing until a tap.
                if let Slot::Tab(tab) = slot
                    && tab != phone.active
                {
                    self.select_phone_tab(tab, cx);
                    if tab == PhoneTab::Search {
                        self.refresh_phone_search(true, cx);
                    }
                }
            }
            TouchPhase::Ended => {
                let Some(scrub) = phone.scrub.take() else {
                    return;
                };
                if scrub.sliding.is_none() {
                    if bounds
                        .dilate(px(TAB_BAR_INSET + 1.))
                        .contains(&event.position)
                    {
                        self.tap_phone_slot(slot_at(scrub.start).1, window, cx);
                    }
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
        dock: Dock,
        turn: f32,
        bottom: Pixels,
        cx: &mut Context<Self>,
    ) -> Div {
        let active = phone.active;
        let order = phone.order;
        let selected_slot = if phone.more.is_some_and(|menu| !menu.from_top) {
            Slot::COUNT - 1
        } else {
            Slot::index_of(&order, active)
        };
        let count = Slot::COUNT as f32;
        let due = self.phone_todo_badge();
        let pressed = phone.scrub.is_some();
        let sliding = phone.scrub.and_then(|scrub| scrub.sliding);
        // While sliding, the highlight centers under the finger.
        let (spring, target) = match sliding {
            Some(fraction) => (TAB_FOLLOW, (fraction * count - 0.5).clamp(0., count - 1.)),
            None => (TAB_SLIDE, selected_slot as f32),
        };
        let highlight = div().absolute();
        let highlight = match dock {
            Dock::Bottom => highlight.top_0().bottom_0().w(relative(1.0 / count)),
            Dock::Left | Dock::Right => highlight.left_0().right_0().h(relative(1.0 / count)),
        };
        let highlight = highlight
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
                move |this, index| {
                    let start = relative(dock.place(index, count) / count);
                    match dock {
                        Dock::Bottom => this.left(start),
                        Dock::Left | Dock::Right => this.top(start),
                    }
                },
            );
        let mut tabs: Vec<_> = (0..Slot::COUNT)
            .map(|place| {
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
                        icon.with_transformation(
                            Transformation::scale(size(scale, scale)).with_rotation(radians(turn)),
                        )
                        .text_color(phase.interpolate_clamped(muted, accent))
                    },
                );
                // Todo carries how many tasks are late or due today.
                let badge = (slot == Slot::Tab(PhoneTab::Todo) && due > 0).then_some(due);
                let glyph = div()
                    .relative()
                    .child(glyph)
                    .when_some(badge, |glyph, due| {
                        glyph.child(
                            div()
                                .absolute()
                                .top(px(-5.))
                                .left(px(14.))
                                .min_w(px(18.))
                                .h(px(18.))
                                .px(px(5.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .bg(rgb(BADGE))
                                .text_size(px(11.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(TEXT))
                                .child(if due > 99 {
                                    "99+".to_owned()
                                } else {
                                    due.to_string()
                                }),
                        )
                    });
                let label = match badge {
                    Some(due) => format!("{label}, {due} due"),
                    None => label.to_owned(),
                };
                // Touches are handled by the bar itself; this click serves
                // VoiceOver, keyboards and pointers.
                let button = Button::new(("phone-tab", index))
                    .custom(ButtonCustomVariant::new(cx))
                    .accessibility_label(label)
                    .toggled(selected)
                    .flex_1()
                    .rounded_full()
                    .child(glyph)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.tap_phone_slot(slot, window, cx);
                    }));
                match dock {
                    Dock::Bottom => button.min_w_0().h_full(),
                    Dock::Left | Dock::Right => button.min_h_0().w_full(),
                }
            })
            .collect();
        if dock == Dock::Right {
            tabs.reverse();
        }
        let owner = cx.entity().downgrade();
        let touches = canvas(
            // The six-point inset and one-point border belong to the tabs too.
            |bounds, window, _| {
                window.insert_hitbox(
                    bounds.dilate(px(TAB_BAR_INSET + 1.)),
                    HitboxBehavior::Normal,
                )
            },
            move |bounds, hitbox, window, _| {
                let owner = owner.clone();
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble
                        || (event.phase == TouchPhase::Started && !hitbox.is_hovered(window))
                    {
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
        let capsule = div().id("phone-tab-bar").occlude();
        let (place, capsule) = match dock {
            Dock::Bottom => (
                div().absolute().left_0().right_0().bottom(bottom).px_4(),
                capsule.h(px(TAB_BAR_HEIGHT)),
            ),
            Dock::Left | Dock::Right => (
                dock.inset(div().absolute(), px(EDGE))
                    .top(px(END))
                    .bottom(px(END))
                    .w(px(COLUMN))
                    .flex()
                    .justify_center(),
                capsule.w(px(TAB_BAR_HEIGHT)).h_full(),
            ),
        };
        place.child(
            capsule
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
                        .when(dock.is_side(), |slots| slots.flex_col())
                        .child(highlight)
                        .children(tabs)
                        .child(touches),
                ),
        )
    }
}

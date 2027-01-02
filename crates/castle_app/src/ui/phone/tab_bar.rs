//! The iPhone tab bar shows icons and slides the highlight to the selected tab.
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
use crate::{
    theme::*,
    ui::{
        CastleApp,
        brick::{self, Place},
    },
};
use gpui::{
    Bounds, Context, DispatchPhase, Div, HitboxBehavior, Pixels, Point, TouchDragEvent, TouchPhase,
    Transformation, Window, canvas, div, prelude::*, px, radians, rgb,
};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};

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
        phone.search_path = None;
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
            Slot::More => self.toggle_phone_more_menu(false, window, cx),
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
                    if bounds.dilate(px(1.)).contains(&event.position) {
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
        height: Pixels,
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
        let due = self.phone_todo_badge();
        let selected = dock.place(selected_slot as f32, count) as usize;
        let position = phone
            .scrub
            .and_then(|scrub| scrub.sliding)
            .map(|fraction| dock.place((fraction * count - 0.5).clamp(0., count - 1.), count))
            .unwrap_or(selected as f32);
        let labels = phone.editing_tabs();
        let tabs = (0..Slot::COUNT)
            .map(|physical| {
                let slot = Slot::at(&order, dock.place(physical as f32, count) as usize);
                let current = selected == physical;
                let (index, glyph, label) = match slot {
                    Slot::Tab(tab) => (tab.index(), tab.icon(), tab.label()),
                    Slot::More => (PhoneTab::ALL.len(), "more", "More"),
                };
                let ink = self.brick.inks(&Place::App(physical));
                let color = if current { ink.title } else { ink.body };
                let badge = (slot == Slot::Tab(PhoneTab::Todo) && due > 0).then_some(due);
                let spoken =
                    badge.map_or_else(|| label.to_owned(), |n| format!("{label}, {n} due"));
                let glyph = super::super::icons::icon(glyph, 18, color)
                    .with_transformation(Transformation::rotate(radians(turn)));
                let content = div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(rgb(color))
                    .gap_1()
                    .child(div().flex().items_center().gap_1().child(glyph).when_some(
                        badge,
                        |row, n| {
                            row.child(
                                div()
                                    .figures()
                                    .text_color(rgb(ink.status(StatusTone::Waiting)))
                                    .child(if n > 99 { "99+".into() } else { n.to_string() }),
                            )
                        },
                    ))
                    .when(labels, |column| {
                        column.child(
                            div()
                                .debug_selector(move || format!("phone-tab-label-{label}"))
                                .truncate()
                                .child(if slot == Slot::Tab(PhoneTab::Documents) {
                                    "Docs"
                                } else {
                                    label
                                }),
                        )
                    });
                let button = Button::new(("phone-tab", index))
                    .custom(ButtonCustomVariant::new(cx))
                    .accessibility_label(spoken)
                    .toggled(current)
                    .p_0()
                    .flex_1()
                    .rounded(brick::CORNER)
                    .child(content)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.tap_phone_slot(slot, window, cx);
                    }));
                match dock {
                    Dock::Bottom => button.min_w_0().h_full(),
                    _ => button.min_h_0().w_full(),
                }
            })
            .collect::<Vec<_>>();
        let owner = cx.entity().downgrade();
        let touches = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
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
        let bar = div()
            .id("phone-tab-bar")
            .occlude()
            .relative()
            .size_full()
            .child(
                self.brick
                    .tabs(
                        div()
                            .flex()
                            .size_full()
                            .gap(px(brick::GAP))
                            .when(dock.is_side(), |bar| bar.flex_col())
                            .children(tabs),
                        Some(selected),
                        Some(position),
                    )
                    .size_full(),
            )
            .child(touches);
        let place = div().absolute();
        match dock {
            Dock::Bottom => place
                .left(px(EDGE))
                .right(px(EDGE))
                .bottom(px(EDGE))
                .h(height),
            _ => dock
                .inset(place, px(EDGE))
                .top(px(END))
                .bottom(px(END))
                .w(px(COLUMN)),
        }
        .child(bar)
    }
}

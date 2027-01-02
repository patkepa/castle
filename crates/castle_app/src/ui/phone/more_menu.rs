//! The tab bar's "More" menu: the tabs that do not fit in the bar, and an
//! editor that rearranges every tab.
//!
//! In the editor a finger picks up any row and carries it; the other rows
//! slide aside as it passes. The first four rows are the bar's tabs. The
//! order is saved on this device when the finger lifts.

use super::{
    PhoneNavigation, PhoneTab,
    dock::{COLUMN, Dock, EDGE, END},
    navigation::{BAR_TABS, MoreMenu, RowDrag, format_order, move_tab, parse_order},
    tab_bar::TAB_BAR_HEIGHT,
    text_action,
    top_bar::TOP_BAR_HEIGHT,
};
use crate::{
    theme::*,
    ui::{
        CastleApp,
        brick::{self, Place},
        icons::icon,
    },
};
use gpui::{
    AnimationExt, Bounds, Context, DispatchPhase, Div, FontWeight, Pixels, SpringAnimation,
    SpringConfig, TouchDragEvent, TouchPhase, Window, canvas, div, prelude::*, px, rgb, rgba,
};
use gpui_kit::component::Disableable;
use std::{
    fs,
    path::{Path, PathBuf},
};

const ROW: f32 = 52.;
/// The heading between the bar's tabs and the ones under "More".
const SECTION: f32 = 32.;
/// The space between the menu and the tab bar beneath it.
const GAP: f32 = brick::GAP;
/// Slides rows aside as a carried row passes them.
const ROW_SLIDE: SpringConfig = SpringConfig::new(520.0, 46.0, 1.0);
/// Stiff enough that a carried row stays under the finger.
const ROW_FOLLOW: SpringConfig = SpringConfig::new(1400.0, 75.0, 1.0);

fn order_path(cache_root: &Path) -> PathBuf {
    cache_root.join("desktop-state").join("phone-tabs")
}

/// Phone navigation that opens on the first tab of the order saved on this
/// device, or of the usual order when none is saved.
pub(in crate::ui) fn load_phone_navigation(cache_root: &Path) -> PhoneNavigation {
    let order = fs::read_to_string(order_path(cache_root))
        .map(|source| parse_order(&source))
        .unwrap_or(PhoneTab::ALL);
    PhoneNavigation::with_order(order)
}

/// Where the row in `place` sits in the editor's list.
fn row_top(place: usize) -> f32 {
    place as f32 * ROW + if place >= BAR_TABS { SECTION } else { 0. }
}

fn list_height() -> f32 {
    row_top(PhoneTab::ALL.len())
}

/// The place whose row is centered nearest to `center`.
fn nearest_place(center: f32) -> usize {
    (0..PhoneTab::ALL.len())
        .min_by(|a, b| {
            let distance = |place: usize| (row_top(place) + ROW / 2. - center).abs();
            distance(*a).total_cmp(&distance(*b))
        })
        .unwrap_or(0)
}

/// The place whose row lies under `y`, if any; the heading is not a row.
fn place_at(y: f32) -> Option<usize> {
    (0..PhoneTab::ALL.len()).find(|place| (row_top(*place)..row_top(*place) + ROW).contains(&y))
}

impl CastleApp {
    pub(super) fn toggle_phone_more_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        phone.more = match phone.more {
            Some(_) => None,
            None => Some(MoreMenu::default()),
        };
        self.focus_shell(window, cx);
        cx.notify();
    }

    /// The sidebar shortcut offers every destination, including pinned tabs.
    pub(in crate::ui) fn toggle_phone_destinations(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        phone.more = match phone.more {
            Some(_) => None,
            None => Some(MoreMenu {
                from_top: true,
                ..MoreMenu::default()
            }),
        };
        self.focus_shell(window, cx);
        cx.notify();
    }

    fn close_phone_more_menu(&mut self, cx: &mut Context<Self>) {
        if let Some(phone) = self.phone.as_mut() {
            phone.more = None;
        }
        cx.notify();
    }

    fn edit_phone_tabs(&mut self, editing: bool, cx: &mut Context<Self>) {
        if let Some(menu) = self.phone.as_mut().and_then(|phone| phone.more.as_mut()) {
            menu.editing = editing;
            menu.drag = None;
        }
        cx.notify();
    }

    fn save_phone_tab_order(&mut self) {
        let Some(phone) = &self.phone else {
            return;
        };
        let path = order_path(self.launcher.cache_root());
        let saved = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&path, format_order(&phone.order)));
        if let Err(error) = saved {
            self.library_state
                .set_preferences_error(format!("Could not save the tab order: {error}"));
        }
    }

    fn drag_phone_tab_row(
        &mut self,
        event: &TouchDragEvent,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        let Some(menu) = phone.more.as_mut().filter(|menu| menu.editing) else {
            return;
        };
        let y = f32::from(event.position.y - bounds.top());
        match event.phase {
            TouchPhase::Started => {
                if !bounds.contains(&event.start_position)
                    || event.start_position.x < bounds.right() - px(44.)
                {
                    return;
                }
                let start = f32::from(event.start_position.y - bounds.top());
                let Some(place) = place_at(start) else {
                    return;
                };
                window.prevent_default();
                cx.stop_propagation();
                menu.drag = Some(RowDrag {
                    tab: phone.order[place],
                    grab: start - row_top(place),
                    y: start,
                });
            }
            TouchPhase::Moved => {
                let Some(drag) = menu.drag.as_mut() else {
                    return;
                };
                drag.y = y;
                let center = (y - drag.grab).clamp(0., list_height() - ROW) + ROW / 2.;
                move_tab(&mut phone.order, drag.tab, nearest_place(center));
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                if menu.drag.take().is_none() {
                    return;
                }
                self.save_phone_tab_order();
            }
        }
        cx.notify();
    }

    pub(super) fn render_phone_more_menu(
        &self,
        phone: &PhoneNavigation,
        menu: MoreMenu,
        dock: Dock,
        bottom: Pixels,
        cx: &mut Context<Self>,
    ) -> Div {
        let card = div().id("phone-more-menu").occlude();
        let card = match dock {
            _ if menu.from_top => card,
            Dock::Bottom => card.absolute().bottom(bottom + px(TAB_BAR_HEIGHT + GAP)),
            // Kept within the screen's height, which may not fit the editor.
            Dock::Left | Dock::Right => card.max_h_full(),
        };
        let card = card
            .flex()
            .flex_col()
            .rounded(brick::CORNER)
            .bg(rgb(CANVAS))
            .p(px(GAP))
            .overflow_hidden()
            // Keep a tap inside the menu from closing it.
            .on_click(|_, _, cx| cx.stop_propagation());
        let card = match (menu.editing, dock) {
            (true, Dock::Bottom) if menu.from_top => card.w_full(),
            (false, _) if menu.from_top => card.w(px(240.)),
            (true, Dock::Bottom) => card.left_4().right_4(),
            (true, Dock::Left | Dock::Right) => card.w(px(360.)),
            (false, Dock::Bottom) => card.right_4().w(px(240.)),
            (false, Dock::Left | Dock::Right) => card.w(px(240.)),
        };
        let body = if menu.editing {
            self.render_phone_tab_editor(phone, menu, cx)
        } else {
            self.render_phone_more_list(phone, menu, cx)
        };
        let card = card.child(
            div()
                .id("phone-more-scroll")
                .min_h_0()
                .overflow_y_scroll()
                .child(body),
        );
        let beside = px(EDGE + COLUMN + GAP);
        let span = || div().absolute().flex().flex_col();
        let card = match dock {
            // Beside the bar's column in landscape, under the top bar always.
            _ if menu.from_top => span()
                .top(px(TOP_BAR_HEIGHT + GAP))
                .bottom(if dock.is_side() {
                    bottom
                } else {
                    bottom + px(TAB_BAR_HEIGHT + GAP)
                })
                .left(if dock == Dock::Left { beside } else { px(12.) })
                .right(if dock == Dock::Right { beside } else { px(12.) })
                .items_start()
                .child(card.max_h_full())
                .into_any_element(),
            Dock::Bottom => card.into_any_element(),
            Dock::Left => span()
                .left(beside)
                .top(px(END))
                .bottom(px(END))
                .justify_end()
                .child(card)
                .into_any_element(),
            Dock::Right => span()
                .right(beside)
                .top(px(END))
                .bottom(px(END))
                .child(card)
                .into_any_element(),
        };
        // A dimmed backdrop: tapping it closes the menu. The tab bar stays
        // above it, so "More" closes the menu too.
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("phone-more-backdrop")
                    .occlude()
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x00000066))
                    .on_click(cx.listener(|this, _, _, cx| this.close_phone_more_menu(cx))),
            )
            .child(self.brick.cover())
            .child(card)
    }

    fn render_phone_more_list(
        &self,
        phone: &PhoneNavigation,
        menu: MoreMenu,
        cx: &mut Context<Self>,
    ) -> Div {
        // From the keyboard it lists every tab; from "More", those past the bar.
        let (title, tabs) = if menu.from_top {
            ("Go to", &phone.order[..])
        } else {
            ("More", &phone.order[BAR_TABS..])
        };
        let rows = tabs.iter().map(|tab| {
            let tab = *tab;
            let selected = tab == phone.active;
            let place = Place::Row(("phone-more", tab.index()).into());
            let color = self.brick.inks(&place).title;
            div()
                .id(("phone-more-tab", tab.index()))
                .h(px(ROW))
                .px_4()
                .flex()
                .items_center()
                .gap_3()
                .cursor_pointer()
                .active(|row| row.bg(rgb(HOVER)))
                .relative()
                .child(self.brick.stone(selected.then_some(place)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.tap_phone_tab(tab, window, cx);
                }))
                .child(icon(tab.icon(), 20, color))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_color(rgb(color))
                        .child(tab.label()),
                )
        });
        div()
            .flex()
            .flex_col()
            .child(menu_header(
                title,
                text_action("phone-more-edit", "Edit")
                    .on_click(cx.listener(|this, _, _, cx| this.edit_phone_tabs(true, cx))),
            ))
            .gap(px(GAP))
            .when(menu.from_top, |column| {
                column.child(
                    self.brick
                        .slab()
                        .p_3()
                        .truncate()
                        .child(self.project_name().unwrap_or("Castle").to_owned()),
                )
            })
            .children(rows)
            .child(self.cloud_trigger(cx))
    }

    fn render_phone_tab_editor(
        &self,
        phone: &PhoneNavigation,
        menu: MoreMenu,
        cx: &mut Context<Self>,
    ) -> Div {
        let height = list_height();
        let rows = phone.order.iter().enumerate().map(|(place, tab)| {
            let tab = *tab;
            let carried = menu.drag.filter(|drag| drag.tab == tab);
            let (spring, target) = match carried {
                Some(drag) => (ROW_FOLLOW, (drag.y - drag.grab).clamp(0., height - ROW)),
                None => (ROW_SLIDE, row_top(place)),
            };
            let move_button = |earlier: bool| {
                let (glyph, name, to) = if earlier {
                    ("chevron-up", "Move earlier", place.saturating_sub(1))
                } else {
                    (
                        "chevron-down",
                        "Move later",
                        (place + 1).min(phone.order.len() - 1),
                    )
                };
                super::icon_action(
                    (name, tab.index()),
                    glyph,
                    format!("{name}, {}", tab.label()),
                )
                .disabled(to == place)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(phone) = this.phone.as_mut() {
                        move_tab(&mut phone.order, tab, to);
                        this.save_phone_tab_order();
                        cx.notify();
                    }
                }))
            };
            let row = div()
                .absolute()
                .left_0()
                .right_0()
                .h(px(ROW))
                .px_4()
                .flex()
                .items_center()
                .gap_3()
                .child(icon(
                    tab.icon(),
                    20,
                    if place < BAR_TABS {
                        ACCENT_HOVER
                    } else {
                        MUTED
                    },
                ))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_color(rgb(TEXT))
                        .child(tab.label()),
                )
                .child(move_button(true))
                .child(move_button(false))
                .child(icon("menu", 20, MUTED));
            let row = match carried {
                // Lifted above its neighbours while the finger carries it.
                Some(_) => row.rounded(brick::CORNER).bg(rgb(brick::HELD)),
                None => row.rounded(brick::CORNER).bg(rgb(RAISED)).h(px(ROW - GAP)),
            };
            if cx.reduce_motion() {
                return row.top(px(target)).into_any_element();
            }
            row.with_spring(
                ("phone-tab-row", tab.index()),
                SpringAnimation::new(spring).to(target).with_epsilon(0.05),
                |row, top: f32| row.top(px(top)),
            )
            .into_any_element()
        });
        // The carried row is drawn last, so it passes over the others.
        let (carried, resting): (Vec<_>, Vec<_>) = rows
            .zip(phone.order)
            .partition(|(_, tab)| menu.drag.is_some_and(|drag| drag.tab == *tab));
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
                            this.drag_phone_tab_row(event, bounds, window, cx)
                        })
                        .ok();
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let list = div()
            .id("phone-tab-editor")
            .relative()
            .w_full()
            .h(px(height))
            .child(
                section_label("More")
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(row_top(BAR_TABS) - SECTION)),
            )
            .children(resting.into_iter().map(|(row, _)| row))
            .children(carried.into_iter().map(|(row, _)| row))
            .child(touches);
        div()
            .flex()
            .flex_col()
            .pb_2()
            .child(menu_header(
                "Edit Tabs",
                text_action("phone-more-done", "Done")
                    .on_click(cx.listener(|this, _, _, cx| this.edit_phone_tabs(false, cx))),
            ))
            .child(
                div()
                    .px_4()
                    .pb_2()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child("Drag tabs to rearrange them. The first four appear in the tab bar."),
            )
            .child(section_label("Tab Bar"))
            .child(list)
    }
}

fn menu_header(title: &'static str, action: impl IntoElement) -> Div {
    div()
        .h(px(48.))
        .pl_4()
        .pr_1()
        .flex()
        .items_center()
        .child(
            div()
                .flex_1()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(TEXT))
                .child(title),
        )
        .child(action)
}

fn section_label(label: &'static str) -> Div {
    div()
        .h(px(SECTION))
        .px_4()
        .flex()
        .items_end()
        .pb_1()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(MUTED))
        .child(label.to_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_under_more_sit_below_its_heading() {
        assert_eq!(row_top(BAR_TABS - 1), (BAR_TABS - 1) as f32 * ROW);
        assert_eq!(row_top(BAR_TABS), BAR_TABS as f32 * ROW + SECTION);
        assert_eq!(place_at(BAR_TABS as f32 * ROW + 1.), None);
        assert_eq!(place_at(row_top(BAR_TABS) + 1.), Some(BAR_TABS));
    }

    #[test]
    fn a_carried_row_takes_the_place_it_is_centered_over() {
        assert_eq!(nearest_place(-40.), 0);
        assert_eq!(nearest_place(row_top(2) + ROW / 2.), 2);
        // Over the heading, the row joins whichever side is nearer.
        assert_eq!(
            nearest_place(row_top(BAR_TABS) - SECTION / 2. - 1.),
            BAR_TABS - 1
        );
        assert_eq!(
            nearest_place(row_top(BAR_TABS) - SECTION / 2. + 30.),
            BAR_TABS
        );
        assert_eq!(nearest_place(9_999.), PhoneTab::ALL.len() - 1);
    }

    #[test]
    fn a_saved_order_is_read_back_on_launch() {
        let cache = tempfile::tempdir().unwrap();
        assert_eq!(load_phone_navigation(cache.path()).order, PhoneTab::ALL);
        let path = order_path(cache.path());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "canvas\nagents\n").unwrap();
        let phone = load_phone_navigation(cache.path());
        assert_eq!(&phone.order[..2], &[PhoneTab::Canvas, PhoneTab::Agents]);
        assert_eq!(phone.active, PhoneTab::Canvas);
    }
}

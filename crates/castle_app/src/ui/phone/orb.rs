//! The floating action orb: a round button in the trailing bottom corner,
//! just above the tab bar, for a screen's primary action such as "New task".
//!
//! The phone shell places the orb outside the sliding screen, so it stays put
//! while screens move. Tabs choose their orb in [`CastleApp::phone_orb`]; a
//! screen without a primary action, such as a pushed detail screen, has none.

use super::{
    PhoneTab,
    dock::{COLUMN, Dock, EDGE},
    tab_bar::TAB_BAR_HEIGHT,
};
use crate::{
    theme::*,
    ui::{
        CastleApp,
        haptics::{self, Impact},
        icons::icon,
        library_creation::EntryKind,
    },
};
use gpui::{
    App, ClickEvent, Context, ElementId, Pixels, SharedString, Transformation, Window, div,
    prelude::*, px, radians, rgb,
};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};

/// Larger than a top-bar target, as a thumb reaches for it.
const SIZE: f32 = 64.;
const ICON: u32 = 30;
/// The space between the orb and the tab bar beneath it.
const GAP: f32 = 20.;

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub(in crate::ui) struct ActionOrb {
    id: ElementId,
    label: SharedString,
    icon: &'static str,
    /// How far the icon has yet to turn, clockwise, after the phone turned.
    turn: f32,
    on_click: ClickHandler,
}

impl ActionOrb {
    /// An orb showing `icon`. `label` is read by VoiceOver.
    pub(in crate::ui) fn new(
        id: impl Into<ElementId>,
        icon: &'static str,
        label: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon,
            turn: 0.,
            on_click: Box::new(on_click),
        }
    }

    /// Turns the icon `turn` radians clockwise.
    pub(super) fn turned(mut self, turn: f32) -> Self {
        self.turn = turn;
        self
    }

    /// An orb that adds an entry, such as "New note". A press gives a light
    /// tap on the iPhone.
    pub(in crate::ui) fn add(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self::new(id, "plus", label, move |event, window, cx| {
            haptics::impact(Impact::Light, 0.7);
            on_click(event, window, cx);
        })
    }
}

impl RenderOnce for ActionOrb {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = ButtonCustomVariant::new(cx)
            .color(rgb(ACCENT).into())
            .foreground(rgb(TEXT).into())
            .hover(rgb(ACCENT_HOVER).into())
            .active(rgb(ACCENT_HOVER).into())
            .shadow(true);
        Button::new(self.id)
            .custom(colors)
            .accessibility_label(self.label)
            .w(px(SIZE))
            .h(px(SIZE))
            .rounded_full()
            .child(
                icon(self.icon, ICON, TEXT)
                    .with_transformation(Transformation::rotate(radians(self.turn))),
            )
            .on_click(self.on_click)
    }
}

impl CastleApp {
    /// Keep a floating toolbar inside the space left by the action orb
    /// and tab bar. In landscape the stage already excludes the side bar.
    pub(in crate::ui) fn clear_phone_orb(&self, area: gpui::Div) -> gpui::Div {
        if !self.on_phone() {
            return area;
        }
        let space = px(SIZE + GAP);
        match super::dock() {
            Dock::Bottom => area.bottom(super::tab_bar_clearance() + space),
            side => side.inset(area, space),
        }
    }

    /// The orb for `tab`'s current screen, if that screen creates entries.
    pub(super) fn phone_orb(&self, tab: PhoneTab, cx: &mut Context<Self>) -> Option<ActionOrb> {
        let root = self.phone_depth(tab) == 0;
        match tab {
            PhoneTab::Todo if root && self.client.is_some() => Some(ActionOrb::add(
                "phone-new-task",
                "New task",
                cx.listener(|this, _, window, cx| this.open_quick_task(window, cx)),
            )),
            PhoneTab::Calendar if root && !self.calendar.busy() => Some(ActionOrb::add(
                "phone-new-event",
                "New event",
                cx.listener(|this, _, window, cx| this.new_calendar_event_at_anchor(window, cx)),
            )),
            // Folders are pushed screens, so any depth may hold one.
            PhoneTab::Documents
                if self.route.is_library() && self.can_create_library_entry(EntryKind::Note) =>
            {
                Some(ActionOrb::add(
                    "phone-new-note",
                    "New note",
                    cx.listener(|this, _, window, cx| {
                        this.open_library_creation(EntryKind::Note, window, cx);
                    }),
                ))
            }
            PhoneTab::People if root && self.client.is_some() => Some(ActionOrb::add(
                "phone-new-person",
                "New person",
                cx.listener(|this, _, window, cx| this.start_creating_person(window, cx)),
            )),
            _ => None,
        }
    }
}

/// Places `orb` just above the "More" end of a tab bar sitting `bottom` above
/// the screen's edge. In landscape it keeps that place on the phone: beside
/// the upright bar, toward the screen, at the end where "More" sits.
pub(super) fn place(orb: ActionOrb, dock: Dock, bottom: Pixels) -> impl IntoElement {
    let corner = div().id("phone-orb").absolute();
    let corner = match dock {
        Dock::Bottom => corner.right_4().bottom(bottom + px(TAB_BAR_HEIGHT + GAP)),
        Dock::Left => dock.inset(corner, px(EDGE + COLUMN + GAP)).bottom_4(),
        Dock::Right => dock.inset(corner, px(EDGE + COLUMN + GAP)).top_4(),
    };
    corner
        // Keep a touch on the orb from scrolling the list beneath it.
        .occlude()
        .rounded_full()
        .child(orb)
}

/// Places `toast` on the orb's line, beside it and clear of the tab bar, so
/// neither covers the other.
pub(super) fn place_beside(
    toast: impl IntoElement,
    dock: Dock,
    bottom: Pixels,
) -> impl IntoElement {
    let side = px(EDGE + COLUMN + GAP);
    let past_orb = px(SIZE + 12.);
    let slot = div()
        .id("phone-toast")
        .absolute()
        .h(px(SIZE))
        .flex()
        .items_center();
    let slot = match dock {
        Dock::Bottom => slot
            .left_4()
            .right(px(16.) + past_orb)
            .bottom(bottom + px(TAB_BAR_HEIGHT + GAP)),
        Dock::Left => slot.left(side + past_orb).right_4().bottom_4(),
        Dock::Right => slot.left_4().right(side).bottom_4(),
    };
    // Keep a touch on the toast from scrolling the list beneath it.
    slot.occlude().child(toast)
}

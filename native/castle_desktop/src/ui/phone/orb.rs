//! The floating action orb: a round button in the trailing bottom corner,
//! just above the tab bar, for a screen's primary action such as "New task".
//!
//! The phone shell places the orb outside the sliding screen, so it stays put
//! while screens move. Tabs choose their orb in [`CastleApp::phone_orb`]; a
//! screen without a primary action, such as a pushed detail screen, has none.

use super::{PhoneTab, tab_bar::TAB_BAR_HEIGHT};
use crate::{
    theme::*,
    ui::{CastleApp, icons::icon, library_creation::EntryKind},
};
use gpui::{
    App, ClickEvent, Context, ElementId, Pixels, SharedString, Window, div, prelude::*, px, rgb,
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
            on_click: Box::new(on_click),
        }
    }

    /// An orb that adds an entry, such as "New note".
    pub(in crate::ui) fn add(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self::new(id, "plus", label, on_click)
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
            .child(icon(self.icon, ICON, TEXT))
            .on_click(self.on_click)
    }
}

impl CastleApp {
    /// The orb for `tab`'s current screen, if that screen creates entries.
    pub(super) fn phone_orb(&self, tab: PhoneTab, cx: &mut Context<Self>) -> Option<ActionOrb> {
        let root = self.phone_depth(tab) == 0;
        match tab {
            PhoneTab::Todo if root && self.client.is_some() => Some(ActionOrb::add(
                "phone-new-task",
                "New task",
                cx.listener(|this, _, window, cx| this.open_task_form(None, window, cx)),
            )),
            PhoneTab::Calendar if root && !self.calendar.busy => Some(ActionOrb::add(
                "phone-new-event",
                "New event",
                cx.listener(|this, _, window, cx| this.new_calendar_event_at_anchor(window, cx)),
            )),
            // Folders are pushed screens, so any depth may hold one.
            PhoneTab::Documents if self.can_create_library_entry() => Some(ActionOrb::add(
                "phone-new-note",
                "New note",
                cx.listener(|this, _, window, cx| {
                    this.open_library_creation(EntryKind::Note, window, cx);
                }),
            )),
            PhoneTab::People if root && self.client.is_some() => Some(ActionOrb::add(
                "phone-new-person",
                "New person",
                cx.listener(|this, _, window, cx| this.start_creating_person(window, cx)),
            )),
            _ => None,
        }
    }
}

/// Places `orb` in the trailing corner above a tab bar sitting `bottom`
/// above the screen's edge.
pub(super) fn place(orb: ActionOrb, bottom: Pixels) -> impl IntoElement {
    div()
        .id("phone-orb")
        .absolute()
        .right_4()
        .bottom(bottom + px(TAB_BAR_HEIGHT + GAP))
        // Keep a touch on the orb from scrolling the list beneath it.
        .occlude()
        .rounded_full()
        .child(orb)
}

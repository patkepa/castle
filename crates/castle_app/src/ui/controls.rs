//! Castle's standard GPUI Kit controls. Feature code owns the actions and state.

use gpui::{
    Action, App, Div, ElementId, Entity, FontWeight, SharedString, div, prelude::*, px, rgb,
};
use gpui_kit::component::{
    Selectable, Sizable,
    button::{Button, ButtonCustomVariant, ButtonVariants},
    input::{Enter, Input, InputState},
    switch::Switch,
};

use super::icons::icon;
use crate::theme::*;

pub(super) fn primary_action(id: &'static str, label: &'static str, cx: &App) -> Button {
    // Kit tints a custom variant at rest. Keep the solid fill behind the dark label.
    Button::new(id)
        .debug_selector(move || id.into())
        .small()
        .h(px(28.))
        .rounded(px(6.))
        .label(label)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(rgb(ACCENT).into())
                .hover(rgb(ACCENT_HOVER).into())
                .active(rgb(ACCENT).into())
                .foreground(rgb(CANVAS).into()),
        )
        .bg(rgb(ACCENT))
}

pub(super) fn toolbar_button(id: impl Into<ElementId>) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .h(px(28.))
        .px_2()
        .rounded_sm()
}

pub(super) fn button(id: &'static str, label: &'static str) -> Button {
    toolbar_button(id)
        .debug_selector(move || id.into())
        .label(label)
}

pub(super) fn icon_button(
    id: &'static str,
    name: &'static str,
    label: &'static str,
    selected: bool,
) -> Button {
    toolbar_button(id)
        .debug_selector(move || id.into())
        .size(px(28.))
        .p_0()
        .accessibility_label(label)
        .tooltip(label)
        .selected(selected)
        .when(selected, |button| button.bg(rgb(ACTIVE)))
        .child(icon(name, 16, if selected { ACCENT_HOVER } else { MUTED }))
}

/// A highlighted action (e.g. New event) need not be a toggle. Only callers
/// that represent a choice should also set the button's pressed state.
pub(super) fn outlined_button(id: impl Into<ElementId>, highlighted: bool) -> Button {
    Button::new(id)
        .small()
        .h(px(32.))
        .px(px(11.))
        .rounded(px(2.))
        .border_1()
        .border_color(rgb(if highlighted { ACCENT } else { LINE }))
        .bg(rgb(if highlighted { 0x172433 } else { NAV }))
        .text_color(rgb(if highlighted { TEXT } else { TEXT_SECONDARY }))
        .selected(highlighted)
}

pub(super) fn compact_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    highlighted: bool,
) -> Button {
    let label = label.into();
    outlined_button(id, highlighted)
        .accessibility_label(label.clone())
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(label),
        )
}

pub(super) fn switch(id: &'static str, label: impl Into<SharedString>, checked: bool) -> Switch {
    Switch::new(id)
        .accessibility_id(id)
        .label(label.into())
        .checked(checked)
        .color(rgb(ACCENT))
}

/// Keep Castle's text-field shortcuts scoped to editing. A single-line Kit input
/// propagates Enter so its containing form can submit it.
pub(super) fn form_input(
    state: &Entity<InputState>,
    id: &'static str,
    label: &'static str,
    submit: impl Action,
) -> Div {
    div()
        .key_context("CastleTextInput")
        .min_w_0()
        .on_action(move |_: &Enter, window, cx| window.dispatch_action(submit.boxed_clone(), cx))
        .child(
            Input::new(state)
                .id(id)
                .aria_label(label)
                .small()
                .h(px(28.))
                .bg(rgb(PANEL)),
        )
}

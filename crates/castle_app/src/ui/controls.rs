//! Castle's standard GPUI Kit controls. Feature code owns the actions and state.

use gpui::{
    Action, App, BoxShadow, Div, ElementId, Entity, FontWeight, MouseButton, SharedString, Window,
    div, prelude::*, px, rgb,
};
use gpui_kit::base::{Checkbox, CheckboxIndicator, CheckboxState};
use gpui_kit::component::{
    Selectable, Sizable,
    button::{Button, ButtonCustomVariant, ButtonVariants},
    input::{Enter, Input, InputState},
    switch::Switch,
};

use super::icons::{icon, motion};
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

/// Workspace view choices use the same moving selection as the app tabs.
/// Kit keeps each button's keyboard navigation and pressed state.
pub(super) fn view_switcher(
    app: &super::CastleApp,
    id: &'static str,
    selected: usize,
    buttons: impl IntoIterator<Item = Button>,
) -> Div {
    let choices =
        div()
            .flex()
            .items_center()
            .gap_1()
            .children(buttons.into_iter().enumerate().map(|(index, button)| {
                button
                    .h(px(28.))
                    .when(app.on_tablet(), |button| button.h(px(40.)).min_w(px(40.)))
                    .rounded(px(6.))
                    .toggled(index == selected)
                    .selected(index == selected)
                    .when(index == selected, |button| {
                        button.bg(gpui::transparent_black())
                    })
                    .map(|button| app.lift((id, index), button))
            }));
    super::motion::selection(id, choices, Some(selected))
}

/// Keep Kit's controlled checkbox, including its keyboard and accessibility
/// behaviour, and let the tick draw inside the indicator.
pub(super) fn completion_checkbox(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    disabled: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> Checkbox {
    Checkbox::new(id)
        .accessibility_label(label)
        .checked(checked)
        .disabled(disabled)
        .flex()
        .items_center()
        .gap_2()
        .rounded(px(4.))
        .focus_visible(|row| {
            row.shadow(vec![BoxShadow {
                color: rgb(ACCENT_HOVER).into(),
                spread_radius: px(2.),
                blur_radius: px(0.),
                offset: Default::default(),
                inset: false,
            }])
        })
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_change(move |state, _, window, cx| {
            window.prevent_default();
            on_change(&(state == CheckboxState::Checked), window, cx);
        })
        .child(
            completion_indicator(checked)
                .disabled(disabled)
                .when(disabled, |mark| mark.opacity(0.5)),
        )
}

pub(super) fn completion_indicator(checked: bool) -> CheckboxIndicator {
    CheckboxIndicator::new()
        .checked(checked)
        .relative()
        .flex_none()
        .size(px(16.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(if checked { ACCENT } else { MUTED }))
        .when(checked, |mark| mark.bg(rgb(ACCENT)))
        .child(motion::check(checked, px(16.), TEXT))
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, Render, Role, TestAppContext};
    use gpui_kit::test::TestWindowExt;

    struct TaskRow {
        done: bool,
        busy: bool,
    }

    impl Render for TaskRow {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().tab_group().child(completion_checkbox(
                "complete",
                "Complete task",
                self.done,
                self.busy,
                cx.listener(|row, done, _, cx| {
                    row.done = *done;
                    cx.notify();
                }),
            ))
        }
    }

    #[gpui::test]
    fn completion_reports_its_state_while_the_tick_animates(cx: &mut TestAppContext) {
        cx.update(crate::theme::init_kit);
        let (row, cx) = cx.add_window_view(|_, _| TaskRow {
            done: false,
            busy: false,
        });
        cx.update(|window, cx| {
            cx.set_reduce_motion(false);
            window.render_frame(cx);
            window.focus_next(cx);
            window.press("space", cx);
            let check = window.find("complete");
            assert_eq!(check.role(), Some(Role::CheckBox));
            assert_eq!(check.label(), Some("Complete task"));
            assert_eq!(check.checked(), Some(true));
        });
        row.update(cx, |row, cx| {
            row.busy = true;
            cx.notify();
        });
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("complete").disabled(), Some(true));
            window.press("space", cx);
        });
        assert!(row.read_with(cx, |row, _| row.done));
    }
}

//! Castle's standard GPUI Kit controls. Feature code owns the actions and state.

mod dropdown;
mod people;
mod picker;
pub(super) use dropdown::Dropdown;
pub(super) use people::PeopleInput;
pub(super) use picker::{MonthPicker, Picker, month_grid};

use gpui::{
    Action, App, BoxShadow, Div, ElementId, Entity, FontWeight, MouseButton, SharedString, Window,
    div, prelude::*, px, rgb, rgba,
};
use gpui_kit::base::{Checkbox, CheckboxIndicator, CheckboxState};
use gpui_kit::component::{
    Selectable, Sizable,
    button::{Button, ButtonCustomVariant, ButtonVariants},
    input::{Enter, Input, InputState},
    switch::Switch,
};

use super::{
    brick,
    icons::{icon, motion},
};
use crate::theme::*;

pub(super) fn primary_action(id: &'static str, label: &'static str, cx: &App) -> Button {
    // Kit tints a custom variant at rest. Keep the solid fill behind the label.
    Button::new(id)
        .debug_selector(move || id.into())
        .small()
        .h(px(28.))
        .px(px(12.))
        .rounded(px(5.))
        .label(label)
        .font_weight(FontWeight::MEDIUM)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(rgb(BUTTON).into())
                .hover(rgb(BUTTON_HOVER).into())
                .active(rgb(BUTTON).into())
                .foreground(rgb(TEXT).into()),
        )
        .bg(rgb(BUTTON))
}

/// A button that fills the stone it is on. The kit's own hover color can't be
/// seen on a stone next to the white.
pub(super) fn stone_button(id: impl Into<ElementId>, cx: &App) -> Button {
    let pointed = rgba(brick::POINTED).into();
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(rgb(TEXT).into())
                .hover(pointed)
                .active(pointed),
        )
        .h_full()
        .px(px(15.))
        .rounded(px(4.))
}

/// Shows where the keyboard is.
pub(super) fn focus_ring() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: rgb(ACCENT_HOVER).into(),
        spread_radius: px(2.),
        blur_radius: px(0.),
        offset: Default::default(),
        inset: false,
    }]
}

/// The words on a stone.
pub(super) fn words(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(UI_SIZE))
        .line_height(px(UI_LINE))
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}

pub(super) fn toolbar_button(id: impl Into<ElementId>) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .h(px(28.))
        .px_2()
        .rounded(px(5.))
}

pub(super) fn button(id: &'static str, label: &'static str) -> Button {
    toolbar_button(id)
        .debug_selector(move || id.into())
        .label(label)
}

/// The ways to look at a page, each on its own stone. Kit keeps each button's
/// keyboard navigation and pressed state.
pub(super) fn view_switcher(
    app: &super::CastleApp,
    id: &'static str,
    selected: usize,
    buttons: impl IntoIterator<Item = Button>,
) -> Div {
    div()
        .flex()
        .flex_none()
        .gap(px(brick::GAP))
        .children(buttons.into_iter().enumerate().map(|(index, button)| {
            let button = button
                .toggled(index == selected)
                .selected(index == selected)
                .when(index == selected, |button| {
                    button.bg(gpui::transparent_black())
                });
            app.on_choice(app.lift((id, index), button), index == selected)
        }))
}

/// What a button or a field adds to the ground it lies on, as red, green,
/// blue and opacity.
pub(super) const TINT: u32 = 0xffffff0f;

/// A button on a stone that shows words, brighter when it is the choice.
pub(super) fn choice_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    cx: &App,
) -> Button {
    let label = label.into();
    stone_button(id, cx)
        .accessibility_label(label.clone())
        .child(words(label).text_color(rgb(if selected { TEXT } else { QUIET })))
}

/// A button on a stone that shows only an icon.
pub(super) fn glyph_button(
    id: &'static str,
    name: &'static str,
    label: &'static str,
    selected: bool,
    cx: &App,
) -> Button {
    stone_button(id, cx)
        .debug_selector(move || id.into())
        .p_0()
        .w(px(42.))
        .accessibility_label(label)
        .tooltip(label)
        .selected(selected)
        .child(icon(name, 16, if selected { TEXT } else { QUIET }))
}

/// A small button in the corner of a panel.
pub(super) fn panel_button(
    id: &'static str,
    name: &'static str,
    label: &'static str,
    cx: &App,
) -> Button {
    glyph_button(id, name, label, false, cx)
        .size(px(28.))
        .rounded(px(6.))
}

/// A checked swatch for a palette of light colors. The dark swatch restores the default.
pub(super) fn color_button(
    id: SharedString,
    label: &'static str,
    color: Option<u32>,
    selected: bool,
    cx: &App,
) -> Button {
    let tick = if color.is_some() { brick::INK } else { TEXT };
    stone_button(id.clone(), cx)
        .debug_selector(move || id.to_string())
        .p_0()
        .tooltip(label)
        .accessibility_label(format!("{label} color"))
        .toggled(selected)
        .child(
            super::ink::swatch(color.unwrap_or(ACTIVE))
                .relative()
                .child(motion::check(selected, px(16.), tick)),
        )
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
    let mark = completion_indicator(checked);
    completion_checkbox_with(mark, id, label, checked, disabled, on_change)
}

/// A completion checkbox with its mark in other colors.
pub(super) fn completion_checkbox_with(
    mark: CheckboxIndicator,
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
        .focus_visible(|row| row.shadow(focus_ring()))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_change(move |state, _, window, cx| {
            window.prevent_default();
            on_change(&(state == CheckboxState::Checked), window, cx);
        })
        .child(
            mark.disabled(disabled)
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
        .border(px(1.5))
        .border_color(rgb(if checked { SUCCESS } else { MUTED }))
        .when(checked, |mark| mark.bg(rgb(SUCCESS)))
        .child(motion::check(checked, px(16.), RAISED))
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
        .px(px(12.))
        .rounded(px(4.))
        .bg(if highlighted { rgb(BUTTON) } else { rgba(TINT) })
        .text_color(rgb(if highlighted { TEXT } else { QUIET }))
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
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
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
                .rounded(px(5.))
                .bg(rgba(TINT)),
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

//! The top bar every iPhone screen shares: an optional back button on the
//! leading edge, the screen title, and trailing actions such as "add".
//!
//! A root screen shows a large leading title. A pushed screen (one with a
//! back button) centers a smaller title between the back button and its
//! actions, in the style of a UIKit navigation bar.

use crate::{theme::*, ui::icons::icon};
use gpui::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, SharedString, Window, div, prelude::*, px,
    relative, rgb,
};
use gpui_kit::component::button::{Button, ButtonVariants};

const HEIGHT: f32 = 48.;
/// Apple's minimum comfortable touch target.
const TARGET: f32 = 44.;
const ICON: u32 = 20;

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub(in crate::ui) struct TopBar {
    title: SharedString,
    back: Option<(SharedString, ClickHandler)>,
    actions: Vec<AnyElement>,
}

impl TopBar {
    pub(in crate::ui) fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            back: None,
            actions: Vec::new(),
        }
    }

    /// Adds a back button labelled with the screen it returns to.
    pub(in crate::ui) fn back(
        mut self,
        label: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.back = Some((label.into(), Box::new(on_click)));
        self
    }

    /// Appends a trailing action. Build it with [`icon_action`] or
    /// [`text_action`] so every screen's controls look alike.
    pub(in crate::ui) fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }

    /// Appends the screen's primary "+" action, such as "New task".
    pub(in crate::ui) fn add(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.action(icon_action(id, "plus", label).on_click(on_click))
    }
}

/// A round icon-only button for the top bar. `label` is read by VoiceOver.
pub(in crate::ui) fn icon_action(
    id: impl Into<ElementId>,
    name: &'static str,
    label: impl Into<SharedString>,
) -> Button {
    Button::new(id)
        .ghost()
        .accessibility_label(label)
        .w(px(TARGET))
        .h(px(TARGET))
        .rounded_full()
        .child(icon(name, ICON, ACCENT_HOVER))
}

/// A text button for the top bar, such as "Edit" or "Save".
pub(in crate::ui) fn text_action(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Button {
    Button::new(id).ghost().label(label).h(px(TARGET))
}

impl RenderOnce for TopBar {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let bar = div()
            .flex_none()
            .h(px(HEIGHT))
            .flex()
            .items_center()
            .gap_1()
            .bg(rgb(CANVAS));
        let actions = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_end()
            .gap_1()
            .children(self.actions);
        let Some((label, on_click)) = self.back else {
            return bar
                .pl_4()
                .pr_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xl()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(TEXT))
                        .child(self.title),
                )
                .child(actions);
        };
        let spoken = if label == "Back" {
            label.clone()
        } else {
            format!("Back to {label}").into()
        };
        let back = Button::new("phone-top-bar-back")
            .ghost()
            .accessibility_label(spoken)
            .h(px(TARGET))
            .max_w_full()
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .child(icon("chevron-left", ICON, ACCENT_HOVER))
                    .child(div().truncate().text_color(rgb(ACCENT_HOVER)).child(label)),
            )
            .on_click(on_click);
        // Equal side columns keep the title centered whatever the sides hold.
        bar.px_1()
            .child(div().flex_1().min_w_0().flex().child(back))
            .child(
                div()
                    .flex_none()
                    .max_w(relative(0.5))
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child(self.title),
            )
            .child(div().flex_1().min_w_0().flex().justify_end().child(actions))
    }
}

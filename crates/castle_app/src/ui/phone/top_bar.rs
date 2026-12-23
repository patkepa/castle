//! The top bar every iPhone screen shares, in the style of iOS 26: no title,
//! only floating glass controls. A round orb on the leading edge opens the
//! navigation menu on a root screen, or goes back on a pushed one. The
//! screen's actions, such as "Edit", share one glass capsule on the
//! trailing edge.
//!
//! A screen's "add" action floats above the tab bar instead, as an
//! [`super::orb::ActionOrb`].

use crate::{theme::*, ui::actions::ToggleSidebar, ui::icons::icon};
use gpui::{
    Action, AnyElement, App, ClickEvent, Div, ElementId, SharedString, Window, div, prelude::*, px,
    rgba,
};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};

pub(in crate::ui) const TOP_BAR_HEIGHT: f32 = 56.;
/// Apple's minimum comfortable touch target.
const TARGET: f32 = 44.;
const ICON: u32 = 20;
/// Translucent, so content beneath shows through, like the tab bar.
const GLASS: u32 = 0x1c1c1ed0;
const GLASS_EDGE: u32 = 0xffffff1a;

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement, Default)]
pub(in crate::ui) struct TopBar {
    back: Option<(SharedString, ClickHandler)>,
    actions: Vec<AnyElement>,
}

impl TopBar {
    pub(in crate::ui) fn new() -> Self {
        Self::default()
    }

    /// Paint the controls above a scroll view whose initial inset clears them.
    pub(in crate::ui) fn over(self, content: impl IntoElement) -> Div {
        div()
            .relative()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .child(content)
            .child(div().absolute().top_0().left_0().right_0().child(self))
    }

    /// Replaces the menu orb with a back orb. `label` names the screen it
    /// returns to, for VoiceOver.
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
        .child(icon(name, ICON, TEXT))
}

/// A text button for the top bar, such as "Edit" or "Save".
pub(in crate::ui) fn text_action(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Button {
    Button::new(id)
        .ghost()
        .label(label)
        .h(px(TARGET))
        .px_3()
        .rounded_full()
}

/// A floating glass surface for the bar's controls.
fn glass() -> Div {
    div()
        .flex_none()
        .rounded_full()
        .bg(rgba(GLASS))
        .border_1()
        .border_color(rgba(GLASS_EDGE))
        .shadow_md()
}

fn orb(
    id: &'static str,
    name: &'static str,
    label: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    glass().child(
        Button::new(id)
            .custom(
                ButtonCustomVariant::new(cx)
                    .hover(rgba(0xffffff14).into())
                    .active(rgba(0xffffff24).into()),
            )
            .accessibility_label(label)
            .w(px(TARGET))
            .h(px(TARGET))
            .rounded_full()
            .child(icon(name, ICON, TEXT))
            .on_click(on_click),
    )
}

impl RenderOnce for TopBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let leading = match self.back {
            Some((label, on_click)) => {
                let spoken = if label.is_empty() || label == "Back" {
                    "Back".into()
                } else {
                    format!("Back to {label}").into()
                };
                orb("phone-top-bar-back", "chevron-left", spoken, on_click, cx)
            }
            None => orb(
                "phone-top-bar-menu",
                "menu",
                "Menu".into(),
                |_, window, cx| window.dispatch_action(ToggleSidebar.boxed_clone(), cx),
                cx,
            ),
        };
        let trailing = (!self.actions.is_empty()).then(|| {
            glass()
                .h(px(TARGET + 2.))
                .px_0p5()
                .flex()
                .items_center()
                .children(self.actions)
        });
        div()
            .flex_none()
            .h(px(TOP_BAR_HEIGHT))
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(leading)
            .children(trailing)
    }
}

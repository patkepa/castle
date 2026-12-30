//! One fixed row of named stones on every iPhone page.
use crate::{
    theme::*,
    ui::{
        CastleApp,
        actions::ToggleSidebar,
        brick::{self, Brick},
        icons::icon,
    },
};
use gpui::{
    Action, AnyElement, App, ClickEvent, Div, ElementId, SharedString, Window, div, prelude::*, px,
};
use gpui_kit::component::button::{Button, ButtonVariants};

pub(in crate::ui) const TOP_BAR_HEIGHT: f32 = 44.;
type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub(in crate::ui) struct TopBar {
    brick: Brick,
    title: SharedString,
    back: Option<(SharedString, ClickHandler)>,
    actions: Vec<AnyElement>,
    compact: Option<Div>,
    inbox: Div,
}

impl CastleApp {
    pub(in crate::ui) fn phone_bar(
        &self,
        title: impl Into<SharedString>,
        cx: &mut gpui::Context<Self>,
    ) -> TopBar {
        let compact = self
            .phone
            .as_ref()
            .filter(|_| super::dock().is_side())
            .and_then(|phone| self.phone_actions(phone.active, true, cx));
        let bar = TopBar {
            brick: self.brick.clone(),
            title: title.into(),
            back: None,
            actions: Vec::new(),
            compact,
            inbox: self.inbox_button(cx),
        };
        let destination = self
            .phone_search_origin()
            .map(|tab| tab.label())
            .or_else(|| self.returning_to_results().then_some("Results"));
        bar.when_some(destination, |bar, label| {
            bar.back(
                label,
                cx.listener(|this, _, window, cx| this.phone_pop(window, cx)),
            )
        })
    }
}

impl TopBar {
    pub(in crate::ui) fn over(self, content: impl IntoElement) -> Div {
        div()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .child(self)
            .child(content)
    }
    pub(in crate::ui) fn back(
        mut self,
        label: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        if self.back.is_some() {
            return self;
        }
        self.back = Some((label.into(), Box::new(on_click)));
        self
    }
    pub(in crate::ui) fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }
}

pub(in crate::ui) fn icon_action(
    id: impl Into<ElementId>,
    name: &'static str,
    label: impl Into<SharedString>,
) -> Button {
    Button::new(id)
        .ghost()
        .accessibility_label(label)
        .w(px(44.))
        .h(px(44.))
        .rounded(brick::CORNER)
        .child(icon(name, 19, TEXT))
}

pub(in crate::ui) fn text_action(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Button {
    Button::new(id)
        .ghost()
        .label(label)
        .h(px(44.))
        .px_3()
        .rounded(brick::CORNER)
}

impl RenderOnce for TopBar {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let leading = match self.back {
            Some((label, on_click)) => {
                let plain = label.is_empty() || label == "Back";
                let spoken = if plain {
                    "Back".to_owned()
                } else {
                    format!("Back to {label}")
                };
                Button::new("phone-top-bar-back")
                    .ghost()
                    .h(px(44.))
                    .rounded(brick::CORNER)
                    .accessibility_label(spoken)
                    .max_w(px(116.))
                    .px_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(icon("chevron-left", 14, QUIET))
                            .child(div().truncate().child(if plain {
                                SharedString::from("Back")
                            } else {
                                label
                            })),
                    )
                    .on_click(on_click)
            }
            None => icon_action("phone-top-bar-menu", "menu", "Menu")
                .on_click(|_, window, cx| window.dispatch_action(ToggleSidebar.boxed_clone(), cx)),
        };
        let insets = window.insets();
        let tile = || self.brick.slab().flex_none().h_full().flex().items_center();
        div()
            .flex_none()
            .h(px(TOP_BAR_HEIGHT))
            .mb(px(brick::GAP))
            .flex()
            .gap(px(brick::GAP))
            .child(tile().child(leading))
            .child(
                self.brick
                    .slab()
                    .min_w_0()
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .px_3()
                    .child(div().truncate().font_family(HEAD_FONT).child(self.title)),
            )
            .children(self.actions.into_iter().map(|action| tile().child(action)))
            .when(insets.ime.bottom <= insets.safe_area.bottom, |bar| {
                bar.children(self.compact)
            })
            .child(self.inbox)
    }
}

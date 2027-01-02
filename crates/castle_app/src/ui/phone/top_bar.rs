//! A single row for a phone screen's controls, or a named Back button and title.
use crate::{
    theme::*,
    ui::{
        CastleApp,
        brick::{self, Brick},
        icons::icon,
    },
};
use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, SharedString, Window, div, prelude::*, px,
};
use gpui_kit::component::button::{Button, ButtonVariants};

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub(in crate::ui) struct TopBar {
    brick: Brick,
    content: Option<AnyElement>,
    back: Option<(SharedString, ClickHandler)>,
    actions: Vec<AnyElement>,
    compact: Option<Div>,
}

impl CastleApp {
    pub(in crate::ui) fn phone_bar(
        &self,
        title: impl Into<SharedString>,
        cx: &mut gpui::Context<Self>,
    ) -> TopBar {
        self.phone_root_bar(cx).content(
            self.brick.slab().flex().items_center().px_3().child(
                div()
                    .debug_selector(|| "phone-screen-title".into())
                    .truncate()
                    .font_family(HEAD_FONT)
                    .child(title.into()),
            ),
        )
    }

    pub(in crate::ui) fn phone_root_bar(&self, cx: &mut gpui::Context<Self>) -> TopBar {
        let compact = self
            .phone
            .as_ref()
            .filter(|_| super::dock().is_side())
            .and_then(|phone| {
                self.phone_actions(phone.active, super::actions::ActionRow::Header, cx)
            });
        let bar = TopBar {
            brick: self.brick.clone(),
            content: None,
            back: None,
            actions: Vec::new(),
            compact,
        };
        bar.when(self.returning_to_results(), |bar| {
            bar.back(
                "Results",
                cx.listener(|this, _, window, cx| this.phone_pop(window, cx)),
            )
        })
    }
}

impl TopBar {
    /// The part of the row that can shrink between Back and the trailing actions.
    pub(in crate::ui) fn content(mut self, content: impl IntoElement + Styled) -> Self {
        self.content = Some(content.min_w_0().flex_1().h_full().into_any_element());
        self
    }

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
        let insets = window.insets();
        let compact = self
            .compact
            .filter(|_| insets.ime.bottom <= insets.safe_area.bottom);
        if self.back.is_none()
            && self.content.is_none()
            && self.actions.is_empty()
            && compact.is_none()
        {
            return div();
        }
        let tile = || self.brick.slab().flex_none().h_full().flex().items_center();
        let leading = self.back.map(|(label, on_click)| {
            let plain = label.is_empty() || label == "Back";
            let spoken = if plain {
                "Back".to_owned()
            } else {
                format!("Back to {label}")
            };
            tile().child(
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
                    .on_click(on_click),
            )
        });
        div()
            .debug_selector(|| "phone-top-bar".into())
            .flex_none()
            .h(px(44.))
            .mb(px(brick::GAP))
            .flex()
            .gap(px(brick::GAP))
            .children(leading)
            .children(self.content)
            .children(self.actions.into_iter().map(|action| tile().child(action)))
            .children(compact)
    }
}

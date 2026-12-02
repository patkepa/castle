use crate::ui::{CastleApp, route_history::HistoryDirection};
use gpui::{Context, Div, Window, div, prelude::*, px};
use gpui_kit::component::button::{Button, ButtonVariants};
impl CastleApp {
    pub(super) fn render_phone_documents(
        &self,
        heading: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let header =
            div()
                .flex_none()
                .min_h(px(48.))
                .px_3()
                .flex()
                .items_center()
                .gap_2()
                .when(
                    self.history().step(HistoryDirection::Back).is_some(),
                    |bar| {
                        bar.child(Button::new("phone-back").ghost().label("Back").on_click(
                            cx.listener(|this, _, window, cx| {
                                this.traverse_route_history(HistoryDirection::Back, window, cx);
                            }),
                        ))
                    },
                )
                .child(div().flex_1().text_lg().child("Documents"))
                .when(self.route.is_note() && self.editor.is_none(), |bar| {
                    bar.child(Button::new("phone-edit").ghost().label("Edit").on_click(
                        cx.listener(|this, _, window, cx| this.start_editing(window, cx)),
                    ))
                });
        div()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .child(header)
            .child(self.render_content(heading, window, cx))
    }
}

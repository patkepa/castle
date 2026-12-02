use super::{PhoneTab, TopBar, text_action};
use crate::ui::{CastleApp, library_creation::EntryKind, route_history::HistoryDirection};
use gpui::{Context, Div, Window, div, prelude::*};

impl CastleApp {
    pub(super) fn render_phone_documents(
        &self,
        heading: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let bar =
            TopBar::new(PhoneTab::Documents.label())
                .when(
                    self.history().step(HistoryDirection::Back).is_some(),
                    |bar| {
                        bar.back(
                            "Back",
                            cx.listener(|this, _, window, cx| {
                                this.traverse_route_history(HistoryDirection::Back, window, cx);
                            }),
                        )
                    },
                )
                .when(self.route.is_note() && self.editor.is_none(), |bar| {
                    bar.action(text_action("phone-edit", "Edit").on_click(
                        cx.listener(|this, _, window, cx| this.start_editing(window, cx)),
                    ))
                })
                .when(self.can_create_library_entry(), |bar| {
                    bar.add(
                        "phone-new-note",
                        "New note",
                        cx.listener(|this, _, window, cx| {
                            this.open_library_creation(EntryKind::Note, window, cx);
                        }),
                    )
                });
        div()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .child(bar)
            .child(self.render_content(heading, window, cx))
    }
}

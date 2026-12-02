//! The iPhone Canvas tab: the open canvas below a top bar naming it.

use super::TopBar;
use crate::ui::CastleApp;
use castle_runtime::AppSnapshot;
use gpui::{Context, Div, Window, div, prelude::*};

impl CastleApp {
    pub(super) fn render_phone_canvas(
        &self,
        library: &AppSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let title = self
            .open_canvas_title()
            .unwrap_or_else(|| super::PhoneTab::Canvas.label().to_owned());
        div()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .child(TopBar::new(title))
            .child(self.render_canvas(library, window, cx))
    }
}

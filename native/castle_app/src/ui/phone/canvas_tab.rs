//! The iPhone Canvas tab: the open canvas below the shared top bar.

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
        div()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .child(TopBar::new())
            .child(self.render_canvas(library, window, cx))
    }
}

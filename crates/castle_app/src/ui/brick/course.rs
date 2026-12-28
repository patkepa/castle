//! Rows of stones, such as the one above a page.

use gpui::{App, Div, Entity, Focusable, Window, div, prelude::*, px, rgb};

use super::{GAP, SELECTED};
use crate::{
    theme::*,
    ui::{CastleApp, icons::icon, text_input::TextInput},
};

/// How much brighter a stone is while its text field has the keyboard.
const TYPING: f32 = 12.;

impl CastleApp {
    /// Holds a row of stones. When they don't fit, they start another row.
    pub(in crate::ui) fn course(&self) -> Div {
        div()
            .w_full()
            .flex_none()
            .flex()
            .flex_wrap()
            .gap(px(GAP))
    }

    /// A stone in a row, filled by its content.
    pub(in crate::ui) fn on_stone(&self, content: impl IntoElement) -> Div {
        self.brick
            .slab()
            .h(self.metrics().course)
            .flex()
            .flex_none()
            .items_center()
            .child(content)
    }

    /// One choice of several, each on a stone of its own.
    pub(in crate::ui) fn on_choice(&self, content: impl IntoElement, selected: bool) -> Div {
        let base = if selected { SELECTED } else { 0. };
        div()
            .relative()
            .h(self.metrics().course)
            .flex()
            .flex_none()
            .child(self.brick.stone(None).base(base))
            .child(content)
    }

    /// A field for filtering the page, on a stone that lights up while typing.
    pub(in crate::ui) fn filter_stone(
        &self,
        input: &Entity<TextInput>,
        window: &Window,
        cx: &App,
    ) -> Div {
        let typing = input.focus_handle(cx).is_focused(window);
        div()
            .relative()
            .h(self.metrics().course)
            .flex()
            .items_center()
            .child(
                self.brick
                    .stone(None)
                    .base(if typing { TYPING } else { 0. }),
            )
            .child(
                div()
                    .flex_none()
                    .pl(px(13.))
                    .child(icon("search", 14, if typing { TEXT } else { MUTED })),
            )
            .child(input.clone())
    }
}

/// A count or another quiet detail after the words on a stone.
pub(in crate::ui) fn aside(text: impl Into<gpui::SharedString>) -> Div {
    div()
        .figures()
        .text_size(px(UI_SIZE))
        .text_color(rgb(MUTED))
        .child(text.into())
}

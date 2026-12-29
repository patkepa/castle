//! A single message in either a local or a remote conversation.
use gpui::{
    AvailableSpace, ClipboardItem, Context, Corners, Div, Pixels, Role, SharedString, Stateful,
    canvas, point, prelude::*, px, rgb,
};
use gpui_kit::component::button::Button;

use super::super::{
    CastleApp,
    view::{CHAT_LINE, chat_text},
};
use crate::{
    theme::{QUIET, TEXT},
    ui::{
        brick::{CORNER, pointed},
        controls::toolbar_button,
        icons::icon,
    },
};

const MESSAGE: &str = "chat-message";
const PADDING_Y: f32 = 12.;

pub(in crate::ui) enum Sender<'a> {
    You,
    Agent(&'a str),
}

impl CastleApp {
    /// Keep the sender in the accessibility tree and copy the original text.
    pub(in crate::ui) fn chat_message(
        &self,
        id: impl Into<SharedString>,
        sender: Sender<'_>,
        text: &str,
        cx: &Context<Self>,
        render: impl FnOnce(SharedString) -> Div,
    ) -> Stateful<Div> {
        let id = id.into();
        let (name, base, copy_label) = match sender {
            Sender::You => ("You", 12., "Copy your message".to_owned()),
            Sender::Agent(name) => (name, 0., format!("Copy message from {name}")),
        };
        let text = SharedString::from(text.to_owned());
        let body = render(text.clone())
            .flex_1()
            .min_w_0()
            .py(px(PADDING_Y))
            .map(chat_text);
        let size = self.metrics().message_action;
        let selector = id.clone();
        let copy = toolbar_button("copy-message")
            .debug_selector(move || format!("{selector}-copy"))
            .size(size)
            .p_0()
            .accessibility_label(copy_label)
            .tooltip("Copy message")
            .child(icon("duplicate", 14, QUIET))
            .when(self.policy().hover_actions, |button| {
                super::reveal_action(button, MESSAGE)
            })
            .on_click(cx.listener(move |app, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
                app.show_context_feedback("Copied", cx);
            }));
        self.brick
            .slab_of(self.brick.stone(None).base(base))
            .id(id.clone())
            .debug_selector(move || id.to_string())
            .group(MESSAGE)
            // Let Enter activate the focused button instead of opening a library row.
            .key_context("CastleChatMessage")
            .role(Role::Group)
            .aria_label(name.to_owned())
            .flex()
            .flex_none()
            .w_full()
            .min_w_0()
            .my(px(6.))
            .pl(px(16.))
            .pr(px(6.))
            .gap(px(8.))
            .text_color(rgb(TEXT))
            .child(pointed(MESSAGE, Corners::all(CORNER)))
            .child(body)
            .child(copy_in_view(copy, size))
    }
}

/// Keep Copy beside the first visible lines even when the message is taller
/// than the viewport. Its own column keeps it clear of links and selections.
fn copy_in_view(button: Button, size: Pixels) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let top = bounds.top().max(window.content_mask().bounds.top());
            let inset = px(PADDING_Y + CHAT_LINE / 2.) - size / 2.;
            let y = (top + inset).min(bounds.bottom() - size - inset);
            let mut element = button.into_any_element();
            element.prepaint_as_root(
                point(bounds.left(), y),
                AvailableSpace::min_size(),
                window,
                cx,
            );
            element
        },
        |_, mut element, window, cx| element.paint(window, cx),
    )
    .flex_none()
    .w(size)
}

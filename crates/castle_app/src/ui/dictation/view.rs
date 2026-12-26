use gpui::{Context, Div, FocusHandle, Window, div, prelude::*, px, rgb, svg};
use gpui_kit::{assets::IconName, component::button::Button};

use super::{CastleApp, Phase, ToggleDictation, available};
use crate::{
    theme::*,
    ui::controls::{icon_button, toolbar_button},
};

pub(in crate::ui) fn microphone(id: &'static str) -> Button {
    toolbar_button(id)
        .debug_selector(move || id.into())
        .accessibility_label("Dictate text")
        .size(px(28.))
        .p_0()
        .child(
            svg()
                .path(IconName::Mic.path())
                .size(px(16.))
                .text_color(rgb(TEXT_SECONDARY)),
        )
}

impl CastleApp {
    pub(in crate::ui) fn dictation_button(
        &self,
        id: &'static str,
        focus: FocusHandle,
        cx: &Context<Self>,
    ) -> Option<Button> {
        if !available() {
            return None;
        }
        let current = self
            .dictation
            .session
            .as_ref()
            .is_some_and(|s| s.focus == focus);
        let button = if current {
            icon_button(id, "square", "Stop dictation", true)
        } else {
            microphone(id).tooltip(format!(
                "Dictate text ({})",
                self.dictation.preferences.shortcut()
            ))
        };
        Some(button.on_click(cx.listener(move |app, _, window, cx| {
            if !current {
                app.cancel_dictation(cx);
                focus.focus(window, cx);
            }
            app.toggle_dictation(&ToggleDictation, window, cx);
        })))
    }

    pub(in crate::ui) fn dictation_overlay(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let session = self.dictation.session.as_ref()?;
        let listening = matches!(session.phase, Phase::Listening(_));
        let status = match &session.phase {
            Phase::Preparing(message) => message.clone(),
            Phase::Listening(started) => {
                let seconds = started.elapsed().as_secs();
                format!("Listening   {}:{:02}", seconds / 60, seconds % 60)
            }
            Phase::Finishing => "Finishing…".into(),
        };
        let bottom = window.viewport_size().height - window.fully_visible_bounds().bottom();
        let size = self.metrics().note_touch_target;
        let preview = &session.preview;
        let text = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_xs().text_color(rgb(MUTED)).child(status))
            .when(!preview.is_empty(), |d| {
                let start = preview.char_indices().rev().nth(59).map_or(0, |(i, _)| i);
                d.child(
                    div()
                        .text_sm()
                        .line_clamp(2)
                        .child(preview[start..].to_owned()),
                )
            });
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(bottom + px(16.))
                .flex()
                .justify_center()
                .px_3()
                .child(
                    div()
                        .debug_selector(|| "dictation-preview".into())
                        .occlude()
                        .max_w(px(460.))
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .bg(rgb(RAISED))
                        .border_1()
                        .border_color(rgb(LINE))
                        .rounded_xl()
                        .shadow_lg()
                        .pl_4()
                        .pr_2()
                        .py_2()
                        .child(
                            div()
                                .size(px(9.))
                                .flex_none()
                                .rounded_full()
                                .bg(rgb(if listening { DANGER } else { WAITING })),
                        )
                        .child(text)
                        .child(
                            icon_button(
                                "dictation-cancel",
                                "cross",
                                "Cancel dictation (Esc)",
                                false,
                            )
                            .size(size)
                            .on_click(cx.listener(|app, _, _, cx| app.cancel_dictation(cx))),
                        )
                        .when(listening, |d| {
                            d.child(
                                icon_button(
                                    "dictation-insert",
                                    "tick",
                                    "Finish and insert (Return)",
                                    true,
                                )
                                .size(size)
                                .on_click(cx.listener(|app, _, _, cx| app.finish_dictation(cx))),
                            )
                        }),
                ),
        )
    }
}

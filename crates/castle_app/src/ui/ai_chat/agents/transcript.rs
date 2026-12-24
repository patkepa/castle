use gpui::{
    ClipboardItem, Context, Div, FontWeight, SharedString, Stateful, div, prelude::*, px, rgb,
};
use gpui_kit::component::text::TextView;

use super::{CastleApp, Thread, Turn, view::glyph};
use crate::{
    theme::*,
    ui::{controls::toolbar_button, icons::icon},
};

pub(super) fn code(text: &str, diff: bool) -> Div {
    let block = div()
        .text_size(px(12.))
        .line_height(px(19.))
        .font_family(CODE_FONT)
        .rounded_md()
        .border_1()
        .border_color(rgb(LINE))
        .bg(rgb(PANEL))
        .py_2();
    if !diff {
        return block.px_3().child(text.to_owned());
    }
    block.children(text.lines().map(|line| {
        let (ink, background) = match line.chars().next() {
            Some('+') => (0x8dd4a4, 0x10251b),
            Some('-') => (0xf39898, 0x32191a),
            Some('@') => (ACCENT_HOVER, ACTIVE),
            _ => (TEXT_SECONDARY, PANEL),
        };
        div()
            .px_3()
            .min_h(px(19.))
            .bg(rgb(background))
            .text_color(rgb(ink))
            .child(line.to_owned())
    }))
}

impl CastleApp {
    pub(super) fn agent_transcript(
        &self,
        thread: &Thread,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(("agent-transcript", thread.draft.entity_id()))
            .track_scroll(&thread.scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .py_3()
            .children(
                thread
                    .turns
                    .iter()
                    .enumerate()
                    .map(|(index, turn)| self.agent_turn(index, turn, thread, cx)),
            )
            .when(thread.active.is_some(), |list| {
                list.child(
                    div()
                        .flex()
                        .gap_2()
                        .items_center()
                        .text_xs()
                        .text_color(rgb(ACCENT_HOVER))
                        .child(icon("circle", 10, ACCENT_HOVER))
                        .child("Working…"),
                )
            })
    }

    fn agent_turn(
        &self,
        index: usize,
        turn: &Turn,
        thread: &Thread,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let role = thread.role;
        let mut section = div()
            .id(("agent-turn", index))
            .flex()
            .flex_col()
            .gap_3()
            .pb_5()
            .child(
                div().flex().justify_end().child(
                    div()
                        .max_w(gpui::relative(0.9))
                        .bg(rgb(ACTIVE))
                        .rounded_lg()
                        .px_4()
                        .py_3()
                        .text_sm()
                        .child(turn.question.clone()),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon(glyph(role), 15, ACCENT_HOVER))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(role.label()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(turn.provider.label()),
                    ),
            );
        if !turn.steps.is_empty() {
            let steps = turn.steps.iter().enumerate().map(|(i, step)| {
                let mut row = div().flex().flex_col().gap_1();
                if let Some(detail) = &step.detail {
                    row = row.child(
                        div().flex().child(
                            toolbar_button(SharedString::from(format!(
                                "agent-activity-{index}-{i}"
                            )))
                            .child(icon(
                                if step.expanded {
                                    "chevron-down"
                                } else {
                                    "chevron-right"
                                },
                                12,
                                MUTED,
                            ))
                            .child(div().text_xs().child(step.label.clone()))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let steps =
                                        &mut this.ai_chat.agents.current_mut().turns[index].steps;
                                    steps[i].expanded = !steps[i].expanded;
                                    cx.notify();
                                },
                            )),
                        ),
                    );
                    if step.expanded {
                        row = row.child(code(detail, detail.starts_with("@@")));
                    }
                } else {
                    row = row.child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(step.label.clone()),
                    );
                }
                row
            });
            section = section.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pl_3()
                    .border_l_1()
                    .border_color(rgb(LINE))
                    .children(steps),
            );
        }
        if !turn.answer.is_empty() {
            // Untrusted output must never fetch remote images or open local URLs.
            section = section.child(
                div().text_sm().line_height(px(22.)).child(
                    TextView::markdown(("agent-answer", index), turn.answer.clone())
                        .selectable(true)
                        .scrollable(false)
                        .image_source(|_| "16/media".into())
                        .link(|_, _| None),
                ),
            );
        }
        if let Some(error) = &turn.error {
            section = section.child(
                div()
                    .text_sm()
                    .text_color(rgb(WAITING))
                    .child(error.clone()),
            );
        }
        section.child(
            div()
                .flex()
                .gap_2()
                .when(!turn.answer.is_empty(), |actions| {
                    actions.child(
                        toolbar_button(("agent-copy", index))
                            .label("Copy")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let answer = &this.ai_chat.agents.current().turns[index].answer;
                                cx.write_to_clipboard(ClipboardItem::new_string(answer.clone()));
                                this.show_context_feedback("Copied", cx);
                            })),
                    )
                })
                .when(
                    turn.error.is_some()
                        && thread.active.is_none()
                        && thread.draft.read(cx).value().is_empty(),
                    |actions| {
                        actions.child(
                            toolbar_button(("agent-restore", index))
                                .label("Restore prompt")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let prompt =
                                        &this.ai_chat.agents.current().turns[index].question;
                                    this.set_agent_prompt(prompt, window, cx);
                                })),
                        )
                    },
                ),
        )
    }
}

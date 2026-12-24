use gpui::{
    ClipboardItem, Context, Div, FontWeight, SharedString, Stateful, div, prelude::*, px, rgb,
};
use gpui_kit::component::text::TextView;

use super::{Activity, CastleApp, Thread, Turn};
use crate::{
    theme::*,
    ui::{controls::toolbar_button, icons::icon},
};
use castle_runtime::coding::Content;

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
    pub(super) fn code_transcript(&self, thread: &Thread, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id(("code-transcript", thread.draft.entity_id()))
            .track_scroll(&thread.scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .py_2()
            .children(
                thread
                    .turns
                    .iter()
                    .enumerate()
                    .map(|(index, turn)| self.code_turn(thread, index, turn, cx)),
            )
            .when(thread.busy() && thread.approvals.is_empty(), |list| {
                list.child(
                    div()
                        .flex()
                        .gap_2()
                        .items_center()
                        .text_xs()
                        .text_color(rgb(ACCENT_HOVER))
                        .child(icon("circle", 10, ACCENT_HOVER))
                        .child(if thread.activity == Activity::Stopping {
                            "Stopping…"
                        } else {
                            "Working…"
                        }),
                )
            })
    }

    fn code_turn(
        &self,
        thread: &Thread,
        index: usize,
        turn: &Turn,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut section = div()
            .id(("code-turn", index))
            .flex()
            .flex_col()
            .gap_2()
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
                        .child(turn.prompt.clone()),
                ),
            )
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Codex"),
            );

        let mut answer = None;
        for (i, item) in turn.items.iter().enumerate() {
            match &item.content {
                Content::Message(text) if !text.is_empty() => {
                    // Model output must not load remote images or open local URLs.
                    section = section.child(
                        div().text_sm().line_height(px(22.)).child(
                            TextView::markdown(
                                SharedString::from(format!("answer-{index}-{i}")),
                                text.clone(),
                            )
                            .selectable(true)
                            .scrollable(false)
                            .image_source(|_| "16/media".into())
                            .link(|_, _| None),
                        ),
                    );
                    answer = Some(text);
                }
                Content::Message(_) => {}
                Content::Activity {
                    label,
                    detail,
                    diff,
                } => {
                    section =
                        section.child(self.code_step(thread, (index, i), label, detail, *diff, cx));
                }
            }
        }
        if !turn.diff.is_empty() {
            section = section.child(self.code_step(
                thread,
                (index, usize::MAX),
                "View changes",
                &turn.diff,
                true,
                cx,
            ));
        }
        if let Some(error) = &turn.error {
            section = section.child(
                div()
                    .text_sm()
                    .text_color(rgb(WAITING))
                    .child(error.clone()),
            );
        }
        let mut actions = div().flex().gap_2();
        if let Some(answer) = answer {
            let text = answer.clone();
            actions = actions.child(toolbar_button(("code-copy", index)).label("Copy").on_click(
                cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                    this.show_context_feedback("Copied", cx);
                }),
            ));
        }
        if turn.error.is_some() && !thread.busy() && thread.draft.read(cx).value().is_empty() {
            let prompt = turn.prompt.clone();
            actions = actions.child(
                toolbar_button(("code-restore", index))
                    .label("Restore prompt")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        use gpui::Focusable;
                        let draft = &this.coding.current().draft;
                        draft.update(cx, |draft, cx| {
                            draft.set_value(prompt.clone(), window, cx);
                            draft.set_selected_range(prompt.len()..prompt.len(), cx);
                        });
                        window.focus(&draft.focus_handle(cx), cx);
                    })),
            );
        }
        section.child(actions)
    }

    fn code_step(
        &self,
        thread: &Thread,
        position: (usize, usize),
        label: &str,
        detail: &str,
        diff: bool,
        cx: &Context<Self>,
    ) -> Div {
        let expanded = thread.expanded.contains(&position);
        let (turn, item) = position;
        let mut row = div().flex().flex_col().min_w_0().gap_1();
        if detail.is_empty() {
            return row.child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(label.to_owned()),
            );
        }
        row = row.child(
            div().flex().min_w_0().child(
                toolbar_button(SharedString::from(format!("code-step-{turn}-{item}")))
                    .debug_selector(move || format!("code-step-{turn}-{item}"))
                    .max_w_full()
                    .child(icon(
                        if expanded {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        },
                        12,
                        MUTED,
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(rgb(TEXT_SECONDARY))
                            .child(label.to_owned()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let expanded = &mut this.coding.current_mut().expanded;
                        if !expanded.remove(&position) {
                            expanded.insert(position);
                        }
                        cx.notify();
                    })),
            ),
        );
        if expanded {
            row = row.child(code(detail, diff));
        }
        row
    }
}

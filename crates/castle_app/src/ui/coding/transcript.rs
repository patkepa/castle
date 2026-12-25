use gpui::{
    ClipboardItem, Context, Div, FontWeight, SharedString, Stateful, div, prelude::*, px, rgb,
};
use gpui_kit::base::TextView;

use super::{Action, Activity, CastleApp, Thread, Turn, view::caption};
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

fn prompt(text: String) -> Div {
    div().flex().justify_end().child(
        div()
            .max_w(gpui::relative(0.9))
            .bg(rgb(ACTIVE))
            .rounded_lg()
            .px_4()
            .py_3()
            .text_sm()
            .child(text),
    )
}

fn progress(text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .gap_2()
        .items_center()
        .text_xs()
        .text_color(rgb(ACCENT_HOVER))
        .child(icon("circle", 10, ACCENT_HOVER))
        .child(text.into())
}

/// A first message on its way to the agent, where its turn will appear.
pub(super) fn sending(thread: &Thread, text: String) -> Stateful<Div> {
    div()
        .id("code-sending")
        .debug_selector(|| "code-sending".into())
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .py_2()
        .child(prompt(text).pb_5())
        .child(progress(if thread.held {
            format!("Connecting to {}…", thread.agent.name())
        } else {
            "Working…".into()
        }))
}

impl CastleApp {
    pub(super) fn code_transcript(&self, thread: &Thread, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id(("code-transcript", thread.draft.entity_id()))
            .debug_selector(|| "code-transcript".into())
            .track_scroll(&thread.scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .py_2()
            .when_some(thread.older.clone(), |list, cursor| {
                let key = thread.key();
                list.child(
                    toolbar_button("code-older")
                        .label("Load earlier messages")
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.coding.current_mut().older = None;
                            app.coding.send(Action::Older {
                                key,
                                before: cursor.clone(),
                            });
                            cx.notify();
                        })),
                )
            })
            .children(
                thread
                    .turns
                    .iter()
                    .enumerate()
                    .map(|(index, turn)| self.code_turn(thread, index, turn, cx)),
            )
            .when(thread.busy() && !thread.waiting(), |list| {
                list.child(progress(if thread.activity == Activity::Stopping {
                    "Stopping…"
                } else {
                    "Working…"
                }))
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
            .child(prompt(turn.prompt.clone()))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.coding.agent().name()),
            );

        if let Some(duration) = turn.duration_ms {
            section = section.child(caption(format!(
                "Worked for {:.1}s",
                duration as f64 / 1000.
            )));
        }
        if !turn.plan.is_empty() {
            let done = turn.plan.iter().filter(|(_, s)| s == "completed").count();
            section = section.child(
                toolbar_button(("plan", index))
                    .label(format!("Plan   {done}/{}", turn.plan.len()))
                    .on_click(cx.listener(|app, _, _, cx| {
                        let t = app.coding.current_mut();
                        t.collapsed_plan = !t.collapsed_plan;
                        cx.notify();
                    })),
            );
            if !thread.collapsed_plan {
                for (step, status) in &turn.plan {
                    let (mark, color) = match status.as_str() {
                        "completed" => ("✓", MUTED),
                        "inProgress" => ("●", ACCENT_HOVER),
                        _ => ("○", TEXT_SECONDARY),
                    };
                    section =
                        section.child(caption(format!("{mark}  {step}")).text_color(rgb(color)));
                }
            }
        }
        let mut answer = None;
        let mut group_end = 0;
        for (i, item) in turn.items.iter().enumerate() {
            if i < group_end {
                continue;
            }
            match &item.content {
                Content::Message(text) if !text.is_empty() => {
                    // Only project-local Markdown links may open the internal source preview.
                    let app = cx.weak_entity();
                    let key = thread.key();
                    section = section.child(
                        div().text_sm().line_height(px(22.)).child(
                            TextView::markdown(
                                SharedString::from(format!("answer-{index}-{i}")),
                                text.clone(),
                            )
                            .code_block_highlighter(|block| highlight_code(&block.code()))
                            .selectable(true)
                            .scrollable(false)
                            .image_source(|_| "16/media".into())
                            .link(|link, _| file_link(&link.url).map(|_| link.clone()))
                            .on_link_click(move |url, _, _, cx| {
                                if let Some((path, line)) = file_link(url) {
                                    let _ = app.update(cx, |app, cx| {
                                        if app
                                            .coding
                                            .threads
                                            .get(app.coding.selected)
                                            .is_some_and(|t| t.key() == key)
                                        {
                                            app.preview_code(path, false, line, cx);
                                        }
                                    });
                                }
                            })
                            .code_block_actions(|block, _, _| {
                                let code = block.code().to_string();
                                toolbar_button("copy-block").label("Copy code").on_click(
                                    move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            code.clone(),
                                        ));
                                    },
                                )
                            }),
                        ),
                    );
                    answer = Some(text);
                }
                Content::Message(_) => {}
                Content::User(text) => {
                    section = section.child(
                        div()
                            .bg(rgb(ACTIVE))
                            .rounded_md()
                            .p_2()
                            .text_sm()
                            .child(text.clone()),
                    )
                }
                Content::Progress(text) => {
                    section = section.child(caption(text.clone()).text_color(rgb(TEXT_SECONDARY)))
                }
                Content::Inspection { label, detail } => {
                    let group = turn.items[i..]
                        .iter()
                        .take_while(|it| matches!(it.content, Content::Inspection { .. }))
                        .count();
                    group_end = i + group;
                    if group == 1 {
                        section = section.child(self.code_step(
                            thread,
                            (index, i),
                            label,
                            detail,
                            false,
                            cx,
                        ));
                    } else {
                        let text = turn.items[i..group_end]
                            .iter()
                            .filter_map(|it| match &it.content {
                                Content::Inspection { detail, .. } => Some(detail.as_str()),
                                _ => None,
                            })
                            .collect::<Vec<_>>()
                            .join("\n\n");
                        section = section.child(self.code_step(
                            thread,
                            (index, i),
                            &format!("Explored project · {group} reads and searches"),
                            &text,
                            false,
                            cx,
                        ));
                    }
                }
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
        if !thread.busy() && thread.id.is_some() {
            actions = actions.child(
                toolbar_button(("code-edit", index))
                    .label("Edit in fork")
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.fork_code(Some(index), window, cx)
                    })),
            );
        }
        if let Some(answer) = answer {
            let note = answer.clone();
            let task = answer.clone();
            if !thread.busy() {
                actions = actions
                    .flex_wrap()
                    .child(
                        toolbar_button(("code-note", index))
                            .label("Save note")
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.save_code_note(note.clone(), window, cx)
                            })),
                    )
                    .child(
                        toolbar_button(("code-task", index))
                            .label("New task")
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.task_from_code(&task, window, cx)
                            })),
                    );
            }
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

fn file_link(url: &str) -> Option<(String, Option<usize>)> {
    let url = url.strip_prefix("file://").unwrap_or(url);
    if url.contains("://") || url.starts_with("//") || url.contains('?') {
        return None;
    }
    let (path, line) = url
        .rsplit_once("#L")
        .or_else(|| url.rsplit_once(':'))
        .and_then(|(path, line)| Some((path, Some(line.split('-').next()?.parse().ok()?))))
        .unwrap_or((url, None));
    if path.is_empty() || path.contains(':') {
        return None;
    }
    let path = percent_encoding::percent_decode_str(path)
        .decode_utf8()
        .ok()?
        .into_owned();
    Some((path, line))
}

// Lightweight highlighting for fenced snippets. The renderer expects UTF-8 byte ranges.
fn highlight_code(text: &str) -> Vec<(std::ops::Range<usize>, gpui::HighlightStyle)> {
    static TOKEN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
        r#""(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'|//[^\n]*|#[ \t][^\n]*|\b(?:async|await|break|case|class|const|continue|def|else|enum|export|false|fn|for|from|func|function|if|impl|import|in|let|match|mod|mut|new|null|pub|return|self|static|struct|switch|trait|true|type|use|var|while|yield)\b|\b[0-9]+(?:\.[0-9]+)?\b"#
    ).unwrap()
    });
    TOKEN
        .find_iter(text)
        .map(|token| {
            let color = match token.as_str().as_bytes()[0] {
                b'/' | b'#' => MUTED,
                b'"' | b'\'' => 0x8dd4a4,
                b'0'..=b'9' => 0xf5c584,
                _ => ACCENT_HOVER,
            };
            (
                token.range(),
                gpui::HighlightStyle {
                    color: Some(rgb(color).into()),
                    ..Default::default()
                },
            )
        })
        .collect()
}

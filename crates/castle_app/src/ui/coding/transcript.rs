use std::{ops::Range, sync::LazyLock};

use gpui::{
    ClipboardItem, Context, Div, ElementId, SharedString, Stateful, div, prelude::*, px, rgb,
};
use gpui_kit::{
    base::{TextView, TextViewStyle},
    component::{button::Button, tooltip::Tooltip},
};

use super::{
    Action, Activity, CastleApp, Thread, Turn, patch,
    steps::{self, Block, Fold},
    view::{caption, chat_text, column, row},
};
use crate::{
    theme::*,
    ui::{
        controls::toolbar_button,
        icons::{icon, motion::disclosure},
    },
};
use castle_runtime::coding::{Content, StepKind, StepStatus};
use regex::Regex;

pub(super) fn code(text: &str) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(19.))
        .font_family(CODE_FONT)
        .rounded_md()
        .border_1()
        .border_color(rgb(LINE))
        .bg(rgb(PANEL))
        .px_3()
        .py_2()
        .child(text.to_owned())
}

fn prompt(text: String) -> Div {
    div().flex().justify_end().child(
        div()
            .max_w(gpui::relative(0.9))
            .bg(rgb(ACTIVE))
            .rounded_lg()
            .px_4()
            .py_3()
            .map(chat_text)
            .child(text),
    )
}

fn progress(text: impl Into<SharedString>) -> Div {
    row().child(icon("circle", 10, ACCENT_HOVER)).child(
        caption(text)
            .min_w_0()
            .flex_1()
            .truncate()
            .text_color(rgb(TEXT_SECONDARY)),
    )
}

/// A message on its way to the agent, where its turn will appear.
fn pending(thread: &Thread, text: String) -> Div {
    div()
        .debug_selector(|| "code-sending".into())
        .child(prompt(text).pb_5())
        .child(progress(if thread.held {
            format!("Connecting to {}…", thread.agent.name())
        } else {
            "Working…".into()
        }))
}

pub(super) fn sending(thread: &Thread, text: String) -> Stateful<Div> {
    div()
        .id("code-sending")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .py_2()
        .child(pending(thread, text))
}

fn glyph(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Edit => "edit",
        StepKind::Command => "input",
        StepKind::Explore => "search",
        StepKind::Web => "globe-network",
        StepKind::Agent => "people",
        StepKind::Tool => "cog",
    }
}

/// A turn's actions stay out of the way until it is hovered or they have the
/// keyboard's focus. The newest turn always shows them.
fn turn_action(
    id: &'static str,
    index: usize,
    glyph: &'static str,
    label: &'static str,
    quiet: bool,
) -> Button {
    toolbar_button((id, index))
        .debug_selector(move || format!("{id}-{index}"))
        .size(px(28.))
        .p_0()
        .accessibility_label(label)
        .tooltip(label)
        .child(icon(glyph, 14, MUTED))
        .when(quiet, |button| {
            button
                .opacity(0.)
                .group_hover(turn_group(index), |style| style.opacity(1.))
                .focus_visible(|style| style.opacity(1.))
        })
}

fn turn_group(index: usize) -> SharedString {
    format!("code-turn-{index}").into()
}

impl Thread {
    /// Whether the agent is working on the last turn now.
    fn live(&self) -> bool {
        self.started.is_some()
    }

    fn work_open(&self, turn: usize, range: &Range<usize>) -> bool {
        self.folds
            .iter()
            .any(|(t, fold)| matches!(fold, Fold::Work(item) if *t == turn && range.contains(item)))
    }

    fn toggle_work(&mut self, turn: usize, range: Range<usize>) {
        let open = self.work_open(turn, &range);
        self.folds.retain(
            |(t, fold)| !matches!(fold, Fold::Work(item) if *t == turn && range.contains(item)),
        );
        if !open {
            self.folds.insert((turn, Fold::Work(range.start)));
        }
    }

    /// Opens whatever hides an item, such as one that a search found.
    pub(super) fn unfold(&mut self, turn: usize, item: usize) {
        self.folds.insert((turn, Fold::Work(item)));
        self.folds.insert((turn, Fold::Step(item)));
    }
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
            .map(|list| {
                if let Some(message) = &thread.recovered {
                    return list.child(pending(thread, message.prompt.clone()));
                }
                match thread.activity {
                    Activity::Compacting => list.child(progress("Compacting…")),
                    Activity::Stopping if !thread.live() => list.child(progress("Stopping…")),
                    _ => list,
                }
            })
    }

    fn code_turn(
        &self,
        thread: &Thread,
        index: usize,
        turn: &Turn,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let last = index + 1 == thread.turns.len();
        let live = last && thread.live();
        let blocks = steps::layout(&turn.items, live);
        let time = turn
            .duration_ms
            .filter(|_| !live)
            .map(|time| steps::duration((time + 500) / 1000));
        let folds = |block: &&Block| matches!(block, Block::Work(_));
        // With one fold the time belongs to it. Otherwise it's about the turn.
        let on_fold = blocks.iter().filter(folds).count() == 1;
        let mut section = column()
            .id(("code-turn", index))
            .group(turn_group(index))
            .gap_3()
            .pb_4()
            .child(prompt(turn.prompt.clone()))
            .children(self.code_plan(thread, index, turn, live, cx));
        for block in blocks {
            section = match block {
                Block::Item(i) => section.children(self.code_item(thread, index, i, cx)),
                Block::Work(range) => {
                    let time = time.clone().filter(|_| on_fold);
                    section.child(self.code_work(thread, index, range, time, cx))
                }
            };
        }
        if live && !thread.waiting() {
            section = section.child(self.code_live(thread, index, turn, cx));
        }
        if !turn.diff.is_empty() {
            section = section.child(self.code_turn_diff(thread, index, turn, cx));
        }
        if let Some(error) = &turn.error {
            section = section.child(
                row()
                    .items_start()
                    .text_sm()
                    .text_color(rgb(WAITING))
                    .child(div().pt(px(3.)).child(icon("warning-sign", 14, WAITING)))
                    .child(div().min_w_0().child(error.clone())),
            );
        }
        if live {
            return section;
        }
        let time = time.filter(|_| !on_fold);
        section.child(self.code_turn_actions(thread, index, turn, time, last, cx))
    }

    /// Open while the agent follows it, then one line.
    fn code_plan(
        &self,
        thread: &Thread,
        index: usize,
        turn: &Turn,
        live: bool,
        cx: &Context<Self>,
    ) -> Option<Div> {
        if turn.plan.is_empty() {
            return None;
        }
        let open = thread.folds.contains(&(index, Fold::Plan)) != live;
        let done = turn.plan.iter().filter(|(_, s)| s == "completed").count();
        let label = format!("Plan · {done} of {}", turn.plan.len());
        let steps = turn.plan.iter().map(|(step, status)| {
            let (glyph, tint, ink) = match status.as_str() {
                "completed" => ("tick-circle", MUTED, MUTED),
                "inProgress" => ("circle", ACCENT_HOVER, TEXT),
                _ => ("circle", LINE, TEXT_SECONDARY),
            };
            row()
                .items_start()
                .child(div().flex_none().pt(px(2.)).child(icon(glyph, 12, tint)))
                .child(caption(step.clone()).min_w_0().text_color(rgb(ink)))
        });
        Some(
            column()
                .gap_1()
                .child(
                    fold_row(("code-plan", index), open, &label, [fold_label(&label)])
                        .on_click(self.toggle(index, Fold::Plan, cx)),
                )
                .when(open, |view| view.child(column().pl_6().children(steps))),
        )
    }

    fn toggle(
        &self,
        turn: usize,
        fold: Fold,
        cx: &Context<Self>,
    ) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
        cx.listener(move |app, _, _, cx| {
            let folds = &mut app.coding.current_mut().folds;
            if !folds.remove(&(turn, fold)) {
                folds.insert((turn, fold));
            }
            cx.notify();
        })
    }

    fn code_item(
        &self,
        thread: &Thread,
        turn: usize,
        index: usize,
        cx: &Context<Self>,
    ) -> Option<Div> {
        match &thread.turns[turn].items[index].content {
            Content::Message(text) | Content::Progress(text) if text.is_empty() => None,
            Content::Message(text) => Some(self.code_answer(thread, (turn, index), text, cx)),
            Content::Progress(text) => Some(
                div()
                    .map(chat_text)
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(text.clone()),
            ),
            Content::User(text) => Some(prompt(text.clone())),
            Content::Inspection { .. } | Content::Activity { .. } => {
                Some(self.code_step(thread, (turn, index), None, cx))
            }
        }
    }

    fn code_answer(
        &self,
        thread: &Thread,
        (turn, index): (usize, usize),
        text: &str,
        cx: &Context<Self>,
    ) -> Div {
        // Web links open in the browser, and only project-local ones may open the
        // internal source preview. Anything else stays text.
        let app = cx.weak_entity();
        let key = thread.key();
        let style = TextViewStyle::from_theme(&gpui_kit::base::Theme::global(cx)).with_code_block(
            gpui::StyleRefinement::default()
                .text_sm()
                .bg(rgb(PANEL))
                .rounded_md()
                .border_1()
                .border_color(rgb(LINE)),
        );
        div().map(chat_text).child(
            TextView::markdown(
                SharedString::from(format!("answer-{turn}-{index}")),
                text.to_owned(),
            )
            .code_block_highlighter(|block| {
                highlight_code(&block.code(), &block.lang().unwrap_or_default())
            })
            .style(style)
            .selectable(true)
            .scrollable(false)
            .image_source(|_| "16/media".into())
            .link(|link, _| {
                (web_link(&link.url) || file_link(&link.url).is_some()).then(|| link.clone())
            })
            // The text of a link can say anything, so show where it goes.
            .link_tooltip(|url, window, cx| Tooltip::new(url.clone()).build(window, cx))
            .on_link_click(move |url, _, _, cx| {
                if web_link(url) {
                    cx.open_url(url);
                } else if let Some((path, line)) = file_link(url) {
                    let _ = app.update(cx, |app, cx| {
                        if app
                            .coding
                            .threads
                            .get(app.coding.selected)
                            .is_some_and(|t| t.key() == key)
                        {
                            app.open_code_source(path, line, cx);
                        }
                    });
                }
            })
            .code_block_actions(|block, _, _| {
                let code = block.code().to_string();
                toolbar_button("copy-block")
                    .size(px(28.))
                    .p_0()
                    .accessibility_label("Copy code")
                    .tooltip("Copy code")
                    .child(icon("duplicate", 14, MUTED))
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
                    })
            }),
        )
    }

    /// Finished work behind one line, such as "Edited 3 files, ran 2 commands".
    fn code_work(
        &self,
        thread: &Thread,
        turn: usize,
        range: Range<usize>,
        time: Option<String>,
        cx: &Context<Self>,
    ) -> Div {
        let open = thread.work_open(turn, &range);
        let (text, problems) = steps::summary(&thread.turns[turn].items[range.clone()]);
        let start = range.start;
        let label = [text.as_str(), &problems]
            .into_iter()
            .chain(time.as_deref())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let contents = [fold_label(&text)]
            .into_iter()
            .chain((!problems.is_empty()).then(|| {
                caption(problems.clone())
                    .flex_none()
                    .text_color(rgb(DANGER))
            }))
            .chain(time.map(|time| caption(time).flex_none()));
        let items = open.then(|| {
            column()
                .gap_1()
                .ml(px(13.))
                .pl_3()
                .border_l_1()
                .border_color(rgb(LINE_SOFT))
                .children(
                    range
                        .clone()
                        .filter_map(|i| self.code_item(thread, turn, i, cx)),
                )
        });
        column()
            .gap_1()
            .child(
                fold_row(
                    SharedString::from(format!("code-work-{turn}-{start}")),
                    open,
                    &label,
                    contents,
                )
                .debug_selector(move || format!("code-work-{turn}-{start}"))
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.coding.current_mut().toggle_work(turn, range.clone());
                    cx.notify();
                })),
            )
            .children(items)
    }

    /// What the agent is doing now and for how long.
    fn code_live(&self, thread: &Thread, index: usize, turn: &Turn, cx: &Context<Self>) -> Div {
        let elapsed = thread.started.map_or(0, |start| start.elapsed().as_secs());
        let time = steps::duration(elapsed);
        let view = column().gap_1().debug_selector(|| "code-working".into());
        let running: Vec<_> = (0..turn.items.len())
            .filter(|&i| steps::running(&turn.items[i]))
            .collect();
        let stopping = thread.activity == Activity::Stopping;
        if !stopping && !running.is_empty() {
            return view.children(running.into_iter().enumerate().map(|(row, i)| {
                let time = (row == 0).then(|| time.clone());
                self.code_step(thread, (index, i), time, cx)
            }));
        }
        let plan = turn.plan.iter().find(|(_, status)| status == "inProgress");
        let text = match plan {
            _ if stopping => "Stopping…".to_owned(),
            Some((step, _)) => step.clone(),
            None => "Working…".to_owned(),
        };
        // The thread's timer redraws once a second, so the mark can beat
        // without an animation that would redraw the page all the time.
        let resting = elapsed % 2 == 1 && !cx.reduce_motion();
        view.child(
            row()
                .h(px(28.))
                .px_2()
                .child(
                    div()
                        .flex_none()
                        .when(resting, |mark| mark.opacity(0.4))
                        .child(icon("circle", 10, ACCENT_HOVER)),
                )
                .child(
                    caption(text)
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_color(rgb(TEXT_SECONDARY)),
                )
                .child(caption(time).flex_none()),
        )
    }

    fn code_turn_diff(
        &self,
        thread: &Thread,
        index: usize,
        turn: &Turn,
        cx: &Context<Self>,
    ) -> Div {
        let open = thread.folds.contains(&(index, Fold::Diff));
        let stats = patch::stats(&turn.diff);
        let label = match stats.files.as_slice() {
            [] => "Changes".to_owned(),
            [file] => file.clone(),
            files => format!("{} files changed", files.len()),
        };
        column()
            .gap_1()
            .child(
                fold_row(
                    ("code-diff", index),
                    open,
                    &format!("{label}, {} added, {} removed", stats.added, stats.removed),
                    [fold_label(&label)]
                        .into_iter()
                        .chain(change_counts(stats.added, stats.removed)),
                )
                .debug_selector(move || format!("code-diff-{index}"))
                .on_click(self.toggle(index, Fold::Diff, cx)),
            )
            .when(open, |view| view.child(patch::view(&turn.diff, false)))
    }

    fn code_turn_actions(
        &self,
        thread: &Thread,
        index: usize,
        turn: &Turn,
        time: Option<String>,
        last: bool,
        cx: &Context<Self>,
    ) -> Div {
        let quiet = !last;
        let busy = thread.busy();
        let mut actions = row().gap_1();
        let answer = turn
            .items
            .iter()
            .rev()
            .find_map(|item| match &item.content {
                Content::Message(text) if !text.is_empty() => Some(text),
                _ => None,
            });
        if let Some(answer) = answer {
            let text = answer.clone();
            actions = actions.child(
                turn_action("code-copy", index, "duplicate", "Copy answer", quiet).on_click(
                    cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                        this.show_context_feedback("Copied", cx);
                    }),
                ),
            );
        }
        if !busy && thread.id.is_some() {
            actions = actions.child(
                turn_action("code-edit", index, "edit", "Edit in fork", quiet).on_click(
                    cx.listener(move |app, _, window, cx| app.fork_code(Some(index), window, cx)),
                ),
            );
        }
        if let Some(answer) = answer.filter(|_| !busy) {
            let note = answer.clone();
            let task = answer.clone();
            actions = actions
                .child(
                    turn_action("code-note", index, "document", "Save as note", quiet).on_click(
                        cx.listener(move |app, _, window, cx| {
                            app.save_code_note(note.clone(), window, cx)
                        }),
                    ),
                )
                .child(
                    turn_action("code-task", index, "tick-circle", "New task", quiet).on_click(
                        cx.listener(move |app, _, window, cx| {
                            app.task_from_code(&task, window, cx)
                        }),
                    ),
                );
        }
        if turn.error.is_some() && !busy && thread.draft.read(cx).value().is_empty() {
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
        actions.children(time.map(|time| caption(time).pl_1()))
    }

    /// One step. `clock` is the running turn's time, on the step it is spent on.
    fn code_step(
        &self,
        thread: &Thread,
        (turn, index): (usize, usize),
        clock: Option<String>,
        cx: &Context<Self>,
    ) -> Div {
        let content = &thread.turns[turn].items[index].content;
        let (Some(mut step), Content::Inspection { detail, .. } | Content::Activity { detail, .. }) =
            (content.step(), content)
        else {
            return div();
        };
        let live = thread.live() && turn + 1 == thread.turns.len();
        if step.status == StepStatus::Running && !live {
            step.status = StepStatus::Stopped;
        }
        let running = step.status == StepStatus::Running;
        let status = match step.status {
            StepStatus::Failed => Some(("Failed", DANGER)),
            StepStatus::Declined => Some(("Declined", WAITING)),
            StepStatus::Stopped => Some(("Stopped", MUTED)),
            StepStatus::Running | StepStatus::Done => None,
        };
        let title = steps::title(&step);
        let label = match status {
            Some((status, _)) => format!("{title} · {status}"),
            None => title.clone(),
        };
        let open = !detail.is_empty() && thread.folds.contains(&(turn, Fold::Step(index)));
        let tint = if running { ACCENT_HOVER } else { MUTED };
        let ink = if running { TEXT } else { TEXT_SECONDARY };
        let time = step.time.map(String::from);
        let contents = [
            div()
                .flex_none()
                .child(icon(glyph(step.kind), 14, tint))
                .into_any_element(),
            caption(title)
                .min_w_0()
                .truncate()
                .text_color(rgb(ink))
                .into_any_element(),
        ]
        .into_iter()
        .chain(status.map(|(status, color)| {
            caption(status)
                .flex_none()
                .text_color(rgb(color))
                .into_any_element()
        }))
        .chain(time.map(|time| caption(time).flex_none().into_any_element()))
        .chain(clock.map(|clock| {
            div()
                .flex_1()
                .flex()
                .justify_end()
                .child(caption(clock).flex_none())
                .into_any_element()
        }));
        let view = column().gap_1();
        if detail.is_empty() {
            // Lines up with the steps that open.
            let step = row().h(px(28.)).px_2().child(div().flex_none().w(px(12.)));
            return view.child(step.children(contents));
        }
        let diff = matches!(content, Content::Activity { diff: true, .. });
        view.child(
            fold_row(
                SharedString::from(format!("code-step-{turn}-{index}")),
                open,
                &label,
                contents,
            )
            .debug_selector(move || format!("code-step-{turn}-{index}"))
            .on_click(self.toggle(turn, Fold::Step(index), cx)),
        )
        .when(open, |view| {
            view.child(if diff {
                patch::view(detail, false)
            } else {
                code(detail)
            })
        })
    }
}

fn fold_label(text: &str) -> Div {
    caption(text.to_owned())
        .min_w_0()
        .truncate()
        .text_color(rgb(TEXT_SECONDARY))
}

pub(super) fn change_counts(added: usize, removed: usize) -> [Div; 2] {
    [
        caption(format!("+{added}"))
            .flex_none()
            .text_color(rgb(patch::ADDED)),
        caption(format!("−{removed}"))
            .flex_none()
            .text_color(rgb(patch::REMOVED)),
    ]
}

/// A full-width line that opens what is below it.
fn fold_row(
    id: impl Into<ElementId>,
    open: bool,
    label: &str,
    contents: impl IntoIterator<Item = impl IntoElement>,
) -> Button {
    toolbar_button(id)
        .w_full()
        .accessibility_label(label.to_owned())
        .aria_expanded(open)
        // A button centers what it holds, so this fills it.
        .child(
            row()
                .flex_1()
                .child(disclosure(open, 12, MUTED))
                .children(contents),
        )
}

fn web_link(url: &str) -> bool {
    url.split_once("://").is_some_and(|(scheme, rest)| {
        !rest.is_empty()
            && (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
    })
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

// Lightweight highlighting. The renderer expects UTF-8 byte ranges.
pub(super) fn highlight_code(
    text: &str,
    language: &str,
) -> Vec<(Range<usize>, gpui::HighlightStyle)> {
    const WORDS: &str = r#""(?:\\.|[^"\\\n])*"|//[^\n]*|/\*(?s:.*?)\*/|#[ \t][^\n]*|\b(?:async|await|break|case|class|const|continue|def|else|enum|export|false|fn|for|from|func|function|if|impl|import|in|let|match|mod|mut|new|null|pub|return|self|static|struct|switch|trait|true|type|use|var|while|yield)\b|\b[0-9]+(?:\.[0-9]+)?\b"#;
    // In Rust a lone quote starts a lifetime, not a string.
    static RUST: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!(r"'(?:\\[^\n']+|[^'\\\n])'|{WORDS}")).unwrap());
    static OTHER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!(r"'(?:\\.|[^'\\\n])*'|{WORDS}")).unwrap());
    let token = if matches!(language, "rust" | "rs") {
        &RUST
    } else {
        &OTHER
    };
    token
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_open_in_the_browser() {
        for url in ["https://a.dev/b?c#d", "HTTP://a.dev"] {
            assert!(web_link(url), "{url}");
        }
        for url in [
            "src/a.rs:3",
            "file:///etc/hosts",
            "javascript:alert(1)",
            "ssh://a.dev",
            "https://",
        ] {
            assert!(!web_link(url), "{url}");
        }
    }

    #[test]
    fn rust_lifetimes_are_not_strings() {
        let tokens = |text: &str, language| {
            highlight_code(text, language)
                .into_iter()
                .map(|(range, _)| text[range].to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            tokens(r"fn a<'a>(b: &'a str) { '\n' }", "rust"),
            ["fn", r"'\n'"]
        );
        assert_eq!(tokens("let a = 'one two'", "js"), ["let", "'one two'"]);
    }
}

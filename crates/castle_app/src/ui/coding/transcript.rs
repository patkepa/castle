mod list;
mod message;
mod remote;
pub(in crate::ui) use remote::RemoteHistory;

pub(super) use list::Transcript;
pub(in crate::ui) use message::Sender;
use std::{
    ops::Range,
    sync::{Arc, LazyLock},
};

use gpui::{
    AnyElement, ClipboardItem, Context, Div, ElementId, HighlightStyle, SharedString, Stateful,
    StyleRefinement, canvas, div, prelude::*, px, rgb, rgba,
};
use gpui_kit::{
    base::{TextView, TextViewStyle, text::CodeBlock},
    component::{button::Button, tooltip::Tooltip},
};

use super::{
    Activity, CastleApp, Thread, Turn, patch,
    steps::{self, Block, Fold},
    view::{TEXT_END, caption, column, row},
};
use crate::{
    theme::*,
    ui::{
        brick::{GAP, Place, WHITE, mark},
        controls::{stone_button, toolbar_button},
        icons::{glyph, icon},
        reading,
        tasks::stone::step_square,
    },
};
use castle_runtime::coding::{Content, StepKind, StepStatus};
use regex::Regex;

/// The room between one turn and the next.
const TURN_GAP: f32 = 16.;
/// How bright a step is, and one that is open or running.
const STEP: f32 = 6.;
const OPEN_STEP: f32 = 16.;

pub(in crate::ui) fn code(text: &str) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(20.))
        .font_family(CODE_FONT)
        .text_color(rgb(QUIET))
        .rounded(px(4.))
        .bg(rgb(PANEL))
        .px(px(14.))
        .py(px(10.))
        .child(text.to_owned())
}

pub(super) fn progress(text: impl Into<SharedString>) -> Div {
    working(mark(true, PROGRESS), text)
}

/// A line that says what is going on.
fn working(mark: impl IntoElement, text: impl Into<SharedString>) -> Div {
    row().h(px(26.)).gap(px(11.)).child(mark).child(
        caption(text)
            .text_size(px(UI_SIZE))
            .min_w_0()
            .truncate()
            .text_color(rgb(PROGRESS)),
    )
}

/// Part of a turn. Stones next to each other form a wall.
enum Piece {
    Stone(AnyElement),
    /// Shown across the wall, such as what a step above it printed.
    Slab(AnyElement),
    Text(AnyElement),
}

/// Adds the pieces to a turn, with its stones in walls.
fn lay(mut section: Stateful<Div>, pieces: Vec<Piece>) -> Stateful<Div> {
    let mut wall: Option<Div> = None;
    let start = || div().w_full().flex().flex_wrap().gap(px(GAP));
    for piece in pieces {
        match piece {
            Piece::Stone(stone) => wall = Some(wall.unwrap_or_else(start).child(stone)),
            Piece::Slab(slab) => {
                let slab = div().w_full().flex_none().child(slab);
                wall = Some(wall.unwrap_or_else(start).child(slab));
            }
            Piece::Text(text) => {
                section = section.children(wall.take()).child(text);
            }
        }
    }
    section.children(wall)
}

fn reveal_action(button: Button, group: impl Into<SharedString>) -> Button {
    button
        .opacity(0.)
        .group_hover(group, |style| style.opacity(1.))
        .focus_visible(|style| style.opacity(1.))
}

/// The newest turn always shows its actions.
fn turn_action(
    size: gpui::Pixels,
    id: &'static str,
    index: usize,
    glyph: &'static str,
    label: &'static str,
    quiet: bool,
) -> Button {
    toolbar_button((id, index))
        .debug_selector(move || format!("{id}-{index}"))
        .size(size)
        .p_0()
        .accessibility_label(label)
        .tooltip(label)
        .child(icon(glyph, 14, MUTED))
        .rounded(px(6.))
        .when(quiet, |button| reveal_action(button, turn_group(index)))
}

fn turn_group(index: usize) -> SharedString {
    format!("code-turn-{index}").into()
}

/// Immutable input to the same turn renderer on a local session and a paired device.
/// Only the former has a workspace, CLI key or local composer actions.
struct Chat<'a> {
    local: Option<&'a Thread>,
    turns: &'a [Turn],
    agent: &'a str,
    transcript: &'a Transcript,
    started: Option<std::time::Instant>,
    waiting: bool,
    stopping: bool,
    busy: bool,
}

impl<'a> Chat<'a> {
    fn local(t: &'a Thread) -> Self {
        Self {
            local: Some(t),
            turns: &t.turns,
            agent: t.agent.name(),
            transcript: &t.transcript,
            started: t.started,
            waiting: t.waiting(),
            stopping: t.activity == Activity::Stopping,
            busy: t.busy(),
        }
    }

    /// Whether the agent is working on the last turn now.
    fn live(&self) -> bool {
        self.started.is_some()
    }
}

impl Transcript {
    fn work_open(&self, turn: usize, range: &Range<usize>) -> bool {
        self.folds
            .iter()
            .any(|(t, fold)| matches!(fold, Fold::Work(item) if *t == turn && range.contains(item)))
    }

    fn toggle_work(&mut self, turn: usize, range: Range<usize>) {
        self.hold();
        let open = self.work_open(turn, &range);
        self.folds.retain(
            |(t, fold)| !matches!(fold, Fold::Work(item) if *t == turn && range.contains(item)),
        );
        if !open {
            self.folds.insert((turn, Fold::Work(range.start)));
        }
    }

    /// Opens whatever hides an item, such as one that a search found.
    pub(in crate::ui) fn unfold(&mut self, turn: usize, item: usize) {
        self.folds.insert((turn, Fold::Work(item)));
        self.folds.insert((turn, Fold::Step(item)));
    }
}

impl CastleApp {
    fn visible_transcript(&mut self) -> &mut Transcript {
        if self.policy().remote_agents {
            &mut self.remote_agents.history.transcript
        } else {
            &mut self.coding.current_mut().transcript
        }
    }

    /// A message on its way to the agent, where its turn will appear.
    fn pending(&self, thread: &Thread, text: &str, cx: &Context<Self>) -> Div {
        column()
            .flex_none()
            .debug_selector(|| "code-sending".into())
            .child(
                self.chat_message("code-pending", Sender::You, text, cx, |text| {
                    div().child(text)
                }),
            )
            .child(progress(if thread.held {
                format!("Connecting to {}…", thread.agent.name())
            } else {
                "Working…".into()
            }))
    }

    pub(super) fn code_sending(
        &self,
        thread: &Thread,
        text: &str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id("code-sending")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .child(div().flex_1())
            .child(self.pending(thread, text, cx).pb(px(TEXT_END)))
    }

    fn code_turn(
        &self,
        thread: &Chat<'_>,
        index: usize,
        turn: &Turn,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let last = index + 1 == thread.turns.len();
        let live = last && thread.live();
        let blocks = steps::layout(&turn.items, live, turn.stopped());
        let time = turn
            .duration_ms
            .filter(|_| !live)
            .map(|time| steps::duration((time + 500) / 1000));
        let folds = |block: &&Block| matches!(block, Block::Work(_));
        // With one fold the time belongs to it. Otherwise it's about the turn.
        let on_fold = blocks.iter().filter(folds).count() == 1;
        let mut pieces = self.code_plan(thread, index, turn, live, cx);
        for block in blocks {
            match block {
                Block::Item(i) => pieces.extend(self.code_item(thread, index, i, cx)),
                Block::Work(range) => {
                    let time = time.clone().filter(|_| on_fold);
                    pieces.extend(self.code_work(thread, index, range, time, cx));
                }
            }
        }
        if live && !thread.waiting {
            pieces.push(self.code_live(thread, index, turn, cx));
        }
        if !turn.diff.is_empty() {
            pieces.extend(self.code_turn_diff(thread, index, turn, cx));
        }
        if turn.stopped() {
            pieces.push(Piece::Text(
                caption("Stopped").pt(px(8.)).into_any_element(),
            ));
        } else if let Some(error) = &turn.error {
            pieces.push(Piece::Text(
                row()
                    .items_start()
                    .pt(px(8.))
                    .gap(px(11.))
                    .text_size(px(UI_SIZE))
                    .line_height(px(UI_LINE))
                    .text_color(rgb(QUIET))
                    .child(
                        div()
                            .flex_none()
                            .pt(px(4.))
                            .child(glyph("failed", 12., DANGER)),
                    )
                    .child(div().min_w_0().child(error.clone()))
                    .into_any_element(),
            ));
        }
        let section = column()
            .id(("code-turn", index))
            .group(turn_group(index))
            .gap(px(GAP))
            .pt(px(if index == 0 { TEXT_END } else { TURN_GAP }))
            .when(last, |section| section.pb(px(TEXT_END - 8.)))
            .when(!turn.prompt.is_empty(), |section| {
                section.child(self.chat_message(
                    format!("code-prompt-{index}"),
                    Sender::You,
                    &turn.prompt,
                    cx,
                    |text| div().child(text),
                ))
            });
        let section = lay(section, pieces);
        if live {
            return section;
        }
        let time = time.filter(|_| !on_fold);
        section.child(self.code_turn_actions(thread, index, turn, time, last, cx))
    }

    /// A stone for a step or a group of them. It shares its row with others.
    /// With `open` it is a button that shows more below it.
    fn code_stone(
        &self,
        id: impl Into<ElementId>,
        label: &str,
        open: Option<bool>,
        contents: impl IntoIterator<Item = AnyElement>,
        cx: &Context<Self>,
        set_up: impl FnOnce(Button) -> Button,
    ) -> Div {
        let contents = row().w_full().gap(px(9.)).children(contents);
        let base = if open == Some(true) { OPEN_STEP } else { STEP };
        let stone = self
            .brick
            .slab_of(self.brick.stone(None).base(base))
            .h(px(36.).max(self.metrics().message_action))
            .min_w_0()
            .max_w_full()
            .flex()
            .flex_grow(1.)
            .items_center();
        match open {
            Some(open) => stone.child(set_up(
                stone_button(id, cx)
                    .w_full()
                    .px(px(13.))
                    .accessibility_label(label.to_owned())
                    .aria_expanded(open)
                    .child(contents),
            )),
            None => stone.child(contents.px(px(13.))),
        }
    }

    /// Open while the agent follows it, then one stone.
    fn code_plan(
        &self,
        thread: &Chat<'_>,
        index: usize,
        turn: &Turn,
        live: bool,
        cx: &Context<Self>,
    ) -> Vec<Piece> {
        if turn.plan.is_empty() {
            return Vec::new();
        }
        let open = thread.transcript.folds.contains(&(index, Fold::Plan)) != live;
        let done = |status: &str| status == "completed";
        let count = turn.plan.iter().filter(|(_, s)| done(s)).count();
        let progress = format!("{count} of {} done", turn.plan.len());
        let squares = row().flex_none().gap(px(3.)).children(
            turn.plan
                .iter()
                .take(12)
                .map(|(_, status)| step_square(done(status), false, 1.)),
        );
        let contents = [
            verb("Plan").into_any_element(),
            number(progress.clone()).into_any_element(),
            squares.into_any_element(),
        ];
        let stone = self
            .code_stone(
                ("code-plan", index),
                &format!("Plan, {progress}"),
                Some(open),
                contents,
                cx,
                |button| {
                    button
                        .debug_selector(move || format!("code-plan-{index}"))
                        .on_click(self.toggle(index, Fold::Plan, cx))
                },
            )
            .w_full();
        let steps = open.then(|| {
            let steps = turn.plan.iter().map(|(step, status)| {
                let going = status == "inProgress";
                let ink = if done(status) {
                    MUTED
                } else if going {
                    TEXT
                } else {
                    QUIET
                };
                let square = if going {
                    mark(live, PROGRESS).into_any_element()
                } else {
                    div()
                        .size(px(11.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(step_square(done(status), false, 1.))
                        .into_any_element()
                };
                row()
                    .items_start()
                    .gap(px(11.))
                    .text_size(px(UI_SIZE))
                    .line_height(px(UI_LINE))
                    .child(div().flex_none().pt(px(5.)).child(square))
                    .child(div().min_w_0().text_color(rgb(ink)).child(step.clone()))
            });
            let steps = column().px(px(13.)).py(px(10.)).children(steps);
            Piece::Slab(steps.into_any_element())
        });
        [Piece::Stone(stone.into_any_element())]
            .into_iter()
            .chain(steps)
            .collect()
    }

    fn toggle(
        &self,
        turn: usize,
        fold: Fold,
        cx: &Context<Self>,
    ) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
        cx.listener(move |app, _, _, cx| {
            let transcript = app.visible_transcript();
            // Opening a long patch should reveal its first lines.
            transcript.hold();
            let folds = &mut transcript.folds;
            if !folds.remove(&(turn, fold)) {
                folds.insert((turn, fold));
            }
            cx.notify();
        })
    }

    fn code_item(
        &self,
        thread: &Chat<'_>,
        turn: usize,
        index: usize,
        cx: &Context<Self>,
    ) -> Vec<Piece> {
        let content = &thread.turns[turn].items[index].content;
        let (sender, text) = match content {
            Content::Message(text) | Content::Progress(text) => (Sender::Agent(thread.agent), text),
            Content::User(text) => (Sender::You, text),
            Content::Inspection { .. } | Content::Activity { .. } => {
                return self.code_step(thread, (turn, index), None, cx);
            }
        };
        if text.is_empty() {
            return Vec::new();
        }
        let message = self.chat_message(
            format!("code-message-{turn}-{index}"),
            sender,
            text,
            cx,
            |text| match content {
                Content::Message(_) => self.code_answer(thread, (turn, index), text, cx),
                Content::Progress(_) => div().text_color(rgb(QUIET)).child(text),
                _ => div().child(text),
            },
        );
        vec![Piece::Text(message.into_any_element())]
    }

    fn code_answer(
        &self,
        thread: &Chat<'_>,
        (turn, index): (usize, usize),
        text: SharedString,
        cx: &Context<Self>,
    ) -> Div {
        let view = TextView::markdown(
            SharedString::from(format!("answer-{turn}-{index}")),
            super::media_preview::answer_links(text),
        );
        div()
            .debug_selector(move || format!("code-answer-{turn}-{index}"))
            .child(self.chat_markdown(view, thread.local.map(Thread::key), None, cx))
    }

    pub(super) fn chat_markdown(
        &self,
        view: TextView,
        key: Option<super::Key>,
        directory: Option<std::path::PathBuf>,
        cx: &Context<Self>,
    ) -> TextView {
        // Resolve files and fetch media only when the user follows a link.
        let app = cx.weak_entity();
        let button_size = self.metrics().message_action;
        let style = TextViewStyle::from_theme(&gpui_kit::base::Theme::global(cx))
            .with_link(rgb(TEXT).into())
            .with_link_hover(rgb(WHITE).into())
            .with_inline_code(HighlightStyle {
                background_color: Some(rgba(reading::CODE_GROUND).into()),
                ..Default::default()
            })
            .with_inline_code_style(
                StyleRefinement::default()
                    .font_family(CODE_FONT)
                    .rounded(px(4.))
                    .px(px(5.)),
            )
            .with_code_block(
                StyleRefinement::default()
                    .text_size(px(12.))
                    .line_height(px(20.))
                    .text_color(rgb(QUIET))
                    .bg(rgb(FIELD))
                    .border_0()
                    .rounded(px(4.)),
            );
        view.shared_code_block_highlighter(HIGHLIGHTER.clone())
            .style(style)
            .selectable(true)
            .image_source(|_| "16/media".into())
            .link(move |link, _| {
                (web_link(&link.url) || (key.is_some() && file_link(&link.url).is_some()))
                    .then(|| link.clone())
            })
            // The text of a link can say anything, so show where it goes.
            .link_tooltip(|url, window, cx| Tooltip::new(url.clone()).build(window, cx))
            .on_link_click(move |url, _, window, cx| {
                let _ = app.update(cx, |app, cx| {
                    let Some(key) = key else {
                        if web_link(url) {
                            cx.open_url(url);
                        }
                        return;
                    };
                    if app
                        .coding
                        .threads
                        .get(app.coding.selected)
                        .is_some_and(|t| t.key() == key)
                    {
                        if web_link(url) {
                            app.open_chat_url(url, window, cx);
                        } else if let Some((path, line, suffix)) = file_link(url) {
                            let path = match &directory {
                                Some(dir) => dir.join(path).to_string_lossy().into_owned(),
                                None => path,
                            };
                            app.open_chat_file(path, line, suffix, window, cx);
                        }
                    }
                });
            })
            .code_block_actions(move |block, _, _| {
                let code = block.code();
                toolbar_button("copy-block")
                    .size(button_size)
                    .p_0()
                    .accessibility_label("Copy code")
                    .tooltip("Copy code")
                    .child(icon("duplicate", 14, MUTED))
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()));
                    })
            })
    }

    /// Finished work behind one stone, such as "Edited 3 files, ran 2 commands".
    fn code_work(
        &self,
        thread: &Chat<'_>,
        turn: usize,
        range: Range<usize>,
        time: Option<String>,
        cx: &Context<Self>,
    ) -> Vec<Piece> {
        let open = thread.transcript.work_open(turn, &range);
        let (text, problems) = steps::summary(&thread.turns[turn].items[range.clone()]);
        let start = range.start;
        let label = [text.as_str(), &problems]
            .into_iter()
            .chain(time.as_deref())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let contents = [verb(text).into_any_element()]
            .into_iter()
            .chain((!problems.is_empty()).then(|| {
                verb(problems.clone())
                    .flex_none()
                    .text_color(rgb(DANGER))
                    .into_any_element()
            }))
            .chain(time.map(|time| number(time).into_any_element()));
        let items = range.clone();
        let toggle = cx.listener(move |app: &mut Self, _: &gpui::ClickEvent, _, cx| {
            app.visible_transcript().toggle_work(turn, range.clone());
            cx.notify();
        });
        let stone = self
            .code_stone(
                SharedString::from(format!("code-work-{turn}-{start}")),
                &label,
                Some(open),
                contents,
                cx,
                |button| {
                    button
                        .debug_selector(move || format!("code-work-{turn}-{start}"))
                        .on_click(toggle)
                },
            )
            .w_full();
        let mut pieces = vec![Piece::Stone(stone.into_any_element())];
        if open {
            for i in items {
                pieces.extend(self.code_item(thread, turn, i, cx));
            }
        }
        pieces
    }

    /// What the agent is doing now and for how long. The white is there while
    /// nobody writes.
    fn code_live(&self, thread: &Chat<'_>, index: usize, turn: &Turn, cx: &Context<Self>) -> Piece {
        let elapsed = thread.started.map_or(0, |start| start.elapsed().as_secs());
        let time = steps::duration(elapsed);
        let view = div().debug_selector(|| "code-working".into());
        let running: Vec<_> = (0..turn.items.len())
            .filter(|&i| steps::running(&turn.items[i]))
            .collect();
        let stopping = thread.stopping;
        if !stopping && !running.is_empty() {
            let stones = running.into_iter().enumerate().flat_map(|(row, i)| {
                let time = (row == 0).then(|| time.clone());
                self.code_step(thread, (index, i), time, cx)
            });
            let stones = stones.map(|piece| match piece {
                Piece::Stone(stone) => stone,
                Piece::Slab(view) | Piece::Text(view) => {
                    div().w_full().child(view).into_any_element()
                }
            });
            let wall = view
                .w_full()
                .flex()
                .flex_wrap()
                .gap(px(GAP))
                .children(stones);
            return Piece::Slab(wall.into_any_element());
        }
        let plan = turn.plan.iter().find(|(_, status)| status == "inProgress");
        let text = match plan {
            _ if stopping => "Stopping…".to_owned(),
            Some((step, _)) => step.clone(),
            None => "Working…".to_owned(),
        };
        let line = working(self.code_at_work(), text).child(number(time).ml_0().pl_0());
        Piece::Text(view.pt(px(8.)).child(line).into_any_element())
    }

    /// The mark of what an agent is doing. It asks for the white.
    fn code_at_work(&self) -> Div {
        let on_white = self.brick.is_on(&Place::Work);
        let brick = self.brick.clone();
        let ask = canvas(
            move |bounds, window, _| brick.offer(Place::Work, bounds, window),
            |_, _, _, _| (),
        );
        div()
            .relative()
            .flex_none()
            .child(ask.absolute().inset_0())
            .child(mark(true, if on_white { WHITE } else { PROGRESS }))
    }

    fn code_turn_diff(
        &self,
        thread: &Chat<'_>,
        index: usize,
        turn: &Turn,
        cx: &Context<Self>,
    ) -> Vec<Piece> {
        let open = thread.transcript.folds.contains(&(index, Fold::Diff));
        let stats = thread.transcript.stats(index, &turn.diff);
        let name = match stats.files.as_slice() {
            [] => verb("Changes"),
            [file] => object(file.clone()),
            files => verb(format!("{} files changed", files.len())),
        };
        let label = match stats.files.as_slice() {
            [] => "Changes".to_owned(),
            [file] => file.clone(),
            files => format!("{} files changed", files.len()),
        };
        let counts = in_words(stats.added, stats.removed);
        let stone = self
            .code_stone(
                ("code-diff", index),
                &format!("{label}, {counts}"),
                Some(open),
                [
                    name.into_any_element(),
                    number(counts.clone()).into_any_element(),
                ],
                cx,
                |button| {
                    button
                        .debug_selector(move || format!("code-diff-{index}"))
                        .on_click(self.toggle(index, Fold::Diff, cx))
                },
            )
            .w_full();
        let patch = open
            .then(|| Piece::Slab(patch::view("turn-patch", &turn.diff, false).into_any_element()));
        [Piece::Stone(stone.into_any_element())]
            .into_iter()
            .chain(patch)
            .collect()
    }

    fn code_turn_actions(
        &self,
        thread: &Chat<'_>,
        index: usize,
        turn: &Turn,
        time: Option<String>,
        last: bool,
        cx: &Context<Self>,
    ) -> Div {
        let quiet = !last && self.policy().hover_actions;
        let busy = thread.busy;
        let mut actions = row().gap(px(2.)).flex_wrap().pl(px(9.)).pr(px(13.));
        let answer = turn
            .items
            .iter()
            .rev()
            .find_map(|item| match &item.content {
                Content::Message(text) if !text.is_empty() => Some(text),
                _ => None,
            });
        if !busy && thread.local.is_some_and(|t| t.id.is_some()) {
            actions = actions.child(
                turn_action(
                    self.metrics().message_action,
                    "code-edit",
                    index,
                    "edit",
                    "Edit in fork",
                    quiet,
                )
                .on_click(
                    cx.listener(move |app, _, window, cx| app.fork_code(Some(index), window, cx)),
                ),
            );
        }
        if let Some(answer) = answer.filter(|_| !busy) {
            let note = SharedString::from(answer.clone());
            let task = note.clone();
            actions = actions
                .child(
                    turn_action(
                        self.metrics().message_action,
                        "code-note",
                        index,
                        "document",
                        "Save as note",
                        quiet,
                    )
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.save_code_note(note.to_string(), window, cx)
                    })),
                )
                .child(
                    turn_action(
                        self.metrics().message_action,
                        "code-task",
                        index,
                        "tick-circle",
                        "New task",
                        quiet,
                    )
                    .on_click(
                        cx.listener(move |app, _, window, cx| {
                            app.task_from_code(&task, window, cx)
                        }),
                    ),
                );
        }
        if turn.error.is_some()
            && !busy
            && !turn.prompt.is_empty()
            && let Some(draft) = thread
                .local
                .map(|t| &t.draft)
                .or_else(|| self.remote_agents.message_draft())
            && draft.read(cx).value().is_empty()
        {
            let prompt = turn.prompt.clone();
            let draft = draft.clone();
            actions = actions.child(
                toolbar_button(("code-restore", index))
                    .h(self.metrics().message_action)
                    .label("Restore prompt")
                    .on_click(cx.listener(move |_, _, window, cx| {
                        use gpui::Focusable;
                        if !draft.read(cx).value().is_empty() {
                            return;
                        }
                        draft.update(cx, |draft, cx| {
                            draft.set_value(prompt.clone(), window, cx);
                            draft.set_selected_range(prompt.len()..prompt.len(), cx);
                        });
                        window.focus(&draft.focus_handle(cx), cx);
                    })),
            );
        }
        actions.children(time.map(number))
    }

    /// One step. `clock` is the running turn's time, on the step it is spent on.
    fn code_step(
        &self,
        thread: &Chat<'_>,
        (turn, index): (usize, usize),
        clock: Option<String>,
        cx: &Context<Self>,
    ) -> Vec<Piece> {
        let content = &thread.turns[turn].items[index].content;
        let (Some(mut step), Content::Inspection { detail, .. } | Content::Activity { detail, .. }) =
            (content.step(), content)
        else {
            return Vec::new();
        };
        let live = thread.live() && turn + 1 == thread.turns.len();
        if step.status == StepStatus::Running && !live {
            step.status = StepStatus::Stopped;
        }
        let running = step.status == StepStatus::Running;
        let status = match step.status {
            StepStatus::Declined => Some(("Declined", WAITING)),
            StepStatus::Stopped => Some(("Stopped", MUTED)),
            StepStatus::Running | StepStatus::Done | StepStatus::Failed => None,
        };
        let title = steps::title(&step);
        let label = match status {
            Some((status, _)) => format!("{title} · {status}"),
            None => title,
        };
        let (what, on) = steps::parts(&step);
        let is_code = !matches!(step.kind, StepKind::Web | StepKind::Agent);
        let diff = matches!(content, Content::Activity { diff: true, .. });
        let changed = (diff && !detail.is_empty()).then(|| {
            let (added, removed) = thread.transcript.step_stats((turn, index), detail);
            in_words(added, removed)
        });
        let time = step.time.map(steps::step_time);
        // Only one thing at the end, so that it can be read at a glance.
        let end = clock.clone().or(changed).or(time);
        let contents = [(!what.is_empty()).then(|| {
            verb(what)
                .flex_none()
                .when(running, |word| word.text_color(rgb(PROGRESS)))
        })]
        .into_iter()
        .flatten()
        .chain([if is_code {
            object(on).text_color(rgb(QUIET))
        } else {
            verb(on)
        }])
        .chain(status.map(|(status, color)| {
            verb(status)
                .flex_none()
                .ml_auto()
                .pl(px(5.))
                .text_color(rgb(color))
        }))
        .chain(end.map(|end| number(end).when(status.is_some(), |end| end.ml_0().pl_0())))
        .map(IntoElement::into_any_element)
        .chain(running.then(|| {
            if clock.is_some() {
                self.code_at_work().into_any_element()
            } else {
                mark(true, PROGRESS).into_any_element()
            }
        }));
        let open =
            !detail.is_empty() && thread.transcript.folds.contains(&(turn, Fold::Step(index)));
        let stone = self.code_stone(
            SharedString::from(format!("code-step-{turn}-{index}")),
            &label,
            (!detail.is_empty()).then_some(open),
            contents,
            cx,
            |button| {
                button
                    .debug_selector(move || format!("code-step-{turn}-{index}"))
                    .on_click(self.toggle(turn, Fold::Step(index), cx))
            },
        );
        let detail = open.then(|| {
            Piece::Slab(if diff {
                patch::view(("step-patch", index), detail, false).into_any_element()
            } else {
                code(detail).into_any_element()
            })
        });
        [Piece::Stone(stone.into_any_element())]
            .into_iter()
            .chain(detail)
            .collect()
    }
}

/// What was done, on a stone.
fn verb(text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .truncate()
        .text_size(px(UI_SIZE))
        .line_height(px(UI_LINE))
        .text_color(rgb(QUIET))
        .child(text.into())
}

/// The file or command it was done with.
fn object(text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .truncate()
        .font_family(CODE_FONT)
        .text_size(px(12.))
        .line_height(px(UI_LINE))
        .text_color(rgb(TEXT))
        .child(text.into())
}

/// A quiet detail at the end of a stone.
fn number(text: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .ml_auto()
        .pl(px(5.))
        .figures()
        .text_size(px(UI_SIZE))
        .line_height(px(UI_LINE))
        .text_color(rgb(MUTED))
        .child(text.into())
}

/// How many lines an edit added and removed.
pub(super) fn in_words(added: usize, removed: usize) -> String {
    match (added, removed) {
        (0, 0) => "No lines changed".into(),
        (added, 0) => format!("{added} added"),
        (0, removed) => format!("{removed} removed"),
        _ => format!("{added} added, {removed} removed"),
    }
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

fn web_link(url: &str) -> bool {
    url.split_once("://").is_some_and(|(scheme, rest)| {
        !rest.is_empty()
            && (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
    })
}

fn file_link(url: &str) -> Option<(String, Option<usize>, &str)> {
    let url = match url.strip_prefix("file://") {
        Some(path) if path.starts_with('/') => path,
        Some(path) => path
            .strip_prefix("localhost")
            .filter(|p| p.starts_with('/'))?,
        None => url,
    };
    if url.starts_with("//") {
        return None;
    }
    // Keep a page's query and anchor out of its filename. A literal '?' or '#'
    // in the name can still be percent-encoded.
    let (name, suffix) = url.split_at(url.find(['?', '#']).unwrap_or(url.len()));
    if !suffix.is_empty() && !name.contains(':') {
        let path = percent_encoding::percent_decode_str(name)
            .decode_utf8()
            .ok()?;
        if super::media_preview::is_html(std::path::Path::new(path.as_ref())) {
            return Some((path.into_owned(), None, suffix));
        }
    }
    if url.contains("://") || url.contains('?') {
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
    Some((path, line, ""))
}

// TextView keeps a code block's highlights as long as it gets the same Arc.
type Highlighter = dyn Fn(&CodeBlock) -> Vec<(Range<usize>, gpui::HighlightStyle)> + Send + Sync;
static HIGHLIGHTER: LazyLock<Arc<Highlighter>> = LazyLock::new(|| {
    Arc::new(|block| highlight_code(&block.code(), &block.lang().unwrap_or_default()))
});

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
                b'/' | b'#' => STILL,
                b'"' | b'\'' => 0xd0d0d0,
                b'0'..=b'9' => 0xd0d0d0,
                _ => TEXT,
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
    fn local_pages_keep_their_anchors_and_source_files_keep_their_line_numbers() {
        assert_eq!(
            file_link("file:///work/Last%20run.HTM?v=2#details"),
            Some(("/work/Last run.HTM".into(), None, "?v=2#details"))
        );
        assert_eq!(
            file_link("target/a%23b.html#one"),
            Some(("target/a#b.html".into(), None, "#one"))
        );
        for href in ["src/lib.rs#L12-L20", "src/lib.rs:12"] {
            assert_eq!(file_link(href), Some(("src/lib.rs".into(), Some(12), "")));
        }
        for href in [
            "file://other/work/demo.html",
            "https://host/demo.html",
            "//other/page.html",
            "javascript:alert(1)",
        ] {
            assert!(file_link(href).is_none());
        }
    }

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

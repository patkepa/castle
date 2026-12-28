//! Find searches the words on the page, including labels that take up only
//! one character in the document. The results never enter the undo history.

use std::{collections::HashMap, ops::Range};

use castle_runtime::{ATOM, Atom, BlockId, EditorState, Position, Selection};
use gpui::{
    Context, Div, Entity, Focusable, Hsla, Subscription, Window, div, prelude::*, rgb, rgba,
};
use gpui_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
    input::{self, Input, InputEvent, InputState},
};
use regex::RegexBuilder;

use super::{
    FormFactor, Host, NoteEditor,
    blocks::{Cell, leaf_key},
};
use crate::{
    theme::*,
    ui::{actions::Cancel, icons::icon},
};

#[derive(Default)]
pub(super) struct Find {
    input: Option<(Entity<InputState>, Subscription)>,
    query: String,
    // Keep block indices for the visible slice. Looking up the block ID
    // of every match at paint time would scan a long note repeatedly.
    matches: Vec<(usize, Selection)>,
    current: usize,
}

impl Find {
    pub(super) fn is_current(&self, selection: Selection) -> bool {
        self.matches
            .get(self.current)
            .is_some_and(|(_, hit)| *hit == selection)
    }

    /// Where the current match is in this block. Its letters are black.
    pub(super) fn current_in(&self, block: BlockId) -> Option<(Cell, Range<usize>)> {
        let (_, hit) = self.matches.get(self.current)?;
        let at = hit.anchor;
        (at.block == block).then_some((at.cell, at.offset..hit.head.offset))
    }

    pub(super) fn open(&self) -> bool {
        self.input.is_some()
    }

    pub(super) fn refresh(&mut self, state: &EditorState, host: &Host) {
        self.matches.clear();
        self.current = 0;
        if self.query.is_empty() || !self.open() {
            return;
        }
        self.scan(state, host, false);
    }

    /// Use the same mapping from rendered labels to document positions as
    /// Find. Opening a result never changes the selection or the undo stack.
    pub(super) fn first_hit(query: &str, state: &EditorState, host: &Host) -> Option<Position> {
        let mut find = Self {
            query: query.to_owned(),
            ..Self::default()
        };
        find.scan(state, host, true);
        find.matches.first().map(|(_, hit)| hit.anchor)
    }

    fn scan(&mut self, state: &EditorState, host: &Host, first_only: bool) {
        let Ok(pattern) = RegexBuilder::new(&regex::escape(&self.query))
            .case_insensitive(true)
            .build()
        else {
            return;
        };
        for (index, block) in state.document().blocks().iter().enumerate() {
            for (cell, text) in block.leaves() {
                if first_only && !self.matches.is_empty() {
                    return;
                }
                let position = |offset| Position {
                    block: block.id(),
                    cell,
                    offset,
                };
                let mut record = |start, end| {
                    let selection = Selection {
                        anchor: position(start),
                        head: position(end),
                    };
                    if self.matches.last() != Some(&(index, selection)) {
                        self.matches.push((index, selection));
                    }
                };
                let Some(styled) = block.text_at(cell).filter(|text| !text.atoms.is_empty()) else {
                    for hit in pattern.find_iter(text) {
                        record(hit.start(), hit.end());
                    }
                    continue;
                };
                // A match anywhere within a label selects the whole object.
                let mut visible = String::new();
                let mut objects = Vec::new();
                let mut from = 0;
                for ((offset, token), atom) in text.match_indices(ATOM).zip(&styled.atoms) {
                    visible.push_str(&text[from..offset]);
                    let start = visible.len();
                    match atom {
                        Atom::Math { latex, .. } => visible.push_str(latex),
                        Atom::Image { alt, .. } if !alt.is_empty() => visible.push_str(alt),
                        Atom::NoteLink {
                            target,
                            label,
                            embed,
                        } => visible.push_str(&host.label(target, label.as_deref(), *embed)),
                        _ => visible.push(ATOM),
                    }
                    from = offset + token.len();
                    objects.push((start..visible.len(), offset..from));
                }
                visible.push_str(&text[from..]);
                let offset = |index: usize, end: bool| {
                    let n = objects.partition_point(|(shown, _)| shown.end <= index);
                    if let Some((shown, actual)) = objects.get(n)
                        && index > shown.start
                    {
                        return if end { actual.end } else { actual.start };
                    }
                    n.checked_sub(1).map_or(index, |prev| {
                        objects[prev].1.end + (index - objects[prev].0.end)
                    })
                };
                for hit in pattern.find_iter(&visible) {
                    record(offset(hit.start(), false), offset(hit.end(), true));
                }
            }
        }
        let before = state.range().0;
        let key = (
            state.document().index_of(before.block).unwrap_or_default(),
            before.cell,
            before.offset,
        );
        let index = self
            .matches
            .partition_point(|(row, item)| (*row, item.anchor.cell, item.anchor.offset) < key);
        if index < self.matches.len() {
            self.current = index;
        }
    }

    /// `current` is the color behind the match that is selected.
    pub(super) fn highlight(
        &self,
        visible: Range<usize>,
        current: Hsla,
        ranges: &mut HashMap<u64, Vec<(Range<usize>, Hsla)>>,
    ) {
        let start = self
            .matches
            .partition_point(|(row, _)| *row < visible.start);
        for (index, (_, hit)) in self
            .matches
            .iter()
            .enumerate()
            .skip(start)
            .take_while(|(_, (row, _))| *row < visible.end)
        {
            let at = hit.anchor;
            let color = if index == self.current {
                current
            } else {
                rgba(0xffffff30).into()
            };
            ranges
                .entry(leaf_key(at.block, at.cell))
                .or_default()
                .push((at.offset..hit.head.offset, color));
        }
    }
}

impl NoteEditor {
    pub(super) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.hover = Default::default();
        self.stop_composing();
        let (start, end) = self.state.range();
        let selected = (self.focus.is_focused(window)
            && start.block == end.block
            && start.cell == end.cell
            && end.offset > start.offset)
            .then(|| &self.state.text_of(start)[start.offset..end.offset])
            .filter(|text| !text.contains([ATOM, '\n']));
        if let Some(text) = selected {
            self.find.query = text.to_owned();
        }
        let query = self.find.query.clone();
        let (input, _) = self.find.input.get_or_insert_with(|| {
            let field = cx.new(|cx| InputState::new(window, cx).placeholder("Find in note"));
            let subscription =
                cx.subscribe_in(
                    &field,
                    window,
                    |view, input, event, window, cx| match event {
                        InputEvent::Change if !input.read(cx).is_composing() => {
                            view.find.query = input.read(cx).value().to_string();
                            view.find.refresh(&view.state, &view.host);
                            view.step_find(0, window, cx);
                        }
                        InputEvent::PressEnter { shift, .. } => {
                            view.step_find(if *shift { -1 } else { 1 }, window, cx)
                        }
                        _ => {}
                    },
                );
            (field, subscription)
        });
        input.update(cx, |field, cx| {
            field.set_value(query.clone(), window, cx);
            field.set_selected_range(0..query.len(), cx);
            window.focus(&field.focus_handle(cx), cx);
        });
        self.find.refresh(&self.state, &self.host);
        self.step_find(0, window, cx);
    }

    pub(super) fn step_find(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.find.open() {
            if self.find.query.is_empty() {
                cx.propagate();
                return;
            }
            self.open_find(window, cx);
        }
        let count = self.find.matches.len();
        if count > 0 {
            self.find.current =
                (self.find.current as isize + step).rem_euclid(count as isize) as usize;
            self.state.select(self.find.matches[self.find.current].1);
            self.goal_x = None;
            self.upstream = true;
            self.moved(cx);
        }
        cx.notify();
    }

    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find.input = None;
        self.find.matches.clear();
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn find_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (input, _) = self.find.input.as_ref()?;
        let summary = if self.find.query.is_empty() {
            String::new()
        } else if self.find.matches.is_empty() {
            "No matches".to_owned()
        } else {
            format!("{} of {}", self.find.current + 1, self.find.matches.len())
        };
        let buttons = [
            ("note-prev", "chevron-left", "Previous match", -1),
            ("note-next", "chevron-right", "Next match", 1),
            ("note-close", "cross", "Close find", 0),
        ]
        .map(|(id, name, label, step)| {
            Button::new(id)
                .ghost()
                .small()
                .compact()
                .tab_stop(true)
                .accessibility_label(label)
                .tooltip(label)
                .child(icon(name, 14, MUTED))
                .on_click(cx.listener(move |view, _, window, cx| {
                    if step == 0 {
                        return view.close_find(window, cx);
                    }
                    view.step_find(step, window, cx);
                    if let Some((field, _)) = &view.find.input {
                        window.focus(&field.focus_handle(cx), cx);
                    }
                }))
        });
        Some(
            div()
                .debug_selector(|| "note-find".into())
                .key_context("CastleNoteHeader")
                .flex_none()
                .flex()
                .justify_end()
                .items_center()
                .gap_1()
                .py_1()
                .px(if self.field.is_some() {
                    gpui::rems(0.25)
                } else {
                    FormFactor::current().metrics().editor_bar_inset_x
                })
                .bg(rgb(PANEL))
                .border_b_1()
                .border_color(rgb(LINE))
                .on_action(|_: &input::Enter, _, _| {})
                .capture_action(cx.listener(|view, _: &input::Escape, window, cx| {
                    cx.stop_propagation();
                    view.close_find(window, cx);
                }))
                .capture_action(cx.listener(|view, _: &input::Search, window, cx| {
                    cx.stop_propagation();
                    view.open_find(window, cx);
                }))
                .on_action(cx.listener(|view, _: &Cancel, window, cx| view.close_find(window, cx)))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .max_w(gpui::px(320.))
                        .child(Input::new(input).small().aria_label("Find in note")),
                )
                .child(div().text_xs().text_color(rgb(MUTED)).child(summary))
                .children(buttons),
        )
    }
}

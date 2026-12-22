use std::collections::HashSet;

use castle_runtime::{CatalogNote, is_library_section};
use gpui::{Context, Div, SharedString, Stateful, Window, div, prelude::*, px, rgb};

use super::{CastleApp, icons::icon};
use crate::{route::Route, theme::*};

const HISTORY_LIMIT: usize = 24;
const HISTORY_MENU_LIMIT: usize = 8;

#[derive(Default)]
pub(super) struct NoteHistory {
    entries: Vec<String>,
}

impl NoteHistory {
    pub(super) fn record(&mut self, note_id: &str) {
        if self.entries.last().is_some_and(|last| last == note_id) {
            return;
        }
        self.entries.push(note_id.to_owned());
        if self.entries.len() > HISTORY_LIMIT {
            self.entries.remove(0);
        }
    }

    fn previous(&self) -> impl Iterator<Item = (usize, &str)> {
        let mut seen = HashSet::new();
        self.entries
            .iter()
            .enumerate()
            .rev()
            .skip(1)
            .filter(move |(_, note_id)| seen.insert(note_id.as_str()))
            .take(HISTORY_MENU_LIMIT)
            .map(|(index, note_id)| (index, note_id.as_str()))
    }
}

impl CastleApp {
    pub(super) fn render_note_navigation(&self, cx: &mut Context<Self>) -> Div {
        let (previous, next) = match (&self.route, self.library_state.snapshot()) {
            (Route::Note(note_id), Some(library)) => library.adjacent_notes(note_id),
            _ => (None, None),
        };
        let editing = self.editor.is_some();
        let latest_jump = self.previous_note_jumps().next().map(|(index, _)| index);
        let back_target = latest_jump.filter(|_| !editing);
        let mut back = nav_button(
            "note-back",
            icon(
                "arrow-left",
                16,
                if back_target.is_some() {
                    TEXT_SECONDARY
                } else {
                    MUTED
                },
            ),
            back_target.is_some(),
        );
        if let Some(index) = back_target {
            back = back.on_click(cx.listener(move |this, _, window, cx| {
                this.jump_to_note(index, window, cx);
            }));
        }
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(back)
            .child(
                nav_button("note-history", "History", !editing && latest_jump.is_some()).when(
                    !editing && latest_jump.is_some(),
                    |button| {
                        button.on_click(cx.listener(|this, _, _, cx| {
                            this.note_history_open = !this.note_history_open;
                            cx.notify();
                        }))
                    },
                ),
            )
            .child(self.adjacent_note_button("previous-note", previous, true, cx))
            .child(self.adjacent_note_button("next-note", next, false, cx))
    }

    pub(super) fn render_note_history(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .bg(rgb(NAV))
            .border_b_1()
            .border_color(rgb(LINE))
            .p_3()
            .children(self.previous_note_jumps().map(|(index, note)| {
                nav_button(
                    SharedString::from(format!("note-jump-{index}")),
                    SharedString::from(note.title.clone()),
                    true,
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child(note.section_label.clone()),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.jump_to_note(index, window, cx);
                }))
            }))
    }

    fn previous_note_jumps(&self) -> impl Iterator<Item = (usize, &CatalogNote)> {
        self.note_history.previous().filter_map(|(index, note_id)| {
            let note = super::notes::reader_note(self.library_state.snapshot()?, note_id)?;
            is_library_section(&note.section).then_some((index, note))
        })
    }

    fn adjacent_note_button(
        &self,
        id: &'static str,
        note: Option<&CatalogNote>,
        previous: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let destination = note
            .filter(|_| self.editor.is_none())
            .map(|note| Route::Note(note.id.clone()));
        let color = if destination.is_some() {
            TEXT_SECONDARY
        } else {
            MUTED
        };
        let button = nav_button(
            id,
            if previous { "Previous" } else { "Next" },
            destination.is_some(),
        )
        .when(previous, |button| button.flex_row_reverse())
        .child(icon(
            if previous {
                "chevron-left"
            } else {
                "chevron-right"
            },
            16,
            color,
        ));
        match destination {
            Some(route) => button.on_click(cx.listener(move |this, _, _, cx| {
                this.navigate(route.clone(), cx);
            })),
            None => button,
        }
    }

    fn jump_to_note(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(note_id) = self.note_history.entries.get(index).cloned() else {
            return;
        };
        if self.editor.is_some() {
            return;
        }
        self.note_history.entries.truncate(index + 1);
        self.note_history_open = false;
        self.navigate(Route::Note(note_id), cx);
        self.focus_shell(window, cx);
        cx.notify();
    }
}

fn nav_button(
    id: impl Into<gpui::ElementId>,
    label: impl gpui::IntoElement,
    enabled: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .min_h(px(28.0))
        .px_2()
        .flex()
        .items_center()
        .gap_2()
        .rounded_sm()
        .text_sm()
        .text_color(rgb(if enabled { TEXT_SECONDARY } else { MUTED }))
        .when(enabled, |button| {
            button
                .tab_index(0)
                .cursor_pointer()
                .hover(|style| style.bg(rgb(HOVER)))
                .focus(|style| style.bg(rgb(HOVER)))
        })
        .child(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_recent_unique_note_jumps_with_stable_indices() {
        let mut history = NoteHistory::default();
        for id in ["a", "a", "b", "c", "a", "d"] {
            history.record(id);
        }
        assert_eq!(
            history.previous().collect::<Vec<_>>(),
            vec![(3, "a"), (2, "c"), (1, "b")]
        );
        for index in 0..30 {
            history.record(&index.to_string());
        }
        assert_eq!(history.entries.len(), HISTORY_LIMIT);
        assert_eq!(history.previous().count(), HISTORY_MENU_LIMIT);
    }
}

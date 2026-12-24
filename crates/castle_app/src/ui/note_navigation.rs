use std::collections::HashSet;

use castle_runtime::{CatalogNote, is_library_section};
use gpui::{Context, Div, SharedString, Window, div, prelude::*, rgb};

use gpui_kit::component::button::Button;

use super::{
    CastleApp,
    controls::{icon_button, toolbar_button},
};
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

    pub(super) fn recent(&self) -> impl Iterator<Item = &str> {
        let mut seen = HashSet::new();
        self.entries
            .iter()
            .rev()
            .map(String::as_str)
            .filter(move |id| seen.insert(*id))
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
        let history = self.previous_note_jumps().next().is_some();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .when(history, |row| {
                row.child(
                    icon_button(
                        "note-history",
                        "time",
                        "Note history",
                        self.note_history_open,
                    )
                    .aria_expanded(self.note_history_open)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.note_history_open = !this.note_history_open;
                        cx.notify();
                    })),
                )
            })
            .when_some(previous, |row, note| {
                row.child(self.adjacent_note_button("previous-note", note, true, cx))
            })
            .when_some(next, |row, note| {
                row.child(self.adjacent_note_button("next-note", note, false, cx))
            })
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
                toolbar_button(SharedString::from(format!("note-jump-{index}")))
                    .label(note.title.clone())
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
        note: &CatalogNote,
        previous: bool,
        cx: &mut Context<Self>,
    ) -> Button {
        let route = Route::Note(note.id.clone());
        let (name, label) = if previous {
            ("chevron-left", "Previous note")
        } else {
            ("chevron-right", "Next note")
        };
        icon_button(id, name, label, false)
            .tooltip(format!("{label} · {}", note.title))
            .on_click(cx.listener(move |this, _, _, cx| this.navigate(route.clone(), cx)))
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

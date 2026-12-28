//! What is beside a note: its headings, the notes it links to and the ones
//! that link to it.

use castle_runtime::{AppSnapshot, CatalogNote, NoteContent};
use gpui::{Context, Div, SharedString, div, prelude::*, px, rgb};

use crate::{
    route::Route,
    theme::*,
    ui::{
        CastleApp,
        controls::stone_button,
        icons,
        panel::{PANEL_INSET, section_heading},
        preview::plain_preview,
        tasks::readable_status,
    },
};

/// How wide the panel beside a note is.
pub(super) const WIDTH: f32 = 264.;
/// How far a heading is indented for each level below the first.
const LEVEL_INDENT: usize = 12;

/// What kind of thing a note stands for: the state of a task, or its folder.
fn kind(library: &AppSnapshot, note: &CatalogNote) -> SharedString {
    let task = library.tasks.iter().find(|task| task.note_id == note.id);
    match task {
        Some(task) => readable_status(task.status).into(),
        None => note.section_label.clone().into(),
    }
}

impl CastleApp {
    /// The panel beside a note, unless it has nothing to show.
    pub(super) fn note_panel(
        &self,
        library: &AppSnapshot,
        note_id: &str,
        content: &NoteContent,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let headings = self.note_headings(note_id, content, cx);
        let links = self.note_links(library, content, cx);
        let backlinks = self.note_backlinks(library, content, cx);
        let parts = [headings, links, backlinks];
        if parts.iter().all(Option::is_none) {
            return None;
        }
        let list = div()
            .id("editor-outline")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(PANEL_INSET))
            .pt(px(8.))
            .pb(px(PANEL_INSET))
            .children(parts.into_iter().flatten());
        Some(
            self.side_panel()
                .debug_selector(|| "note-outline".into())
                .flex_none()
                .w(px(WIDTH))
                .child(list),
        )
    }

    fn note_headings(
        &self,
        note_id: &str,
        content: &NoteContent,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if content.headings.len() < 2 {
            return None;
        }
        let here = self.open_note_heading(cx);
        let top = content.headings.iter().map(|heading| heading.depth).min()?;
        let mut list = div().child(section_heading("On this page"));
        for (index, heading) in content.headings.iter().enumerate() {
            let route = Route::Note(note_id.to_owned());
            let anchor = heading.id.clone();
            let color = if here == Some(index) { TEXT } else { MUTED };
            list = list.child(
                self.detail_row(format!("outline-{}", heading.id))
                    .tab_index(0)
                    .cursor_pointer()
                    .text_color(rgb(color))
                    .focus_visible(|row| row.bg(rgb(RAISED)).text_color(rgb(TEXT)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.follow_reader_route(route.clone(), Some(anchor.clone()), window, cx);
                    }))
                    .child(
                        div()
                            .min_w_0()
                            .pl(px(((heading.depth - top) * LEVEL_INDENT) as f32))
                            .line_clamp(2)
                            .text_ellipsis()
                            .child(heading.label.clone()),
                    ),
            );
        }
        Some(list)
    }

    fn note_links(
        &self,
        library: &AppSnapshot,
        content: &NoteContent,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let notes = content.outgoing_note_ids.iter();
        let notes = notes.filter_map(|id| library.note_by_id(id));
        let mut rows = notes
            .map(|note| self.note_row_beside("links-to", library, note, cx))
            .peekable();
        rows.peek()?;
        Some(div().child(section_heading("Links to")).children(rows))
    }

    /// The notes that link to this one. Each can show where it does.
    pub(in crate::ui) fn note_backlinks(
        &self,
        library: &AppSnapshot,
        content: &NoteContent,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let mut list = div().child(section_heading("Linked from"));
        let mut shown = 0;
        for backlink in &content.backlinks {
            let Some(note) = library.note_by_id(&backlink.source_note_id) else {
                continue;
            };
            shown += 1;
            let expanded = self.expanded_backlink.as_ref() == Some(&note.id);
            let mut row = self
                .note_row_beside("backlink", library, note, cx)
                .relative();
            if !backlink.occurrences.is_empty() {
                row = row.child(self.mentions_button(note, expanded, cx));
            }
            list = list.child(row);
            if !expanded {
                continue;
            }
            for (index, occurrence) in backlink.occurrences.iter().enumerate() {
                let excerpt = plain_preview(&occurrence.context);
                let excerpt = if excerpt.is_empty() {
                    format!("Mention {}", index + 1)
                } else {
                    excerpt
                };
                let anchor = occurrence.anchor_id.clone();
                let route = Route::Note(note.id.clone());
                list = list.child(
                    self.detail_row(format!("mention-{}-{anchor}", note.id))
                        .tab_index(0)
                        .cursor_pointer()
                        .py(px(6.))
                        .text_size(px(12.5))
                        .line_height(px(18.))
                        .text_color(rgb(MUTED))
                        .focus_visible(|row| row.bg(rgb(RAISED)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let anchor = Some(anchor.clone());
                            this.follow_reader_route(route.clone(), anchor, window, cx);
                        }))
                        .child(div().min_w_0().line_clamp(4).text_ellipsis().child(excerpt)),
                );
            }
        }
        (shown > 0).then_some(list)
    }

    pub(in crate::ui) fn note_row_beside(
        &self,
        list: &str,
        library: &AppSnapshot,
        note: &CatalogNote,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let route = Route::from_library_path(&note.route, library);
        let id = format!("{list}-{}", note.id);
        self.link_row(id, note.title.clone(), kind(library, note))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.follow_reader_route(route.clone(), None, window, cx);
            }))
    }

    /// Shows or hides the passages that link here. It takes the place of the
    /// row's kind while the pointer is on it.
    fn mentions_button(&self, note: &CatalogNote, expanded: bool, cx: &mut Context<Self>) -> Div {
        let id = note.id.clone();
        let label = format!(
            "{} mentions in {}",
            if expanded { "Hide" } else { "Show" },
            note.title
        );
        let button = stone_button(SharedString::from(format!("mentions-{id}")), cx)
            .size(px(24.))
            .p_0()
            .accessibility_label(label)
            .aria_expanded(expanded)
            .child(icons::motion::disclosure(expanded, 14, MUTED))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.expanded_backlink = (!expanded).then(|| id.clone());
                if let Some(open) = &this.open_note {
                    open.refresh_connections(cx);
                }
                cx.notify();
            }));
        let place = if expanded {
            div()
        } else {
            self.revealed(SharedString::from(format!("backlink-{}", note.id)))
        };
        place
            .absolute()
            .right(px(2.))
            .top_0()
            .bottom_0()
            .flex()
            .items_center()
            .child(div().rounded(px(6.)).bg(rgb(RAISED)).child(button))
    }
}

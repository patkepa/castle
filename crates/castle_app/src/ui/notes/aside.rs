//! What is beside a note: its headings, the notes it links to and the ones
//! that link to it.

use castle_runtime::{AppSnapshot, CatalogNote, NoteContent};
use gpui::{AnyElement, Context, Div, SharedString, Window, div, prelude::*, px, rgb};

use crate::{
    route::Route,
    theme::*,
    ui::{
        CastleApp,
        controls::stone_button,
        icons,
        panel::{PANEL_INSET, section_heading},
        preview::plain_preview,
        tasks::stone::status_label,
    },
};

/// How wide the panel beside a note is.
pub(super) const WIDTH: f32 = 264.;
/// How far a heading is indented for each level below the first.
const LEVEL_INDENT: usize = 12;

/// What kind of thing a note stands for: the state of a task, or its folder.
fn kind(library: &AppSnapshot, note: &CatalogNote) -> AnyElement {
    let task = library.tasks.iter().find(|task| task.note_id == note.id);
    match task {
        Some(task) => status_label(task.status).into_any_element(),
        None => note.section_label.clone().into_any_element(),
    }
}

impl CastleApp {
    /// The panel beside a note, unless it has nothing to show.
    pub(super) fn note_panel(
        &self,
        library: &AppSnapshot,
        note_id: &str,
        content: &NoteContent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let headings = if content.headings.len() > 1 {
            1 + content.headings.len()
        } else {
            0
        };
        let outgoing: Vec<_> = content
            .outgoing_note_ids
            .iter()
            .filter_map(|id| library.note_index_by_id(id))
            .collect();
        let links = outgoing.len() + usize::from(!outgoing.is_empty());
        let count =
            headings + links + content.backlinks.len() + usize::from(!content.backlinks.is_empty());
        if count == 0 {
            return None;
        }
        let here = self.open_note_heading(cx);
        let top = content
            .headings
            .iter()
            .map(|heading| heading.depth)
            .min()
            .unwrap_or_default();
        let state = window.use_keyed_state(
            SharedString::from(format!("editor-outline-{note_id}")),
            cx,
            |_, _| {
                gpui::ListState::new(count, gpui::ListAlignment::Top, px(120.))
                    .with_uniform_item_height(px(30.))
            },
        );
        let state = state.read(cx).clone();
        if state.item_count() != count {
            let anchor = state.logical_scroll_top();
            state.reset_with_uniform_height(count, px(30.));
            state.scroll_to(anchor);
        }
        let library = self.library_state.snapshot()?.clone();
        let id = note_id.to_owned();
        let list = gpui::list(
            state,
            cx.processor(move |this, index: usize, _, cx| {
                let content = if id == super::markdown_help::NOTE_ID {
                    &super::markdown_help::DOCUMENT.1
                } else if let Some(content) = library.note_content(&id) {
                    content
                } else {
                    return div().into_any_element();
                };
                let row = if index < headings {
                    if index == 0 {
                        section_heading("On this page").into_any_element()
                    } else {
                        let heading = &content.headings[index - 1];
                        let route = Route::Note(id.clone());
                        let anchor = heading.id.clone();
                        let color = if here == Some(index - 1) { TEXT } else { MUTED };
                        this.detail_row(format!("outline-{}", heading.id))
                            .tab_index(0)
                            .cursor_pointer()
                            .text_color(rgb(color))
                            .focus_visible(|row| row.bg(rgb(RAISED)).text_color(rgb(TEXT)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.follow_reader_route(
                                    route.clone(),
                                    Some(anchor.clone()),
                                    window,
                                    cx,
                                );
                            }))
                            .child(
                                div()
                                    .min_w_0()
                                    .pl(px(((heading.depth - top) * LEVEL_INDENT) as f32))
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .child(heading.label.clone()),
                            )
                            .into_any_element()
                    }
                } else if index < headings + links {
                    if index == headings {
                        section_heading("Links to").into_any_element()
                    } else {
                        let note = &library.notes[outgoing[index - headings - 1]];
                        this.note_row_beside("links-to", &library, note, cx)
                            .into_any_element()
                    }
                } else {
                    this.connection_row(&library, content, index - headings - links, cx)
                };
                div()
                    .px(px(PANEL_INSET))
                    .when(index == 0, |row| row.pt(px(8.)))
                    .when(index + 1 == count, |row| row.pb(px(PANEL_INSET)))
                    .child(row)
                    .into_any_element()
            }),
        )
        .size_full();
        Some(
            self.side_panel()
                .debug_selector(|| "note-outline".into())
                .flex_none()
                .w(px(WIDTH))
                .child(list),
        )
    }

    /// The notes that link to this one. Each can show where it does.
    pub(in crate::ui) fn note_backlinks(
        &self,
        library: &AppSnapshot,
        content: &NoteContent,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if content.backlinks.is_empty() {
            return None;
        }
        Some(
            div().children(
                (0..=content.backlinks.len())
                    .map(|index| self.connection_row(library, content, index, cx)),
            ),
        )
    }

    /// The narrow editor and wide panel render the same backlink groups on demand.
    pub(in crate::ui) fn connection_row(
        &self,
        library: &AppSnapshot,
        content: &NoteContent,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if index == 0 {
            return section_heading(if self.on_phone() {
                "Connections"
            } else {
                "Linked from"
            })
            .into_any_element();
        }
        let backlink = &content.backlinks[index - 1];
        let Some(note) = library.note_by_id(&backlink.source_note_id) else {
            return div().into_any_element();
        };
        let expanded = self.expanded_backlink.as_ref() == Some(&note.id);
        let mut row = self
            .note_row_beside("backlink", library, note, cx)
            .relative();
        if !backlink.occurrences.is_empty() {
            // Touch keeps the disclosure visible, so reserve its own
            // space after the source type even when the row is idle.
            row = row
                .when(self.on_phone() || self.on_tablet(), |row| {
                    row.pr(self.metrics().note_touch_target + px(8.))
                })
                .child(self.mentions_button(note, expanded, cx));
        }
        if !expanded {
            return row.into_any_element();
        }
        let mut list = div().child(row);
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
        list.into_any_element()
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
            .size(if self.on_phone() || self.on_tablet() {
                self.metrics().note_touch_target
            } else {
                px(24.)
            })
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

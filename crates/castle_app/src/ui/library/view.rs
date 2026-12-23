//! The library's pages: its sections, and a section or folder's folders and
//! notes. The phone draws its rows in `phone/documents.rs`.

use std::ops::Range;

use castle_runtime::{AppSnapshot, CatalogNote, LibraryFolder, SectionSummary};
use gpui::{
    AnyElement, Context, Div, FontWeight, IntoElement, SharedString, UniformListScrollHandle, div,
    prelude::*, px, rgb, uniform_list,
};

use super::*;
use crate::{
    route::Route,
    theme::*,
    ui::{
        CastleApp,
        controls::{button, primary_action, toolbar_button},
        icons::icon,
        library_creation::EntryKind,
    },
};

impl CastleApp {
    /// Lists `route`, a section or folder of the library, scrolled by
    /// `scroll`. The phone also draws the folder a note was opened from,
    /// beneath the note as it slides in or out.
    pub(in crate::ui) fn render_library(
        &self,
        library: &AppSnapshot,
        route: &Route,
        scroll: &UniformListScrollHandle,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let Route::Library { section, directory } = route else {
            return div().id("library-page");
        };
        let section_id = section.as_deref();
        let metrics = self.metrics();
        let mut page = div()
            .id("library-page")
            .min_h_0()
            .flex_1()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(rgb(CANVAS))
            .p(metrics.library_page)
            .pb(metrics.library_page_bottom);
        let query = self.search_input.read(cx).text().trim().to_lowercase();

        page = self.library_context_target(page, route.clone(), true, cx);
        if let Some(section_id) = section_id {
            let section = library.section(section_id);
            let current_label = directory
                .last()
                .map(|value| title_case(value))
                .or_else(|| section.map(|section| section.label.clone()))
                .unwrap_or_else(|| title_case(section_id));
            let folder_indexes = library.folders_in_directory(section_id, directory);
            let folder_count = folder_indexes.len();
            let folders = folder_indexes
                .into_iter()
                .filter(|index| {
                    query.is_empty()
                        || library.folders[*index]
                            .directory
                            .last()
                            .is_some_and(|name| title_case(name).to_lowercase().contains(&query))
                })
                .collect::<Vec<_>>();
            let note_indexes = library.notes_in_directory(section_id, directory);
            let note_count = note_indexes.len();
            let notes = note_indexes
                .into_iter()
                .filter(|index| {
                    query.is_empty() || note_search_text(&library.notes[*index]).contains(&query)
                })
                .collect::<Vec<_>>();
            // The phone names the place in its top bar instead.
            if !self.on_phone() {
                let total = folder_count + note_count;
                let summary = if query.is_empty() {
                    let mut counts = Vec::new();
                    if folder_count > 0 {
                        counts.push(format!(
                            "{folder_count} {}",
                            plural(folder_count, "folder", "folders")
                        ));
                    }
                    if note_count > 0 || folder_count == 0 {
                        counts.push(format!(
                            "{note_count} {}",
                            plural(note_count, "note", "notes")
                        ));
                    }
                    counts.join(" · ")
                } else {
                    format!(
                        "{} of {total} {}",
                        folders.len() + notes.len(),
                        plural(total, "item", "items")
                    )
                };
                page = page.child(self.library_heading(&current_label, &summary));
            }
            if let Some((controls, body)) =
                self.render_library_playlists(library, route, &notes, cx)
            {
                page = page.child(
                    div()
                        .px(metrics.library_inset_x)
                        .pt(metrics.library_inset_top)
                        .child(controls),
                );
                if let Some(body) = body {
                    return page.child(body);
                }
            }
            if folders.is_empty() && notes.is_empty() {
                page = if query.is_empty() {
                    page.child(self.empty_library(cx))
                } else {
                    page.child(self.empty_search())
                };
            } else {
                page = page
                    .pb_0()
                    .child(self.render_entries(library, section_id, &folders, &notes, scroll, cx));
            }
        } else {
            let sections = library
                .sections
                .iter()
                .filter(|section| {
                    query.is_empty()
                        || format!("{} {}", section.label, section.id)
                            .to_lowercase()
                            .contains(&query)
                })
                .cloned()
                .collect::<Vec<_>>();
            if self.first_note_home(cx) {
                return page.when(self.can_create_library_entry(), |page| {
                    page.child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap_3()
                            .debug_selector(|| "first-note-home".into())
                            .child(icon("document", 32, ACCENT_HOVER))
                            .child(
                                div()
                                    .text_2xl()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Write your first note"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(MUTED))
                                    .child("Castle saves it in Notes as you type."),
                            )
                            .child(div().mt_2().flex().child(
                                primary_action("New note", "New note", cx).on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.open_library_creation(EntryKind::Note, window, cx)
                                    },
                                )),
                            )),
                    )
                });
            }
            if query.is_empty()
                && self.policy().library_creation_buttons
                && window.viewport_size().height >= px(420.)
                && let Some(row) = self.resume_note_row(library, window, cx)
            {
                page = page.child(row);
            }
            if self.policy().library_creation_buttons {
                let summary = if query.is_empty() {
                    String::new()
                } else {
                    format!("{} of {}", sections.len(), library.sections.len())
                };
                page = page.child(self.library_heading("Collections", &summary).mb_4());
            }
            page = if sections.is_empty() {
                page.child(self.empty_search())
            } else {
                page.pb_0()
                    .child(self.render_sections(&sections, scroll, cx))
            };
        }
        page
    }

    fn resume_note_row(
        &self,
        library: &AppSnapshot,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        // Leave the collections reachable below the fixed home page heading.
        let limit = if window.viewport_size().height < px(560.) {
            1
        } else {
            3
        };
        let mut notes = self
            .note_history
            .recent()
            .filter_map(|id| library.note_by_id(id))
            .filter(|note| is_library_section(&note.section))
            .take(limit)
            .collect::<Vec<_>>();
        let heading = if notes.is_empty() {
            notes = recent_notes(library, limit);
            "Recently edited"
        } else {
            "Continue reading"
        };
        if notes.is_empty() {
            return None;
        }
        Some(
            div()
                .flex_none()
                .mb_6()
                .child(self.library_heading(heading, "").mb_2())
                .children(notes.into_iter().enumerate().map(|(index, note)| {
                    let id = note.id.clone();
                    let button = if index == 0 {
                        toolbar_button("resume-note")
                    } else {
                        toolbar_button(("recent-note", index))
                    };
                    button
                        .w_full()
                        .h(px(38.))
                        .justify_start()
                        .gap_3()
                        .accessibility_label(format!("Open {}", note.title))
                        .child(icon("document", 16, MUTED))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .child(note.title.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .child(note.section_label.clone()),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.follow_reader_route(Route::Note(id.clone()), None, window, cx);
                        }))
                })),
        )
    }

    fn library_heading(&self, label: &str, summary: &str) -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(self.metrics().library_heading)
                    .line_height(px(34.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child(label.to_owned()),
            )
            .when(!summary.is_empty(), |row| {
                row.child(
                    div()
                        .flex_none()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .child(summary.to_owned()),
                )
            })
    }

    fn render_sections(
        &self,
        sections: &[SectionSummary],
        scroll: &UniformListScrollHandle,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let sections = sections.to_vec();
        let columns = if self.view_mode() == ViewMode::Grid {
            3
        } else {
            1
        };
        let row_count = sections.len().div_ceil(columns);
        let selected = self.library_selection.min(sections.len().saturating_sub(1));
        let list_id = SharedString::from(format!("library-section-rows-{columns}"));
        uniform_list(
            list_id,
            row_count,
            cx.processor(move |this, rows: Range<usize>, window, cx| {
                let focused =
                    window.last_input_was_keyboard() && this.shell_focus.is_focused(window);
                rows.map(|row| {
                    let mut container = div()
                        .h(px(this.library_row_height(columns)))
                        .w_full()
                        .when(this.metrics().framed_lists, |row| {
                            row.border_l_1().border_color(rgb(LINE_SOFT))
                        })
                        .when(columns == 3, |row| row.grid().grid_cols(3))
                        .when(columns == 1, |row| row.flex());
                    for (index, section) in sections
                        .iter()
                        .enumerate()
                        .take(((row + 1) * columns).min(sections.len()))
                        .skip(row * columns)
                    {
                        container = container.child(this.framed_tile(
                            this.section_tile(section, index == selected, cx),
                            index,
                            columns,
                            focused && index == selected,
                        ));
                    }
                    container
                })
                .collect::<Vec<_>>()
            }),
        )
        .min_h_0()
        .flex_1()
        .track_scroll(scroll)
        .pb(self.scroll_clearance())
        .when(self.metrics().framed_lists, |list| {
            list.pb(self.metrics().library_page_bottom)
        })
    }

    /// Holds a tile in its row. The first row draws the top of the frame over
    /// its tiles, so the frame ends where the tiles do.
    fn framed_tile(&self, tile: AnyElement, index: usize, columns: usize, focused: bool) -> Div {
        let tile = div().relative().min_w_0().w_full().child(tile).when(
            index < columns && self.metrics().framed_lists,
            |tile| {
                tile.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(1.))
                        .bg(rgb(LINE_SOFT)),
                )
            },
        );
        let tile = tile.when(focused, |tile| {
            tile.child(
                div()
                    .absolute()
                    .inset_0()
                    .border_1()
                    .border_color(rgb(ACCENT)),
            )
        });
        self.moving_tile(tile, index, columns)
    }

    fn section_tile(
        &self,
        section: &SectionSummary,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let destination = Route::Library {
            section: Some(section.id.clone()),
            directory: Vec::new(),
        };
        let detail = format!(
            "{} {}",
            section.count,
            plural(section.count, "note", "notes")
        );
        self.entry_tile(
            SharedString::from(format!("section-tile-{}", section.id)),
            &section.icon,
            section.label.clone(),
            Some(detail),
            false,
            selected,
            destination,
            cx,
        )
    }

    fn render_entries(
        &self,
        library: &AppSnapshot,
        section_id: &str,
        folders: &[usize],
        notes: &[usize],
        scroll: &UniformListScrollHandle,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut entries = folders
            .iter()
            .map(|index| LibraryEntry::Folder(library.folders[*index].clone()))
            .collect::<Vec<_>>();
        entries.extend(
            notes
                .iter()
                .map(|index| LibraryEntry::Note(Box::new(library.notes[*index].clone()))),
        );
        let section_id = section_id.to_owned();
        let columns = if self.view_mode() == ViewMode::Grid {
            3
        } else {
            1
        };
        let row_count = entries.len().div_ceil(columns);
        let selected = self.library_selection.min(entries.len().saturating_sub(1));
        let list_id = SharedString::from(format!("library-entry-rows-{section_id}-{columns}"));
        uniform_list(
            list_id,
            row_count,
            cx.processor(move |this, rows: Range<usize>, window, cx| {
                let focused =
                    window.last_input_was_keyboard() && this.shell_focus.is_focused(window);
                rows.map(|row| {
                    let mut container = div()
                        .h(px(this.library_row_height(columns)))
                        .w_full()
                        .when(this.metrics().framed_lists, |row| {
                            row.border_l_1().border_color(rgb(LINE_SOFT))
                        })
                        .when(columns == 3, |row| row.grid().grid_cols(3))
                        .when(columns == 1, |row| row.flex());
                    for (index, entry) in entries
                        .iter()
                        .enumerate()
                        .take(((row + 1) * columns).min(entries.len()))
                        .skip(row * columns)
                    {
                        let tile = match entry {
                            LibraryEntry::Folder(folder) => this
                                .folder_tile(&section_id, folder, index == selected, cx)
                                .into_any_element(),
                            LibraryEntry::Note(note) => this
                                .note_tile(note, index == selected, cx)
                                .into_any_element(),
                        };
                        container = container.child(this.framed_tile(
                            tile,
                            index,
                            columns,
                            focused && index == selected,
                        ));
                    }
                    container
                })
                .collect::<Vec<_>>()
            }),
        )
        .min_h_0()
        .flex_1()
        .track_scroll(scroll)
        .pb(self.scroll_clearance())
        .when(self.metrics().framed_lists, |list| {
            list.mt_4().pb(self.metrics().library_page_bottom)
        })
    }

    fn folder_tile(
        &self,
        section_id: &str,
        folder: &LibraryFolder,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let destination = Route::Library {
            section: Some(section_id.to_owned()),
            directory: folder.directory.clone(),
        };
        let name = folder
            .directory
            .last()
            .map(|name| title_case(name))
            .unwrap_or_else(|| "Folder".into());
        let detail = format!(
            "{} {}{}",
            folder.note_count,
            plural(folder.note_count, "note", "notes"),
            if folder.note_count == 0 && folder.entry_count > 0 {
                format!(" · {} items", folder.entry_count)
            } else {
                String::new()
            }
        );
        self.entry_tile(
            SharedString::from(format!(
                "folder-{}-{}",
                section_id,
                folder.directory.join("-")
            )),
            "folder-close",
            name,
            Some(detail),
            false,
            selected,
            destination,
            cx,
        )
    }

    fn note_tile(
        &self,
        note: &CatalogNote,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.entry_tile(
            SharedString::from(format!("note-tile-{}", note.id)),
            "document",
            note.title.clone(),
            if self.view_mode() == ViewMode::Grid
                && !note.excerpt.trim().is_empty()
                && note.excerpt != castle_runtime::NO_EXCERPT
            {
                Some(crate::ui::preview::plain_preview(&note.excerpt))
            } else {
                (!note.tags.is_empty()).then(|| note.tags.join(" · "))
            },
            true,
            selected,
            Route::Note(note.id.clone()),
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn entry_tile(
        &self,
        id: SharedString,
        icon_name: &str,
        title: String,
        detail: Option<String>,
        note: bool,
        selected: bool,
        destination: Route,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.on_phone() {
            return self.phone_library_row(id, icon_name, title, detail, note, destination, cx);
        }
        let grid = self.view_mode() == ViewMode::Grid;
        self.library_context_target(div().id(id.clone()), destination.clone(), false, cx)
            .debug_selector(|| id.to_string())
            .role(gpui::Role::Button)
            .aria_label(title.clone())
            .when_some(detail.clone(), |tile, detail| tile.aria_description(detail))
            .h(self.tile_height())
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .overflow_hidden()
            .border_r_1()
            .border_b_1()
            .border_color(rgb(LINE_SOFT))
            .bg(rgb(if selected { ACTIVE } else { CANVAS }))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(HOVER)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.focus_shell(window, cx);
                this.navigate(destination.clone(), cx)
            }))
            .when(!note || !grid, |tile| {
                tile.child(icon(
                    icon_name,
                    if grid { 20 } else { 16 },
                    if note { MUTED } else { ACCENT_HOVER },
                ))
            })
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .when(note && grid, |content| content.h(px(60.)))
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT))
                            .child(title),
                    )
                    .when_some(detail, |content, detail| {
                        content.child(
                            div()
                                .mt_1()
                                .text_xs()
                                .line_height(px(18.))
                                .when(note && grid, |line| line.line_clamp(2))
                                .when(!note || !grid, |line| line.truncate())
                                .text_color(rgb(MUTED))
                                .child(detail),
                        )
                    }),
            )
            .when(!note, |tile| tile.child(icon("chevron-right", 14, MUTED)))
            .into_any_element()
    }

    pub(in crate::ui) fn library_icon(&self, icon_name: &str, note: bool) -> impl IntoElement {
        div()
            .size_9()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .border_1()
            .border_color(rgb(if note { LINE } else { 0x28466b }))
            .bg(rgb(if note { RAISED } else { 0x0d1928 }))
            .child(icon(
                icon_name,
                18,
                if note { TEXT_SECONDARY } else { ACCENT_HOVER },
            ))
    }

    fn empty_library(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .h(px(280.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .when(self.metrics().framed_lists, |empty| {
                empty.mt_6().border_1().border_color(rgb(LINE))
            })
            .text_color(rgb(MUTED))
            .child(icon("folder-open", 24, ACCENT_HOVER))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child("This folder is empty"),
            )
            .when(
                self.policy().library_creation_buttons && self.can_create_library_entry(),
                |empty| {
                    empty.child(button("create-in-empty-folder", "Create a note").on_click(
                        cx.listener(|this, _, window, cx| {
                            this.open_library_creation(EntryKind::Note, window, cx)
                        }),
                    ))
                },
            )
            .when(!self.policy().library_creation_buttons, |empty| {
                empty.child(div().text_sm().child("Tap + to add a note."))
            })
    }

    pub(in crate::ui) fn empty_search(&self) -> impl IntoElement {
        div()
            .h(px(280.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .when(self.metrics().framed_lists, |empty| {
                empty.border_1().border_color(rgb(LINE))
            })
            .text_color(rgb(MUTED))
            .child(icon("search", 24, ACCENT_HOVER))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child("No matching items"),
            )
            .child(
                div()
                    .text_xs()
                    .child("Try a different collection or note name."),
            )
    }
}

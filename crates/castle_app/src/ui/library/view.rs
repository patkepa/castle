//! The library's pages: its sections, and a section or folder's folders and
//! notes. The phone draws its rows in `phone/documents.rs`.

use std::{ops::Range, sync::Arc};

use castle_runtime::{AppSnapshot, CatalogNote, LibraryFolder, NO_EXCERPT, SectionSummary};
use chrono::{DateTime, Local};
use gpui::{
    AnyElement, Context, Div, FontWeight, IntoElement, SharedString, UniformListScrollHandle, div,
    prelude::*, px, relative, rgb, uniform_list,
};

use super::{
    home::{Kind, edited, weight, weighted},
    *,
};
use crate::{
    route::Route,
    theme::*,
    ui::{
        CastleApp,
        brick::{CORNER, FADED_INK, GAP, GROUND, INK, POINTED, Place, SOFT_INK},
        controls::{button, primary_action},
        icons::icon,
        library_creation::EntryKind,
        preview::plain_preview,
        sentence::{OPENING, Sentence, Target, count},
    },
};

/// The hover group of a folder's or note's stone.
pub(super) const ENTRY: &str = "library-entry";

/// What a collection holds. While it is filtered, `shown` entries match.
fn opening(
    name: &str,
    folders: usize,
    notes: usize,
    shown: Option<usize>,
    latest: Option<&CatalogNote>,
) -> Sentence {
    let opening = Sentence::default().strong(name);
    if let Some(shown) = shown {
        return opening.words(format!("has {shown} of {} matching.", folders + notes));
    }
    let folder = |number: usize| count(number as i64, "a folder", "folders");
    let holds = match (folders, notes) {
        (0, 0) => "is empty.".to_owned(),
        (0, notes) => format!("holds {}.", count(notes as i64, "a note", "notes")),
        (folders, 0) => format!("holds {}.", folder(folders)),
        (folders, notes) => format!(
            "holds {} and {}.",
            count(notes as i64, "a note", "notes"),
            folder(folders)
        ),
    };
    let opening = opening.words(holds);
    match latest.filter(|_| notes > 1) {
        Some(note) => opening
            .words("You last edited")
            .name(
                note.title.clone(),
                Target::Route(Route::Note(note.id.clone())),
            )
            .words("."),
        None => opening,
    }
}

impl CastleApp {
    /// How many entries of a collection lie side by side.
    pub(super) fn library_columns(&self) -> usize {
        match self.view_mode() {
            ViewMode::Grid if !self.on_phone() => 3,
            _ => 1,
        }
    }

    /// Lists `route`, a section or folder of the library, scrolled by
    /// `scroll`. The phone also draws the folder a note was opened from,
    /// beneath the note as it slides in or out.
    pub(in crate::ui) fn render_library(
        &self,
        library: &Arc<AppSnapshot>,
        route: &Route,
        scroll: &UniformListScrollHandle,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let Route::Library { section, directory } = route else {
            return div().id("library-page");
        };
        if self.shows_home() && !self.first_note_home(cx) {
            return self.render_home(library, window, cx);
        }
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
        if !self.on_phone() {
            page = page.p_0();
        }
        let query = self.search_input.read(cx).text().trim().to_lowercase();

        page = self.library_context_target(page, route.clone(), true, cx);
        if let Some(section_id) = section_id {
            let section = library.section(section_id);
            let current_label = directory
                .last()
                .map(|value| title_case(value))
                .or_else(|| section.map(|section| section.label.clone()))
                .unwrap_or_else(|| title_case(section_id));
            let mut folders = library.folders_in_directory(section_id, directory);
            let mut notes = library.notes_in_directory(section_id, directory);
            let folder_count = folders.len();
            let note_count = notes.len();
            if !query.is_empty() {
                folders.retain(|&index| folder_matches(&library.folders[index], &query));
                notes.retain(|&index| note_search_text(&library.notes[index]).contains(&query));
            }
            // The phone names the place in its top bar instead.
            if !self.on_phone() {
                let shown = (!query.is_empty()).then_some(folders.len() + notes.len());
                let latest = notes.iter().map(|&index| &library.notes[index]);
                let latest = latest.max_by(|a, b| a.modified_at.cmp(&b.modified_at));
                let opening = opening(&current_label, folder_count, note_count, shown, latest);
                page = page.child(
                    div().flex_none().pt(px(30.)).px(px(22.)).pb(px(20.)).child(
                        self.sentence("collection", &opening, OPENING, cx)
                            .max_w(px(640.)),
                    ),
                );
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
                    .child(self.render_entries(library, section_id, folders, notes, scroll, cx));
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
            if self.on_phone() && query.is_empty() {
                page = page.child(self.phone_home_heading(library, window, cx));
            }
            if self.first_note_home(cx) {
                return page.when(self.can_create_library_entry(EntryKind::Note), |page| {
                    page.child(
                        div()
                            .debug_selector(|| "first-note-home".into())
                            .relative()
                            .flex_1()
                            .overflow_hidden()
                            .child(self.brick.keep(false))
                            .child(
                                div()
                                    .absolute()
                                    .left(px(22.))
                                    .bottom(px(26.))
                                    .w(px(380.))
                                    .max_w(gpui::relative(0.85))
                                    .child(
                                        div()
                                            .font_family(HEAD_FONT)
                                            .text_size(px(20.))
                                            .line_height(px(30.))
                                            .text_color(rgb(MUTED))
                                            .child(
                                                "This castle is empty. Your first note is its \
                                                 first stone.",
                                            ),
                                    )
                                    .child(div().mt(px(16.)).flex().child(
                                        primary_action("New note", "New note", cx).on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.open_library_creation(
                                                    EntryKind::Note,
                                                    window,
                                                    cx,
                                                )
                                            }),
                                        ),
                                    )),
                            ),
                    )
                });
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

    fn render_sections(
        &self,
        sections: &[SectionSummary],
        scroll: &UniformListScrollHandle,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let sections = sections.to_vec();
        uniform_list(
            "library-section-rows",
            sections.len(),
            cx.processor(move |this, rows: Range<usize>, _, cx| {
                rows.map(|index| {
                    let row = this.section_row(&sections[index], cx);
                    div().w_full().child(this.lift(("tile-target", index), row))
                })
                .collect::<Vec<_>>()
            }),
        )
        .min_h_0()
        .flex_1()
        .track_scroll(scroll)
    }

    fn section_row(&self, section: &SectionSummary, cx: &mut Context<Self>) -> AnyElement {
        self.phone_library_row(
            SharedString::from(format!("section-tile-{}", section.id)),
            &section.icon,
            section.label.clone(),
            Some(count(section.count as i64, "1 note", "notes")),
            false,
            Route::Library {
                section: Some(section.id.clone()),
                directory: Vec::new(),
            },
            cx,
        )
    }

    fn render_entries(
        &self,
        library: &Arc<AppSnapshot>,
        section_id: &str,
        folders: Vec<usize>,
        notes: Vec<usize>,
        scroll: &UniformListScrollHandle,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Keep the snapshot that owns these indices for as long as GPUI draws the list.
        let library = Arc::clone(library);
        let count = folders.len() + notes.len();
        let section_id = section_id.to_owned();
        let columns = self.library_columns();
        let row_count = count.div_ceil(columns);
        let list_id = SharedString::from(format!("library-entry-rows-{section_id}-{columns}"));
        uniform_list(
            list_id,
            row_count,
            cx.processor(move |this, rows: Range<usize>, _, cx| {
                let now = Local::now();
                let title = |index: usize| match folders.get(index) {
                    Some(&folder) => {
                        let name = library.folders[folder].directory.last();
                        name.map_or_else(|| "Folder".into(), |name| title_case(name))
                    }
                    None => library.notes[notes[index - folders.len()]].title.clone(),
                };
                let weight = |index: usize| weight(Kind::Medium, index, &title(index));
                rows.map(|row| {
                    let mut course = div()
                        .h(px(this.library_row_height(columns)))
                        .w_full()
                        .flex()
                        .gap(px(GAP));
                    for index in row * columns..((row + 1) * columns).min(count) {
                        let stone = if let Some(&folder) = folders.get(index) {
                            let folder = &library.folders[folder];
                            this.folder_stone(&section_id, folder, &title(index), index, cx)
                        } else {
                            let note = &library.notes[notes[index - folders.len()]];
                            if this.on_phone() {
                                this.phone_note_row(note, cx)
                            } else if columns == 1 {
                                this.note_row(note, index, now, cx)
                            } else {
                                this.note_stone(&library, note, index, Kind::Medium, now, cx)
                            }
                        };
                        let stone = div().size_full().child(stone);
                        let cell = this.moving_tile(stone, index, columns, |course| {
                            (course.start..course.end.min(count)).map(weight).collect()
                        });
                        course = course.child(weighted(cell, weight(index)));
                    }
                    course
                })
                .collect::<Vec<_>>()
            }),
        )
        .min_h_0()
        .flex_1()
        .track_scroll(scroll)
    }

    fn folder_stone(
        &self,
        section_id: &str,
        folder: &LibraryFolder,
        name: &str,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let destination = Route::Library {
            section: Some(section_id.to_owned()),
            directory: folder.directory.clone(),
        };
        let detail = if folder.note_count == 0 && folder.entry_count > 0 {
            count(folder.entry_count as i64, "1 item", "items")
        } else {
            count(folder.note_count as i64, "1 note", "notes")
        };
        let id = format!("folder-{section_id}-{}", folder.directory.join("-"));
        if self.on_phone() {
            let id = id.into();
            let name = name.to_owned();
            return self.phone_library_row(
                id,
                "folder-close",
                name,
                Some(detail),
                false,
                destination,
                cx,
            );
        }
        let place = Place::Folder(id.clone().into());
        let on_white = self.brick.is_on(&place);
        let color = |dark: u32, white: u32| rgb(if on_white { white } else { dark });
        let title = div()
            .truncate()
            .text_color(color(TEXT, INK))
            .child(name.to_owned());
        let detail = div()
            .figures()
            .text_size(px(12.5))
            .line_height(px(17.))
            .text_color(color(MUTED, SOFT_INK))
            .child(detail);
        let mark = icon("folder-close", 14, if on_white { SOFT_INK } else { QUIET });
        let content = if self.library_columns() == 1 {
            div()
                .size_full()
                .flex()
                .items_center()
                .gap(px(13.))
                .px(px(17.))
                .child(mark)
                .child(title.flex_1().min_w_0().font_weight(FontWeight::MEDIUM))
                .child(detail)
        } else {
            div()
                .size_full()
                .flex()
                .flex_col()
                .px(px(15.))
                .pt(px(13.))
                .pb(px(12.))
                .child(
                    div().flex().items_center().gap(px(9.)).child(mark).child(
                        title
                            .min_w_0()
                            .font_family(HEAD_FONT)
                            .text_size(px(15.))
                            .line_height(px(20.)),
                    ),
                )
                .child(detail.mt_auto())
        };
        self.entry_stone(id, name, place, index, 0., destination, content, cx)
    }

    /// A note as a row of the list: its title, how it begins, and when it was
    /// edited.
    fn note_row(
        &self,
        note: &CatalogNote,
        index: usize,
        now: DateTime<Local>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let place = Place::Note(note.id.clone().into());
        let on_white = self.brick.is_on(&place);
        let color = |dark: u32, white: u32| rgb(if on_white { white } else { dark });
        let below = if note.tags.is_empty() {
            (note.excerpt != NO_EXCERPT).then(|| plain_preview(&note.excerpt))
        } else {
            Some(note.tags.join(", "))
        };
        let content = div()
            .size_full()
            .flex()
            .items_center()
            .gap(px(13.))
            .pl(px(17.))
            .child(icon(
                "document",
                14,
                if on_white { SOFT_INK } else { MUTED },
            ))
            .child(
                div()
                    .min_w_0()
                    .max_w(relative(0.64))
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color(TEXT, INK))
                    .child(note.title.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(color(MUTED, FADED_INK))
                    .children(below),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(100.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_end()
                    .pr(px(16.))
                    .border_l_2()
                    .border_color(rgb(GROUND))
                    .figures()
                    .text_size(px(13.))
                    .text_color(color(QUIET, SOFT_INK))
                    .child(edited(note, now)),
            );
        let id = format!("note-tile-{}", note.id);
        let destination = Route::Note(note.id.clone());
        self.entry_stone(id, &note.title, place, index, 0., destination, content, cx)
    }

    fn phone_note_row(&self, note: &CatalogNote, cx: &mut Context<Self>) -> AnyElement {
        self.phone_library_row(
            SharedString::from(format!("note-tile-{}", note.id)),
            "document",
            note.title.clone(),
            (!note.tags.is_empty()).then(|| note.tags.join(", ")),
            true,
            Route::Note(note.id.clone()),
            cx,
        )
    }

    /// The stone of a folder or note, and what clicking it does.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn entry_stone(
        &self,
        id: String,
        title: &str,
        place: Place,
        index: usize,
        base: f32,
        destination: Route,
        content: Div,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let picked = self.library_selection == Some(index);
        let on_white = self.brick.is_on(&place);
        let selector = id.clone();
        let stone = div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || selector)
            .group(ENTRY)
            .role(gpui::Role::Button)
            .aria_label(title.to_owned())
            .relative()
            .size_full()
            .flex()
            .overflow_hidden()
            .rounded(CORNER)
            .text_size(px(UI_SIZE))
            .line_height(px(UI_LINE))
            .cursor_pointer()
            .child(self.brick.stone(picked.then_some(place)).base(base))
            .child(content)
            .when(!on_white, |stone| {
                stone.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(CORNER)
                        .group_hover(ENTRY, |over| over.bg(gpui::rgba(POINTED))),
                )
            });
        let stone = self.library_context_target(stone, destination.clone(), false, cx);
        self.lift_row(stone.on_click(cx.listener(move |this, _, window, cx| {
            this.focus_shell(window, cx);
            this.navigate(destination.clone(), cx);
        })))
    }

    pub(in crate::ui) fn library_icon(&self, icon_name: &str, note: bool) -> impl IntoElement {
        div()
            .size_9()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(7.))
            .bg(rgb(if note { RAISED } else { ACTIVE }))
            .child(icon(icon_name, 18, if note { QUIET } else { TEXT }))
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
                self.policy().library_creation_buttons
                    && self.can_create_library_entry(EntryKind::Note),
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

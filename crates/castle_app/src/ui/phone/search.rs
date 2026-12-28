//! The iPhone Search tab: one field that finds people, tasks, events, notes
//! and folders across the library, in the style of iOS's own search.
//!
//! Before anything is typed it suggests recent searches and recently edited
//! notes. While searching, chips above the results narrow them to one kind;
//! "All" shows the best few of each kind in inset grouped cards.

mod find;

use std::time::Duration;

use castle_runtime::AppSnapshot;
use gpui::{
    AnyElement, Context, Div, Entity, Focusable, FontWeight, HighlightStyle, ScrollHandle,
    SharedString, Stateful, StyledText, Window, div, img, prelude::*, px, rgb, rgba,
};

use super::{PhoneTab, TopBar, tab_bar_clearance, text_action};
use crate::{
    theme::*,
    ui::{
        CastleApp,
        icons::icon,
        text_input::{TextInput, TextInputKind},
    },
};
use find::{Found, Hit, Kind, Target};

/// How long typing must pause before a search runs.
const DEBOUNCE: Duration = Duration::from_millis(120);
/// How many of each kind "All" shows before "See All".
const PREVIEW: usize = 4;
/// How many past searches the tab remembers.
const RECENT_SEARCHES: usize = 8;
const FIELD_HEIGHT: f32 = 40.;
const ROW_HEIGHT: f32 = 58.;
const TILE: f32 = 34.;
const CHIP_HEIGHT: f32 = 32.;

/// Each kind's tint, for the tile behind its icon.
fn tint(kind: Kind) -> u32 {
    match kind {
        Kind::People => 0xa78bfa,
        Kind::Tasks => 0x4ade80,
        Kind::Events => 0xf87171,
        Kind::Notes => ACCENT_HOVER,
        Kind::Folders => 0xfbbf24,
    }
}

pub(in crate::ui) struct PhoneSearch {
    input: Entity<TextInput>,
    /// The query the results answer.
    query: String,
    /// One kind to show, or every kind.
    scope: Option<Kind>,
    found: Found,
    /// A search is running for `query`.
    pending: bool,
    revision: u64,
    recent: Vec<String>,
    scroll: ScrollHandle,
}

impl PhoneSearch {
    pub(in crate::ui) fn new(cx: &mut Context<CastleApp>) -> Self {
        let input = cx.new(|cx| {
            let mut input =
                TextInput::new(cx, TextInputKind::Search, "People, tasks, notes…").fill_width();
            input.set_plain(true);
            input
        });
        cx.observe(&input, |this, _, cx| this.refresh_phone_search(false, cx))
            .detach();
        Self {
            input,
            query: String::new(),
            scope: None,
            found: Found::default(),
            pending: false,
            revision: 0,
            recent: Vec::new(),
            scroll: ScrollHandle::new(),
        }
    }

    fn remember(&mut self) {
        let query = self.query.clone();
        if query.is_empty() {
            return;
        }
        self.recent
            .retain(|recent| !recent.eq_ignore_ascii_case(&query));
        self.recent.insert(0, query);
        self.recent.truncate(RECENT_SEARCHES);
    }
}

#[cfg(test)]
#[gpui::test]
fn switching_projects_clears_the_phone_search_session(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    cx.update(crate::theme::init_kit);
    let app = cx.new(|cx| {
        CastleApp::with_layout(
            castle_app::SessionLauncher::new(temp.path(), temp.path().join("cache")),
            Ok(vec![]),
            Ok(None),
            crate::ui::form_factor::FormFactor::Phone,
            cx,
        )
    });
    app.update(cx, |app, cx| {
        app.library_state
            .activate(castle_runtime::SessionEpoch::next());
        let search = app.phone_search.as_mut().unwrap();
        let input = search.input.clone();
        input.update(cx, |input, cx| input.set_text("Trip", cx));
        search.query = "Trip".into();
        search.remember();
        search.pending = true;
        search.scope = Some(Kind::Notes);
        app.begin_library_switch(temp.path().join("next.castle"), cx);
        let search = app.phone_search.as_ref().unwrap();
        assert_ne!(input, search.input);
        assert!(search.input.read(cx).text().is_empty());
        assert!(search.query.is_empty() && search.recent.is_empty());
        assert!(!search.pending && search.scope.is_none());
    });
}

impl CastleApp {
    /// Puts the cursor in the search field, raising the keyboard.
    pub(super) fn focus_phone_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(search) = &self.phone_search {
            window.focus(&search.input.focus_handle(cx), cx);
        }
        self.refresh_phone_search(true, cx);
    }

    pub(in crate::ui) fn refresh_phone_results(&mut self, cx: &mut Context<Self>) {
        if self
            .phone_search
            .as_ref()
            .is_some_and(|search| !search.query.is_empty())
        {
            self.refresh_phone_search(true, cx);
        }
    }

    /// Searches again for the field's text: at once when `force` is set, as
    /// when the library may have changed, or else only once it differs.
    pub(super) fn refresh_phone_search(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(search) = self.phone_search.as_mut() else {
            return;
        };
        let query = search.input.read(cx).text().trim().to_owned();
        if query == search.query && !force {
            return;
        }
        if query != search.query {
            search.scroll.set_offset(gpui::Point::default());
        }
        search.query = query.clone();
        search.revision += 1;
        let revision = search.revision;
        if query.is_empty() {
            search.pending = false;
            search.found = Found::default();
            search.scope = None;
            cx.notify();
            return;
        }
        let Some(library) = self.library_state.snapshot().cloned() else {
            return;
        };
        search.pending = true;
        let epoch = library.epoch();
        let client = self.client.clone();
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            background.timer(DEBOUNCE).await;
            let current = this
                .update(&mut *cx, |this, _| {
                    this.library_state.active_epoch() == Some(epoch)
                        && this
                            .phone_search
                            .as_ref()
                            .is_some_and(|search| search.revision == revision)
                })
                .unwrap_or(false);
            if !current {
                return;
            }
            let found = background
                .spawn(async move { find::find(client.as_ref(), &library, &query) })
                .await;
            let _ = this.update(&mut *cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                let Some(search) = this
                    .phone_search
                    .as_mut()
                    .filter(|search| search.revision == revision)
                else {
                    return;
                };
                // A narrowed view that would come up empty widens again.
                if search.scope.is_some_and(|kind| found.count(kind) == 0) {
                    search.scope = None;
                }
                search.found = found;
                search.pending = false;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn set_phone_search_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(search) = &self.phone_search else {
            return;
        };
        let input = search.input.clone();
        input.update(cx, |input, cx| input.set_text_at_end(text, cx));
        if text.is_empty() {
            self.focus_shell(window, cx);
        }
        self.refresh_phone_search(true, cx);
    }

    fn scope_phone_search(&mut self, scope: Option<Kind>, cx: &mut Context<Self>) {
        if let Some(search) = self.phone_search.as_mut()
            && search.scope != scope
        {
            search.scope = scope;
            search.scroll.set_offset(gpui::Point::default());
            cx.notify();
        }
    }

    fn open_phone_search_hit(
        &mut self,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(search) = self.phone_search.as_mut() {
            search.remember();
        }
        self.focus_shell(window, cx);
        match target {
            Target::Route(route) => self.navigate(route, cx),
            Target::Task(id) => {
                self.select_phone_tab(PhoneTab::Todo, cx);
                self.select_task(&id, window, cx);
            }
            Target::Person(note_id) => {
                self.select_phone_tab(PhoneTab::People, cx);
                if !self.open_person_profile(&note_id, cx) {
                    self.navigate(crate::route::Route::Note(note_id), cx);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn render_phone_search(
        &self,
        library: &AppSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let page = div()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .child(TopBar::new());
        let Some(search) = &self.phone_search else {
            return page;
        };
        let focused = search.input.focus_handle(cx).is_focused(window);
        let typed = !search.input.read(cx).text().is_empty();
        let searching = !search.query.is_empty();
        let body = if searching {
            self.phone_search_results(search, cx)
        } else {
            self.phone_search_suggestions(library, search, cx)
        };
        page.child(self.phone_search_field(search, focused, typed, cx))
            .when(searching, |page| {
                page.child(phone_search_scopes(search, cx))
            })
            .child(
                div()
                    .id("phone-search-results")
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .track_scroll(&search.scroll)
                    // Dragging the list lowers the keyboard, as in UIKit.
                    .on_scroll(cx.listener(|this, _, window, cx| {
                        let focused = this
                            .phone_search
                            .as_ref()
                            .is_some_and(|search| search.input.focus_handle(cx).is_focused(window));
                        if focused {
                            this.focus_shell(window, cx);
                        }
                    }))
                    .pt_1()
                    .pb(tab_bar_clearance())
                    .child(body),
            )
    }

    fn phone_search_field(
        &self,
        search: &PhoneSearch,
        focused: bool,
        typed: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let input = search.input.clone();
        let field = div()
            .id("phone-search-field")
            .flex_1()
            .min_w_0()
            .h(px(FIELD_HEIGHT))
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(12.))
            .bg(rgb(ACTIVE))
            .border_1()
            .border_color(rgb(if focused { LINE } else { ACTIVE }))
            .cursor_text()
            .on_click(cx.listener(move |_, _, window, cx| {
                window.focus(&input.focus_handle(cx), cx);
            }))
            .child(icon("search", 16, MUTED))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(16.))
                    .child(search.input.clone()),
            )
            .when(typed, |field| {
                field.child(
                    div()
                        .id("phone-search-clear")
                        .flex_none()
                        .size(px(28.))
                        .mr(px(-6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.set_phone_search_text("", window, cx);
                            this.focus_phone_search(window, cx);
                        }))
                        .child(
                            div()
                                .size(px(18.))
                                .rounded_full()
                                .bg(rgb(MUTED))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon("small-cross", 14, ACTIVE)),
                        ),
                )
            });
        div()
            .flex_none()
            .px_4()
            .pb_2()
            .flex()
            .items_center()
            .gap_2()
            .child(field)
            .when(focused || typed, |row| {
                row.child(text_action("phone-search-cancel", "Cancel").on_click(
                    cx.listener(|this, _, window, cx| this.set_phone_search_text("", window, cx)),
                ))
            })
    }

    fn phone_search_suggestions(
        &self,
        library: &AppSnapshot,
        search: &PhoneSearch,
        cx: &mut Context<Self>,
    ) -> Div {
        let recent_searches = (!search.recent.is_empty()).then(|| {
            let rows = search.recent.iter().enumerate().map(|(index, query)| {
                let text = query.clone();
                row_frame(("phone-search-recent", index))
                    .h(px(46.))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_phone_search_text(&text, window, cx);
                    }))
                    .child(icon("time", 16, MUTED))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .items_center()
                            .truncate()
                            .text_color(rgb(TEXT))
                            .child(query.clone()),
                    )
                    .into_any_element()
            });
            section(
                "Recent Searches",
                Some(
                    text_action("phone-search-clear-recent", "Clear").on_click(cx.listener(
                        |this, _, _, cx| {
                            if let Some(search) = this.phone_search.as_mut() {
                                search.recent.clear();
                            }
                            cx.notify();
                        },
                    )),
                ),
                card(rows),
            )
        });
        let notes = find::recent(library);
        let recent_notes = (!notes.is_empty()).then(|| {
            let rows = notes
                .into_iter()
                .enumerate()
                .map(|(index, hit)| self.phone_search_row(("phone-search-edited", index), hit, cx));
            section("Recently Edited", None::<Div>, card(rows))
        });
        if recent_searches.is_none() && recent_notes.is_none() {
            return placeholder(
                "Search Castle",
                "Find people, tasks, events, notes and folders.",
            );
        }
        div()
            .flex()
            .flex_col()
            .children(recent_searches)
            .children(recent_notes)
    }

    fn phone_search_results(&self, search: &PhoneSearch, cx: &mut Context<Self>) -> Div {
        let found = &search.found;
        if found.hits.is_empty() {
            return if search.pending {
                placeholder("Searching…", "")
            } else {
                placeholder(
                    &format!("No Results for “{}”", search.query),
                    "Check the spelling or try a new search.",
                )
            };
        }
        let kinds = match search.scope {
            Some(kind) => vec![kind],
            None => Kind::ALL.to_vec(),
        };
        let sections = kinds.into_iter().filter_map(|kind| {
            let count = found.count(kind);
            if count == 0 {
                return None;
            }
            let shown = if search.scope.is_some() {
                count
            } else {
                PREVIEW
            };
            let rows = found
                .of(kind)
                .take(shown)
                .enumerate()
                .map(|(index, hit)| {
                    let id = SharedString::from(format!("phone-search-{}-{index}", kind.label()));
                    self.phone_search_row(id, hit.clone(), cx)
                })
                .collect::<Vec<_>>();
            let more = (count > shown).then(|| {
                text_action(
                    SharedString::from(format!("phone-search-all-{}", kind.label())),
                    "See All",
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.scope_phone_search(Some(kind), cx);
                }))
            });
            Some(section(kind.label(), more, card(rows)))
        });
        div().flex().flex_col().children(sections)
    }

    fn phone_search_row(
        &self,
        id: impl Into<gpui::ElementId>,
        hit: Hit,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let target = hit.target.clone();
        let title =
            StyledText::new(hit.title.clone()).with_highlights(hit.marks.iter().map(|range| {
                (
                    range.clone(),
                    HighlightStyle {
                        color: Some(rgb(if hit.done { TEXT_SECONDARY } else { TEXT }).into()),
                        font_weight: Some(FontWeight::BOLD),
                        ..Default::default()
                    },
                )
            }));
        row_frame(id)
            .h(px(ROW_HEIGHT))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_phone_search_hit(target.clone(), window, cx);
            }))
            .child(leading(&hit))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(
                                div()
                                    .truncate()
                                    .text_color(rgb(match (hit.done, hit.marks.is_empty()) {
                                        (true, _) => MUTED,
                                        // Matches stand out from the rest.
                                        (false, false) => TEXT_SECONDARY,
                                        (false, true) => TEXT,
                                    }))
                                    .when(hit.done, |title| title.line_through())
                                    .child(title),
                            )
                            .when(!hit.detail.is_empty(), |text| {
                                text.child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .text_color(rgb(MUTED))
                                        .child(hit.detail.clone()),
                                )
                            }),
                    )
                    .child(icon("chevron-right", 16, LINE)),
            )
            .into_any_element()
    }
}

/// The chips that narrow results to one kind, each with its count.
fn phone_search_scopes(search: &PhoneSearch, cx: &mut Context<CastleApp>) -> Stateful<Div> {
    let total = search.found.hits.len();
    let chips = std::iter::once((None, "All", total))
        .chain(
            Kind::ALL
                .into_iter()
                .map(|kind| (Some(kind), kind.label(), search.found.count(kind)))
                .filter(|(_, _, count)| *count > 0),
        )
        .enumerate()
        .map(|(index, (scope, label, count))| {
            let selected = search.scope == scope;
            div()
                .id(("phone-search-scope", index))
                .flex_none()
                .h(px(CHIP_HEIGHT))
                .px_3()
                .flex()
                .items_center()
                .gap_1p5()
                .rounded_full()
                .cursor_pointer()
                .bg(rgb(if selected { TEXT } else { ACTIVE }))
                .active(|chip| chip.opacity(0.7))
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(if selected { CANVAS } else { TEXT_SECONDARY }))
                .child(label)
                .when(total > 0, |chip| {
                    chip.child(
                        div()
                            .text_xs()
                            .text_color(rgb(if selected { 0x555555 } else { MUTED }))
                            .child(count.to_string()),
                    )
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.scope_phone_search(scope, cx);
                }))
        });
    div()
        .id("phone-search-scopes")
        .flex_none()
        .w_full()
        .overflow_x_scroll()
        .px_4()
        .pb_2()
        .flex()
        .gap_2()
        .children(chips)
}

/// A tappable row inside a card.
fn row_frame(id: impl Into<gpui::ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .pl_3()
        .pr_2()
        .flex()
        .items_center()
        .gap_3()
        .cursor_pointer()
        .active(|row| row.bg(rgb(HOVER)))
}

/// A person's photo, or a tinted tile with the kind's icon.
fn leading(hit: &Hit) -> AnyElement {
    if let Some(path) = hit.avatar.clone() {
        return img(path)
            .flex_none()
            .size(px(TILE))
            .rounded_full()
            .into_any_element();
    }
    let color = tint(hit.kind);
    let tile = div()
        .flex_none()
        .size(px(TILE))
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba((color << 8) | 0x29));
    if hit.kind == Kind::People {
        return tile
            .rounded_full()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(color))
            .child(initials(&hit.title))
            .into_any_element();
    }
    tile.rounded(px(9.))
        .child(icon(hit.kind.icon(), 18, color))
        .into_any_element()
}

fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|word| word.chars().next())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect()
}

/// An inset grouped card, with hairlines between its rows.
fn card(rows: impl IntoIterator<Item = AnyElement>) -> Div {
    div()
        .mx_4()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(px(14.))
        .bg(rgb(PANEL))
        .children(rows.into_iter().enumerate().map(|(index, row)| {
            div()
                .when(index > 0, |row| {
                    // Inset past the leading tile, as in UIKit.
                    row.child(div().ml(px(12. + TILE + 12.)).h(px(1.)).bg(rgb(LINE_SOFT)))
                })
                .child(row)
        }))
}

/// A titled group of results, with an optional action on its heading.
fn section(title: &str, action: Option<impl IntoElement>, body: Div) -> Div {
    div()
        .pb_4()
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(36.))
                .pl_5()
                .pr_2()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT))
                        .child(title.to_owned()),
                )
                .children(action),
        )
        .child(body)
}

/// A centered message filling an empty list.
fn placeholder(title: &str, message: &str) -> Div {
    div()
        .pt(px(72.))
        .px_8()
        .flex()
        .flex_col()
        .items_center()
        .gap_2()
        .child(icon("search", 40, LINE))
        .child(
            div()
                .mt_2()
                .text_center()
                .text_lg()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(TEXT))
                .child(title.to_owned()),
        )
        .when(!message.is_empty(), |page| {
            page.child(
                div()
                    .text_center()
                    .text_sm()
                    .text_color(rgb(MUTED))
                    .child(message.to_owned()),
            )
        })
}

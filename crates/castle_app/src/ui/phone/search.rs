//! The iPhone Search tab finds people, tasks, events, notes and folders
//! across the library.
//!
//! Before anything is typed it suggests recent searches and recently edited
//! notes. While searching, chips above the results narrow them to one kind;
//! "All" shows the best few of each kind in groups.

mod find;
mod return_path;
pub(super) use return_path::SearchPath;

use std::time::Duration;

use castle_runtime::{AppSnapshot, TaskStatus};
use gpui::{
    AnyElement, Context, Div, Entity, Focusable, FontWeight, HighlightStyle, ScrollHandle,
    SharedString, Stateful, StyledText, Window, div, img, prelude::*, px, rgb,
};

use super::{PhoneTab, text_action};
use crate::{
    theme::*,
    ui::{
        CastleApp,
        actions::{OpenSearchResult, SearchNext, SearchPrevious},
        brick::{self, Brick, Place},
        icons::icon,
        tasks::stone::status_tone,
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
const FIELD_HEIGHT: f32 = 46.;
const ROW_HEIGHT: f32 = 66.;
const TILE: f32 = 34.;
const CHIP_HEIGHT: f32 = 44.;

pub(in crate::ui) struct PhoneSearch {
    input: Entity<TextInput>,
    /// The query the results answer.
    query: String,
    /// One kind to show, or every kind.
    scope: Option<Kind>,
    found: Found,
    selected: Option<Target>,
    /// A search is running for `query`.
    pending: bool,
    revision: u64,
    recent: Vec<String>,
    scroll: ScrollHandle,
}

impl PhoneSearch {
    pub(in crate::ui) fn new(brick: Brick, cx: &mut Context<CastleApp>) -> Self {
        let input = cx.new(|cx| {
            let mut input =
                TextInput::new(cx, TextInputKind::ProjectSearch, "People, tasks, notes…")
                    .label("Search project")
                    .fill_width()
                    .with_cursor(Some(brick));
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
            selected: None,
            pending: false,
            revision: 0,
            recent: Vec::new(),
            scroll: ScrollHandle::new(),
        }
    }

    /// Both keyboard navigation and rendering use the very same list.
    /// Include headings in the scroll index, but never let Return open one.
    fn results(&self) -> impl Iterator<Item = (usize, &Hit)> {
        let mut row = 0;
        Kind::ALL
            .into_iter()
            .filter(|kind| self.scope.is_none_or(|scope| scope == *kind))
            .flat_map(move |kind| {
                let hits = self.found.of(kind).take(if self.scope.is_some() {
                    usize::MAX
                } else {
                    PREVIEW
                });
                let start = row + 1;
                let count = self.found.count(kind).min(if self.scope.is_some() {
                    usize::MAX
                } else {
                    PREVIEW
                });
                if count > 0 {
                    row = start + count;
                }
                (start..).zip(hits)
            })
    }

    fn select_first(&mut self) {
        let first = self.results().next().map(|(_, hit)| hit.target.clone());
        self.selected = first;
    }

    fn step(&mut self, offset: isize) {
        let hits: Vec<_> = self.results().collect();
        if hits.is_empty() {
            return;
        }
        let current = hits
            .iter()
            .position(|(_, hit)| self.selected.as_ref() == Some(&hit.target))
            .unwrap_or(0);
        let (row, next) = hits[current.saturating_add_signed(offset).min(hits.len() - 1)];
        self.scroll.scroll_to_item(row);
        self.selected = Some(next.target.clone());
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
        // Edits and background reindexing refresh the same query. Keep
        // its rows and anchor in place until the replacement arrives.
        if query != search.query {
            search.scroll.set_offset(gpui::Point::default());
            search.selected = None;
            search.found = Found::default();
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
                let still_listed = search
                    .results()
                    .any(|(_, hit)| search.selected.as_ref() == Some(&hit.target));
                if !still_listed {
                    search.select_first();
                }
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
            search.select_first();
            search.scroll.set_offset(gpui::Point::default());
            cx.notify();
        }
    }

    fn step_phone_search(&mut self, offset: isize, cx: &mut Context<Self>) {
        if let Some(search) = &mut self.phone_search {
            search.step(offset);
            cx.notify();
        }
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
            .on_action(
                cx.listener(|this, _: &SearchPrevious, _, cx| this.step_phone_search(-1, cx)),
            )
            .on_action(cx.listener(|this, _: &SearchNext, _, cx| this.step_phone_search(1, cx)))
            .on_action(cx.listener(|this, _: &OpenSearchResult, window, cx| {
                if let Some(target) = this
                    .phone_search
                    .as_ref()
                    .and_then(|search| search.selected.clone())
                {
                    this.open_phone_search_hit(target, window, cx);
                }
            }))
            .child(self.phone_bar("Search", cx));
        let Some(search) = &self.phone_search else {
            return page;
        };
        let focused = search.input.focus_handle(cx).is_focused(window);
        let typed = !search.input.read(cx).text().is_empty();
        let searching = !search.query.is_empty();
        let body = if searching {
            self.phone_search_results(search, cx)
        } else {
            vec![
                self.phone_search_suggestions(library, search, cx)
                    .into_any_element(),
            ]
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
                    .flex()
                    .flex_col()
                    .gap(px(brick::GAP))
                    .children(body),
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
            .relative()
            .child(self.brick.stone(None).base(10.))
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
                        .size(px(44.))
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
            .mb(px(brick::GAP))
            .flex()
            .items_center()
            .gap(px(brick::GAP))
            .child(field)
            .when(focused, |row| {
                row.child(
                    self.brick.slab().child(
                        text_action("phone-search-cancel", "Done").on_click(
                            cx.listener(|this, _, window, cx| this.focus_shell(window, cx)),
                        ),
                    ),
                )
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
                    .child(self.brick.stone(None))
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
            let rows = notes.into_iter().enumerate().map(|(index, hit)| {
                self.phone_search_row(("phone-search-edited", index), hit, false, cx)
            });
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

    fn phone_search_results(
        &self,
        search: &PhoneSearch,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if search.found.hits.is_empty() {
            return vec![
                if search.pending {
                    placeholder("Searching…", "")
                } else {
                    placeholder(
                        &format!("No results for “{}”", search.query),
                        "Check the spelling or try a new search.",
                    )
                }
                .into_any_element(),
            ];
        }
        let mut rows = Vec::new();
        let mut section = None;
        for (_, hit) in search.results() {
            let kind = hit.kind;
            if section != Some(kind) {
                section = Some(kind);
                let count = search.found.count(kind);
                let more = (search.scope.is_none() && count > PREVIEW).then(|| {
                    text_action(
                        SharedString::from(format!("phone-search-all-{}", kind.label())),
                        "See All",
                    )
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.scope_phone_search(Some(kind), cx)),
                    )
                });
                rows.push(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_between()
                        .h(px(44.))
                        .px_3()
                        .child(
                            div()
                                .figures()
                                .text_color(rgb(QUIET))
                                .child(format!("{}    {count}", kind.label())),
                        )
                        .children(more)
                        .into_any_element(),
                );
            }
            let id = SharedString::from(format!("phone-result-{:?}", hit.target));
            rows.push(self.phone_search_row(
                id,
                hit.clone(),
                search.selected.as_ref() == Some(&hit.target),
                cx,
            ));
        }
        rows
    }

    fn phone_search_row(
        &self,
        id: impl Into<gpui::ElementId>,
        hit: Hit,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let target = hit.target.clone();
        let place = Place::Choice(format!("result-{target:?}").into());
        let inks = self.brick.inks(&place);
        let done = hit.task_status == Some(TaskStatus::Done);
        let icon_color = hit
            .task_status
            .map_or(inks.body, |status| inks.status(status_tone(status)));
        let title =
            StyledText::new(hit.title.clone()).with_highlights(hit.marks.iter().map(|range| {
                (
                    range.clone(),
                    HighlightStyle {
                        color: Some(rgb(if done { inks.body } else { inks.title }).into()),
                        font_weight: Some(FontWeight::BOLD),
                        ..Default::default()
                    },
                )
            }));
        row_frame(id)
            .child(self.brick.stone(selected.then_some(place)))
            .role(gpui::Role::Button)
            .aria_label(format!("{}, {}", hit.title, hit.detail))
            .h(px(ROW_HEIGHT))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_phone_search_hit(target.clone(), window, cx);
            }))
            .child(leading(&hit, icon_color))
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
                                    .text_color(rgb(if done { inks.faint } else { inks.title }))
                                    .when(done, |title| title.line_through())
                                    .child(title),
                            )
                            .when(!hit.detail.is_empty(), |text| {
                                text.child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .text_color(rgb(inks.body))
                                        .child(hit.detail.clone()),
                                )
                            }),
                    ),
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
                .rounded(brick::CORNER)
                .cursor_pointer()
                .bg(rgb(if selected { BUTTON_HOVER } else { RAISED }))
                .active(|chip| chip.opacity(0.7))
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(if selected { TEXT } else { TEXT_SECONDARY }))
                .child(label)
                .when(total > 0, |chip| {
                    chip.child(
                        div()
                            .text_xs()
                            .text_color(rgb(if selected { TEXT } else { QUIET }))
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
        .flex()
        .gap(px(brick::GAP))
        .children(chips)
}

/// A tappable row inside a card.
fn row_frame(id: impl Into<gpui::ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .flex_none()
        .pl_3()
        .pr_2()
        .flex()
        .items_center()
        .gap_3()
        .cursor_pointer()
        .active(|row| row.bg(rgb(HOVER)))
}

/// A person's photo, or the kind's icon.
fn leading(hit: &Hit, color: u32) -> AnyElement {
    if let Some(path) = hit.avatar.clone() {
        return img(path)
            .flex_none()
            .size(px(TILE))
            .rounded_full()
            .into_any_element();
    }

    let tile = div()
        .flex_none()
        .size(px(TILE))
        .flex()
        .items_center()
        .justify_center();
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

fn card(rows: impl IntoIterator<Item = AnyElement>) -> Div {
    div().flex().flex_col().gap(px(brick::GAP)).children(rows)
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

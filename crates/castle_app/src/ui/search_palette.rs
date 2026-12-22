mod commands;
pub(super) mod diagnostics;
mod results;

use std::time::Duration;

use gpui::{
    Context, Div, Entity, FocusHandle, Focusable, FontWeight, ScrollHandle, Stateful, Window, div,
    prelude::*, px, rgb, rgba,
};

use super::{
    CastleApp,
    actions::{OpenSearchResult, SearchNext, SearchPrevious, ToggleSearchPalette},
    text_input::{TextInput, TextInputKind},
};
use crate::theme::*;
use commands::ActiveAction;
use results::{PaletteTarget, ResultRow};

pub(super) struct SearchPalette {
    input: Entity<TextInput>,
    return_focus: Option<FocusHandle>,
    query: String,
    revision: u64,
    snapshot: Option<u64>,
    comparison_recorded: bool,
    pending: bool,
    rows: Vec<ResultRow>,
    backend: Option<&'static str>,
    selection: usize,
    preferred: Option<PaletteTarget>,
    scroll: ScrollHandle,
    active_action: Option<ActiveAction>,
}

impl SearchPalette {
    fn replace_rows(&mut self, rows: Vec<ResultRow>, selected: Option<PaletteTarget>) {
        let selection = selected
            .and_then(|target| rows.iter().position(|row| row.target == target))
            .unwrap_or(0);
        if selection != self.selection {
            self.scroll.scroll_to_item(selection);
        }
        self.selection = selection;
        self.rows = rows;
    }

    fn selected_target(&self) -> Option<PaletteTarget> {
        self.rows.get(self.selection).map(|row| row.target.clone())
    }
}

impl CastleApp {
    pub(super) fn focus_palette_input(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(palette) = &self.search_palette else {
            return false;
        };
        if let Some(input) = palette
            .active_action
            .as_ref()
            .and_then(ActiveAction::input_entity)
        {
            window.focus(&input.focus_handle(cx), cx);
        } else if palette.active_action.is_none() {
            window.focus(&palette.input.focus_handle(cx), cx);
        }
        true
    }

    pub(super) fn search_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        self.chrome_button("search", "Search")
            .tab_index(0)
            .focus(|style| style.bg(rgb(HOVER)))
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_search_palette(&ToggleSearchPalette, window, cx);
            }))
    }

    pub(super) fn toggle_search_palette(
        &mut self,
        _: &ToggleSearchPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.search_palette.is_some() {
            self.close_search_palette(window, cx);
            return;
        }
        if self.library_state.snapshot().is_none() || self.library_chooser_visible {
            return;
        }
        self.close_ai_chat(window, cx);
        let input = cx.new(|cx| {
            TextInput::new(
                cx,
                TextInputKind::Palette,
                "Search actions, notes, folders, and pages",
            )
        });
        cx.observe(&input, |this, input, cx| {
            if this.search_palette.as_ref().is_some_and(|palette| {
                palette.input == input && palette.query != input.read(cx).text().trim()
            }) {
                this.refresh_palette_search(cx);
            }
        })
        .detach();
        let return_focus = window.focused(cx);
        window.focus(&input.focus_handle(cx), cx);
        self.search_palette = Some(SearchPalette {
            input,
            return_focus,
            query: String::new(),
            revision: 0,
            snapshot: None,
            comparison_recorded: false,
            pending: true,
            rows: Vec::new(),
            backend: None,
            selection: 0,
            preferred: None,
            scroll: ScrollHandle::new(),
            active_action: None,
        });
        self.refresh_palette_search(cx);
    }

    pub(super) fn close_search_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .search_palette
            .as_ref()
            .and_then(|palette| palette.active_action.as_ref())
            .is_some_and(ActiveAction::is_busy)
        {
            return;
        }
        if let Some(palette) = self.search_palette.take() {
            if let Some(return_focus) = palette.return_focus {
                window.focus(&return_focus, cx);
            } else {
                self.focus_shell(window, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn refresh_palette_search(&mut self, cx: &mut Context<Self>) {
        let Some(palette) = &mut self.search_palette else {
            return;
        };
        if palette.active_action.is_some() {
            return;
        }
        let Some(library) = self.library_state.snapshot().cloned() else {
            return;
        };
        let Some(client) = self.client.clone() else {
            return;
        };
        let query = palette.input.read(cx).text().trim();
        let same_snapshot =
            palette.snapshot.replace(library.sequence()) == Some(library.sequence());
        let refinement = same_snapshot && query.starts_with(&palette.query) && !query.is_empty();
        if palette.query != query {
            palette.comparison_recorded = false;
            palette.query = query.to_owned();
        }
        palette.revision += 1;
        palette.pending = true;

        let selected = palette
            .preferred
            .clone()
            .or_else(|| palette.selected_target());
        palette.preferred = if refinement { selected.clone() } else { None };
        let input_id = palette.input.entity_id();
        let revision = palette.revision;
        let query = palette.query.clone();
        let mut actions = self.palette_action_rows(&library, &query);
        if let Some(palette) = &mut self.search_palette {
            if refinement {
                let normalized = castle_runtime::normalize_search_text(&query);
                actions.extend(palette.rows.drain(..).filter(|row| {
                    let text = castle_runtime::normalize_search_text(&format!(
                        "{} {}",
                        row.label, row.detail
                    ));
                    matches!(row.target, PaletteTarget::Route(_))
                        && normalized
                            .split_whitespace()
                            .all(|word| text.contains(word))
                }));
            }
            palette.replace_rows(actions, selected);
        }
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            if !query.is_empty() {
                background.timer(Duration::from_millis(140)).await;
            }
            let current = this
                .update(&mut *cx, |this, _| {
                    this.search_palette.as_ref().is_some_and(|palette| {
                        palette.input.entity_id() == input_id && palette.revision == revision
                    })
                })
                .unwrap_or(false);
            if !current {
                return;
            }
            let results = background
                .spawn(async move { results::find(&client, &library, &query) })
                .await;
            let _ = this.update(&mut *cx, |this, cx| {
                let Some(palette) = this.search_palette.as_mut().filter(|palette| {
                    palette.input.entity_id() == input_id && palette.revision == revision
                }) else {
                    return;
                };
                palette.pending = false;
                let selected = palette
                    .preferred
                    .take()
                    .or_else(|| palette.selected_target());
                let mut rows = std::mem::take(&mut palette.rows);
                rows.retain(|row| matches!(row.target, PaletteTarget::Action(_)));
                for row in results.rows {
                    if !rows.iter().any(|known| known.target == row.target) {
                        rows.push(row);
                    }
                }
                palette.replace_rows(rows, selected);
                palette.backend = results.backend;
                if !palette.comparison_recorded
                    && let Some(comparison) = results.comparison
                {
                    this.search_diagnostics.record(comparison);
                    palette.comparison_recorded = true;
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn step_search_selection(&mut self, offset: isize, cx: &mut Context<Self>) {
        let Some(palette) = &mut self.search_palette else {
            return;
        };
        if palette.active_action.is_some() {
            return;
        }
        let count = palette.rows.len();
        if count == 0 {
            return;
        }
        palette.selection =
            (palette.selection as isize + offset).rem_euclid(count as isize) as usize;
        palette.preferred = palette.selected_target();
        palette.scroll.scroll_to_item(palette.selection);
        cx.notify();
    }

    pub(super) fn select_previous_search_result(
        &mut self,
        _: &SearchPrevious,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_search_selection(-1, cx);
    }

    pub(super) fn select_next_search_result(
        &mut self,
        _: &SearchNext,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_search_selection(1, cx);
    }

    pub(super) fn open_search_result(
        &mut self,
        _: &OpenSearchResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .search_palette
            .as_ref()
            .is_some_and(|palette| palette.active_action.is_some())
        {
            self.execute_palette_action(window, cx);
            return;
        }
        if let Some(target) = self
            .search_palette
            .as_ref()
            .and_then(SearchPalette::selected_target)
        {
            self.choose_search_result(target, window, cx);
        }
    }

    fn choose_search_result(
        &mut self,
        target: PaletteTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let route = match target {
            PaletteTarget::Route(route) => route,
            PaletteTarget::Action(action) => {
                self.select_palette_action(action, window, cx);
                return;
            }
        };
        let previous = self.route.clone();
        self.close_search_palette(window, cx);
        self.navigate(route, cx);
        if self.route != previous {
            self.focus_shell(window, cx);
        }
    }

    pub(super) fn render_search_palette(
        &self,
        palette: &SearchPalette,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_start()
            .pt_16()
            .child(
                div()
                    .id("search-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(rgba(0x000000b8))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.close_search_palette(window, cx)),
                    ),
            )
            .child(
                div()
                    .id("search-palette")
                    .key_context("CastlePalette")
                    .occlude()
                    .w(px(720.0))
                    .max_w(gpui::relative(0.94))
                    .max_h(gpui::relative(0.85))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .shadow_xl()
                    .border_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(NAV))
                    .when_some(palette.active_action.as_ref(), |menu, active| {
                        menu.child(self.render_active_palette_action(active, cx))
                    })
                    .when(palette.active_action.is_none(), |menu| {
                        menu.child(palette.input.clone())
                            .when(palette.pending && palette.rows.is_empty(), |menu| {
                                menu.child(
                                    div()
                                        .p_4()
                                        .text_sm()
                                        .text_color(rgb(MUTED))
                                        .child("Loading results…"),
                                )
                            })
                            .when(!palette.pending && palette.rows.is_empty(), |menu| {
                                menu.child(
                                    div()
                                        .p_4()
                                        .text_sm()
                                        .text_color(rgb(MUTED))
                                        .child("No matching actions, pages, folders, or notes."),
                                )
                            })
                            .child(
                                div()
                                    .id("search-results")
                                    .p_2()
                                    .max_h(px(420.0))
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .track_scroll(&palette.scroll)
                                    .children(palette.rows.iter().enumerate().map(
                                        |(index, row)| {
                                            let target = row.target.clone();
                                            div()
                                                .id(("search-result", index))
                                                .min_h(px(44.))
                                                .border_1()
                                                .border_color(rgb(if palette.selection == index {
                                                    LINE
                                                } else {
                                                    NAV
                                                }))
                                                .cursor_pointer()
                                                .px_4()
                                                .py_2()
                                                .bg(rgb(if palette.selection == index {
                                                    ACTIVE
                                                } else {
                                                    NAV
                                                }))
                                                .hover(|style| style.bg(rgb(HOVER)))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.choose_search_result(
                                                            target.clone(),
                                                            window,
                                                            cx,
                                                        )
                                                    },
                                                ))
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .text_size(px(13.))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .child(row.label.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .text_xs()
                                                        .text_color(rgb(MUTED))
                                                        .child(row.detail.clone()),
                                                )
                                        },
                                    )),
                            )
                            .when_some(palette.backend, |menu, label| {
                                menu.child(
                                    div()
                                        .px_4()
                                        .pt_2()
                                        .text_xs()
                                        .text_color(rgb(MUTED))
                                        .child(label),
                                )
                            })
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use castle_app::SessionLauncher;
    use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
    use std::{fs, path::Path};

    #[gpui::test]
    fn refining_search_keeps_the_highlight_and_return_opens_it(cx: &mut gpui::TestAppContext) {
        let temp = tempfile::tempdir().unwrap();
        let library = temp.path().join("library");
        let cache = temp.path().join("cache");
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        fs::create_dir_all(library.join("notes")).unwrap();
        for title in ["Cobalt blue", "Cobalt green", "Copper wire"] {
            fs::write(
                library.join(format!("notes/{title}.md")),
                format!("# {title}\n"),
            )
            .unwrap();
        }
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            crate::ui::import_test_project(&library),
            &repo,
            &cache,
        ));
        let ready = loop {
            let event = events.recv_timeout(Duration::from_secs(30)).unwrap();
            if matches!(event, RuntimeEvent::LibraryReady { .. }) {
                break event;
            }
        };
        cx.update(crate::theme::init_kit);
        cx.update(crate::ui::bind_keys);
        let clock = cx.background_executor.clone();
        let (app, cx) = cx.add_window_view(|window, cx| {
            let mut app =
                CastleApp::new(SessionLauncher::new(&repo, cache), Ok(vec![]), Ok(None), cx);
            app.library_state.activate(session.epoch());
            app.library_state.apply(ready);
            app.library_chooser_visible = false;
            app.client = Some(session.client());
            app.toggle_search_palette(&ToggleSearchPalette, window, cx);
            app
        });
        let set_query = |query: &str, cx: &mut gpui::VisualTestContext| {
            let input = cx.read(|cx| app.read(cx).search_palette.as_ref().unwrap().input.clone());
            input.update(cx, |input, cx| input.set_text_at_end(query, cx));
            cx.run_until_parked();
        };
        set_query("cob", cx);
        clock.advance_clock(Duration::from_millis(150));
        cx.run_until_parked();
        cx.simulate_keystrokes("down");
        let highlighted = |cx: &gpui::VisualTestContext| {
            cx.read(|cx| {
                let palette = app.read(cx).search_palette.as_ref().unwrap();
                palette.selected_target().unwrap()
            })
        };
        let PaletteTarget::Route(expected) = highlighted(cx) else {
            panic!("expected a note");
        };
        set_query("coba", cx);
        set_query("cobalt", cx);
        assert!(matches!(highlighted(cx), PaletteTarget::Route(route) if route == expected));
        clock.advance_clock(Duration::from_millis(150));
        cx.run_until_parked();
        assert!(matches!(highlighted(cx), PaletteTarget::Route(route) if route == expected));
        cx.simulate_keystrokes("enter");
        cx.read(|cx| assert_eq!(app.read(cx).route, expected));
    }
}

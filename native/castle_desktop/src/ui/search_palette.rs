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
    comparison_recorded: bool,
    pending: bool,
    rows: Vec<ResultRow>,
    backend: Option<&'static str>,
    selection: usize,
    scroll: ScrollHandle,
    active_action: Option<ActiveAction>,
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
            comparison_recorded: false,
            pending: true,
            rows: Vec::new(),
            backend: None,
            selection: 0,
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
        if palette.query != query {
            palette.comparison_recorded = false;
            palette.query = query.to_owned();
        }
        palette.revision += 1;
        palette.pending = true;
        palette.backend = None;
        palette.rows.clear();
        palette.selection = 0;
        palette.scroll = ScrollHandle::new();
        let input_id = palette.input.entity_id();
        let revision = palette.revision;
        let query = palette.query.clone();
        let actions = self.palette_action_rows(&library, &query);
        if let Some(palette) = &mut self.search_palette {
            palette.rows = actions;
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
                palette.rows.extend(results.rows);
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
        if let Some(selection) = self
            .search_palette
            .as_ref()
            .map(|palette| palette.selection)
        {
            self.choose_search_result(selection, window, cx);
        }
    }

    fn choose_search_result(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self
            .search_palette
            .as_ref()
            .and_then(|palette| palette.rows.get(index))
            .map(|row| row.target.clone())
        else {
            return;
        };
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
                            .when(palette.pending, |menu| {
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
                                                        this.choose_search_result(index, window, cx)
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
                    }),
            )
    }
}

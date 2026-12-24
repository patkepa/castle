mod commands;
pub(super) mod diagnostics;
mod projects;
mod results;

use std::time::Duration;

use gpui::{
    Context, Div, Entity, FocusHandle, Focusable, FontWeight, HighlightStyle, ScrollHandle,
    StyledText, Window, div, prelude::*, px, rgb, rgba,
};

use gpui_kit::component::input::{Enter, Input, InputEvent, InputState, MoveDown, MoveUp};

use super::{
    CastleApp,
    actions::{OpenSearchResult, ToggleSearchPalette},
    controls::{button, icon_button},
    icons::{icon, row_icon},
    motion::POPOVER,
    preview::marks,
};
use crate::{route::Route, theme::*};
use commands::{ActiveAction, PaletteAction};
use projects::{PROJECT_PROMPT, ProjectStep};
use results::{PaletteTarget, ResultRow};

const SEARCH_PROMPT: &str = "Search actions, notes, folders, and pages";

pub(super) struct SearchPalette {
    input: Entity<InputState>,
    return_focus: Option<FocusHandle>,
    query: String,
    revision: u64,
    snapshot: Option<u64>,
    comparison_recorded: bool,
    pending: bool,
    show_progress: bool,
    rows: Vec<ResultRow>,
    /// Visible only during debounce, with no keyboard, pointer or accessibility actions.
    previous_rows: Vec<ResultRow>,
    backend: Option<&'static str>,
    selection: usize,
    preferred: Option<PaletteTarget>,
    scroll: ScrollHandle,
    active_action: Option<ActiveAction>,
    /// The project list, while it stands in for the search results.
    projects: Option<ProjectStep>,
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

    fn displayed_rows(&self) -> &[ResultRow] {
        if self.pending && !self.show_progress && self.rows.is_empty() {
            &self.previous_rows
        } else {
            &self.rows
        }
    }

    /// Whether a divider goes above this row, between actions and the rest.
    fn starts_group(&self, index: usize) -> bool {
        let rows = self.displayed_rows();
        index > 0 && rows[index].is_action() != rows[index - 1].is_action()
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
            let input = palette
                .projects
                .as_ref()
                .map_or(&palette.input, |step| &step.input);
            window.focus(&input.focus_handle(cx), cx);
        }
        true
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
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(SEARCH_PROMPT));
        cx.subscribe(&input, |this, input, event, cx| {
            if matches!(event, InputEvent::Change)
                && this.search_palette.as_ref().is_some_and(|palette| {
                    palette.input == input && palette.query != input.read(cx).value().trim()
                })
            {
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
            show_progress: false,
            rows: Vec::new(),
            previous_rows: Vec::new(),
            backend: None,
            selection: 0,
            preferred: None,
            scroll: ScrollHandle::new(),
            active_action: None,
            projects: None,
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
        if palette.active_action.is_some() || palette.projects.is_some() {
            return;
        }
        let Some(library) = self.library_state.snapshot().cloned() else {
            return;
        };
        let Some(client) = self.client.clone() else {
            return;
        };
        let text = palette.input.read(cx).value();
        let query = text.trim();
        let same_snapshot =
            palette.snapshot.replace(library.sequence()) == Some(library.sequence());
        let refinement = same_snapshot && query.starts_with(&palette.query) && !query.is_empty();
        if palette.query != query {
            palette.comparison_recorded = false;
            palette.query = query.to_owned();
        }
        palette.revision += 1;
        if !palette.pending {
            palette.previous_rows.clone_from(&palette.rows);
        }
        palette.pending = true;
        palette.show_progress = false;
        palette.backend = None;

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
                    !row.is_action()
                        && normalized
                            .split_whitespace()
                            .all(|word| text.contains(word))
                }));
            }
            palette.replace_rows(actions, selected);
        }
        // Short searches finish without flashing a busy indicator. A new
        // query, project step or reopened palette invalidates this timer.
        let delay = cx.background_executor().timer(Duration::from_millis(200));
        cx.spawn(async move |this, cx| {
            delay.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(palette) = this.search_palette.as_mut()
                    && palette.input.entity_id() == input_id
                    && palette.revision == revision
                    && palette.pending
                {
                    palette.show_progress = true;
                    cx.notify();
                }
            });
        })
        .detach();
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
                palette.previous_rows.clear();
                palette.show_progress = false;
                let selected = palette
                    .preferred
                    .take()
                    .or_else(|| palette.selected_target());
                let mut rows = std::mem::take(&mut palette.rows);
                rows.retain(ResultRow::is_action);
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
        let passage = match (&target, self.search_palette.as_ref()) {
            (PaletteTarget::Route(Route::Note(id)), Some(palette)) if !palette.query.is_empty() => {
                self.library_state
                    .snapshot()
                    .and_then(|library| library.note_by_id(id))
                    .and_then(|note| {
                        let title = castle_runtime::normalize_search_text(&note.title);
                        let body = palette
                            .query
                            .split_whitespace()
                            .filter(|word| {
                                !title.contains(&castle_runtime::normalize_search_text(word))
                            })
                            .collect::<Vec<_>>()
                            .join(" ");
                        (!body.is_empty()).then_some(body)
                    })
            }
            _ => None,
        };
        if !matches!(target, PaletteTarget::Action(_)) {
            self.close_search_palette(window, cx);
        }
        match target {
            PaletteTarget::Action(action) => self.select_palette_action(action, window, cx),
            PaletteTarget::Route(route) => {
                self.follow_reader_route(route.clone(), None, window, cx);
                if self.route == route
                    && let Some(query) = passage
                {
                    self.reveal_search_passage(query, cx);
                }
            }
            PaletteTarget::Task(id) => self.show_task_in_tasks(&id, window, cx),
            PaletteTarget::Person(id) => {
                self.follow_reader_route(Route::RelationshipGraph, None, window, cx);
                if self.route == Route::RelationshipGraph {
                    self.open_person_profile(&id, cx);
                }
            }
            PaletteTarget::Project { current: true, .. } => {}
            PaletteTarget::Project { path, .. } => self.begin_library_switch(path, cx),
        }
    }

    pub(super) fn render_search_palette(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let open = self.search_palette.is_some();
        if self.search_reveal.advance(
            POPOVER,
            open,
            cx.reduce_motion() || self.library_chooser_visible || self.chat_visible(),
            cx.background_executor().now(),
        ) {
            window.request_animation_frame();
        }
        let shown = self.search_reveal.shown();
        if !open && shown == 0. {
            return None;
        }
        // Dismiss the input and results immediately so that the fading
        // backdrop can't catch a keystroke or click meant for the page.
        let layer = div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_start()
            .pt_16()
            .child(
                div()
                    .id("search-backdrop")
                    .debug_selector(|| "search-backdrop".into())
                    .absolute()
                    .inset_0()
                    .bg(rgba((184. * shown).round() as u32))
                    .when(open, |backdrop| {
                        backdrop.occlude().on_click(
                            cx.listener(|this, _, window, cx| {
                                this.close_search_palette(window, cx)
                            }),
                        )
                    }),
            );
        let Some(palette) = self.search_palette.as_ref() else {
            return Some(layer);
        };
        let held_height = palette.scroll.bounds().size.height;
        let normalized = castle_runtime::normalize_search_text(&palette.query);
        let tokens: Vec<_> = normalized.split_whitespace().collect();
        let scale = 0.98 + 0.02 * shown;
        Some(
            layer.child(
                div()
                    .id("search-palette")
                    .debug_selector(|| "search-palette".into())
                    .key_context("CastlePalette")
                    .occlude()
                    .opacity(shown)
                    .mt(px(6. * (1. - shown)))
                    .w(px(720. * scale))
                    .max_w(gpui::relative(0.94 * scale))
                    .max_h(gpui::relative(0.85 * scale))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded_lg()
                    .shadow_xl()
                    .border_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(NAV))
                    .when_some(palette.active_action.as_ref(), |menu, active| {
                        menu.child(self.render_active_palette_action(active, cx))
                    })
                    .when(palette.active_action.is_none(), |menu| {
                        menu.child(
                            div()
                                .key_context("CastleTextInput")
                                .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                                    cx.stop_propagation();
                                    this.step_search_selection(-1, cx);
                                }))
                                .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                                    cx.stop_propagation();
                                    this.step_search_selection(1, cx);
                                }))
                                .on_action(cx.listener(|this, _: &Enter, window, cx| {
                                    this.open_search_result(&OpenSearchResult, window, cx);
                                }))
                                .child(self.palette_input(palette, cx)),
                        )
                        .child(
                            div()
                                .id("search-results")
                                .role(gpui::Role::ListBox)
                                .aria_label(if palette.projects.is_some() {
                                    "Projects"
                                } else {
                                    "Search results"
                                })
                                .p_2()
                                // Keep the last viewport through the debounce. Only
                                // live matches remain clickable or reachable by Enter.
                                .when(palette.pending && held_height > px(0.), |list| {
                                    list.h(held_height)
                                })
                                .max_h(px(560.0))
                                .min_h_0()
                                .overflow_y_scroll()
                                .track_scroll(&palette.scroll)
                                .when(palette.rows.is_empty() && !palette.pending, |list| {
                                    list.child(self.empty_palette(palette, cx))
                                })
                                .children(palette.displayed_rows().iter().enumerate().map(
                                    |(index, row)| {
                                        // The divider belongs to the row below it, so
                                        // scrolling to a row by its index still works.
                                        div()
                                            .when(palette.starts_group(index), |group| {
                                                group
                                                    .mt_2()
                                                    .pt_2()
                                                    .border_t_1()
                                                    .border_color(rgb(LINE))
                                            })
                                            .child(
                                                self.palette_row(palette, index, row, &tokens, cx),
                                            )
                                    },
                                ))
                                .when(palette.show_progress, |list| {
                                    list.child(
                                        div()
                                            .p_3()
                                            .text_sm()
                                            .text_color(rgb(MUTED))
                                            .child("Searching…"),
                                    )
                                }),
                        )
                        .when_some(palette.backend, |menu, label| {
                            menu.child(
                                div()
                                    .px_4()
                                    .py_2()
                                    .text_xs()
                                    .text_color(rgb(MUTED))
                                    .child(label),
                            )
                        })
                    }),
            ),
        )
    }

    fn empty_palette(&self, palette: &SearchPalette, cx: &mut Context<Self>) -> Div {
        let input = palette
            .projects
            .as_ref()
            .map_or(&palette.input, |step| &step.input)
            .clone();
        let query = input.read(cx).value();
        div()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .py_2()
            .text_sm()
            .text_color(rgb(MUTED))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .child(format!("No results for “{}”", query.trim())),
            )
            .child(
                button("clear-search-palette", "Clear").on_click(cx.listener(
                    move |this, _, window, cx| {
                        input.update(cx, |input, cx| input.set_value("", window, cx));
                        window.focus(&input.focus_handle(cx), cx);
                        if this
                            .search_palette
                            .as_ref()
                            .is_some_and(|palette| palette.projects.is_some())
                        {
                            this.refresh_project_rows(cx);
                        } else {
                            this.refresh_palette_search(cx);
                        }
                    },
                )),
            )
    }

    fn palette_input(&self, palette: &SearchPalette, cx: &mut Context<Self>) -> Input {
        let Some(step) = &palette.projects else {
            return Input::new(&palette.input)
                .id("search-palette-input")
                .aria_label(SEARCH_PROMPT)
                .h(px(40.))
                .bg(rgb(PANEL));
        };
        Input::new(&step.input)
            .id("project-step-input")
            .aria_label(PROJECT_PROMPT)
            .h(px(40.))
            .bg(rgb(PANEL))
            .prefix(
                icon_button("leave-projects", "chevron-left", "Back to search", false).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.leave_project_step(window, cx);
                    }),
                ),
            )
    }

    fn palette_row(
        &self,
        palette: &SearchPalette,
        index: usize,
        row: &ResultRow,
        tokens: &[&str],
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let live = !palette.rows.is_empty();
        let selected = live && palette.selection == index;
        let current = matches!(row.target, PaletteTarget::Project { current: true, .. });
        let opens_step = row.target == PaletteTarget::Action(PaletteAction::SwitchProject);
        let target = row.target.clone();
        let detail = !row.detail.is_empty()
            && (!row.is_action()
                || matches!(
                    target,
                    PaletteTarget::Action(
                        PaletteAction::NewFolderNote { .. } | PaletteAction::ProjectOptions
                    )
                ));
        let tokens = if !live || palette.projects.is_some() {
            &[][..]
        } else {
            tokens
        };
        div()
            .id((
                if live {
                    "search-result"
                } else {
                    "previous-result"
                },
                index,
            ))
            .when(!live, |item| item.opacity(0.35))
            .when(live, |item| {
                item.role(gpui::Role::ListBoxOption)
                    .aria_label(row.label.clone())
                    .aria_description(if current {
                        format!("Current project, {}", row.detail)
                    } else {
                        row.detail.clone()
                    })
                    .aria_selected(selected)
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(HOVER)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose_search_result(target.clone(), window, cx)
                    }))
            })
            .min_h(px(40.))
            .rounded_md()
            .flex()
            .items_center()
            .gap_3()
            .border_1()
            .border_color(rgb(if selected { LINE } else { NAV }))
            .px_4()
            .py_2()
            .bg(rgb(if selected { ACTIVE } else { NAV }))
            .child(row_icon(
                if current {
                    self.project_icon().glyph()
                } else {
                    &row.icon
                },
                if row.is_action() { ACCENT_HOVER } else { MUTED },
            ))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(matched_text(&row.label, tokens, false)),
                    )
                    .when(detail, |line| {
                        line.child(
                            div()
                                .truncate()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .child(matched_text(&row.detail, tokens, true)),
                        )
                    }),
            )
            .when(
                row.target == PaletteTarget::Action(PaletteAction::CreateEvent),
                |item| {
                    item.child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(row.detail.clone()),
                    )
                },
            )
            .when(
                row.target == PaletteTarget::Action(PaletteAction::ToggleSidebar),
                |row| row.child(div().text_xs().text_color(rgb(MUTED)).child("⌘B")),
            )
            .when(current, |row| {
                row.child(div().text_xs().text_color(rgb(MUTED)).child("Current"))
                    .child(icon("tick", 16, MUTED))
            })
            .when(opens_step, |row| {
                row.child(icon("chevron-right", 16, MUTED))
            })
    }
}

/// Keep a late body match visible even when the row is truncated.
fn matched_text(text: &str, tokens: &[&str], passage: bool) -> StyledText {
    let ranges = marks(text, tokens);
    let start = ranges
        .first()
        .filter(|_| passage)
        .and_then(|range| {
            text[..range.start]
                .char_indices()
                .rev()
                .skip(32)
                .find(|(_, ch)| ch.is_whitespace())
                .map(|(i, _)| i)
        })
        .filter(|start| *start > "…".len())
        .unwrap_or(0);
    let (label, shift) = if start > 0 {
        (format!("…{}", &text[start..]), start - "…".len())
    } else {
        (text.to_owned(), 0)
    };
    StyledText::new(label).with_highlights(ranges.into_iter().map(|range| {
        (
            range.start - shift..range.end - shift,
            HighlightStyle {
                color: Some(rgb(if passage { TEXT } else { ACCENT_HOVER }).into()),
                font_weight: Some(FontWeight::BOLD),
                ..Default::default()
            },
        )
    }))
}

#[cfg(test)]
mod tests;

mod commands;
mod projects;
mod results;
mod view;

use std::time::Duration;

use gpui::{Context, Entity, FocusHandle, Focusable, ScrollHandle, Window, prelude::*};

use gpui_kit::component::input::{InputEvent, InputState};

use super::{
    CastleApp,
    actions::{OpenSearchResult, ToggleSearchPalette},
};
use crate::route::Route;
use commands::ActiveAction;
use projects::ProjectStep;
use results::{Group, PaletteTarget, ResultRow};
pub(super) use view::{Host, Unfolding};

pub(super) const SEARCH_PROMPT: &str = "Switch apps, search or run a command";

pub(super) struct SearchPalette {
    input: Entity<InputState>,
    return_focus: Option<FocusHandle>,
    query: String,
    revision: u64,
    snapshot: Option<u64>,
    pending: bool,
    show_progress: bool,
    rows: Vec<ResultRow>,
    /// Visible only during debounce, with no keyboard, pointer or accessibility actions.
    previous_rows: Vec<ResultRow>,
    backend: Option<&'static str>,
    selection: usize,
    /// An explicit choice to keep while the user narrows the search.
    preferred: Option<PaletteTarget>,
    scroll: ScrollHandle,
    active_action: Option<ActiveAction>,
    /// The project list, while it stands in for the search results.
    projects: Option<ProjectStep>,
}

impl SearchPalette {
    fn replace_rows(&mut self, rows: Vec<ResultRow>, selected: Option<PaletteTarget>) {
        let selection =
            selected.and_then(|target| rows.iter().position(|row| row.target == target));
        if selection.is_none() && !self.pending {
            self.preferred = None;
        }
        let selection = selection.unwrap_or(0);
        if selection != self.selection {
            self.scroll.scroll_to_item(selection);
        }
        self.selection = selection;
        self.rows = rows;
    }

    fn selected_target(&self) -> Option<PaletteTarget> {
        self.rows.get(self.selection).map(|row| row.target.clone())
    }

    fn selection_to_restore(&self) -> Option<PaletteTarget> {
        self.preferred.clone().or_else(|| self.selected_target())
    }

    fn displayed_rows(&self) -> &[ResultRow] {
        if self.pending && !self.show_progress && self.rows.is_empty() {
            &self.previous_rows
        } else {
            &self.rows
        }
    }

    /// Whether to leave space between this group and the previous one.
    fn starts_group(&self, index: usize) -> bool {
        let rows = self.displayed_rows();
        index > 0 && rows[index].group() != rows[index - 1].group()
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
        self.run_palette_search(true, cx);
    }

    pub(super) fn rank_palette_results(&mut self, cx: &mut Context<Self>) {
        if self.search_palette.as_ref().is_some_and(|palette| {
            !palette.query.is_empty() && (palette.pending || palette.backend.is_some())
        }) {
            self.run_palette_search(false, cx);
        }
    }

    fn run_palette_search(&mut self, debounce: bool, cx: &mut Context<Self>) {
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
        // While typing, follow the best match unless the user chose a row.
        // Refreshing the same search should keep the highlight in place.
        let selected = if palette.query == query {
            palette.selection_to_restore()
        } else {
            if !refinement || palette.query.is_empty() {
                palette.preferred = None;
            }
            palette.query = query.to_owned();
            palette.preferred.clone()
        };
        palette.revision += 1;
        if !palette.pending {
            palette.previous_rows.clone_from(&palette.rows);
        }
        palette.pending = true;
        palette.show_progress = false;
        palette.backend = None;

        let input_id = palette.input.entity_id();
        let revision = palette.revision;
        let query = palette.query.clone();
        let mut rows = results::suggestions(&query, self.palette_action_rows(&library, &query));
        if let Some(palette) = &mut self.search_palette {
            if refinement {
                let normalized = castle_runtime::normalize_search_text(&query);
                rows.extend(palette.rows.drain(..).filter(|row| {
                    if row.group() != Group::Results {
                        return false;
                    }
                    let text = castle_runtime::normalize_search_text(&format!(
                        "{} {} {}",
                        row.label, row.about, row.detail
                    ));
                    normalized
                        .split_whitespace()
                        .all(|word| text.contains(word))
                }));
            }
            palette.replace_rows(rows, selected);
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
            if debounce && !query.is_empty() {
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
                let selected = palette.selection_to_restore();
                let mut rows = std::mem::take(&mut palette.rows);
                rows.retain(|row| row.group() != Group::Results);
                for row in results.rows {
                    if !rows.iter().any(|known| known.target == row.target) {
                        rows.push(row);
                    }
                }
                palette.replace_rows(rows, selected);
                palette.backend = results.backend;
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
            PaletteTarget::App(app) => {
                if self.on_phone() {
                    self.select_phone_tab(super::phone::PhoneTab::for_route(&app.start_page()), cx);
                    self.focus_shell(window, cx);
                } else {
                    self.open_app(app, window, cx);
                }
            }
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
}

#[cfg(test)]
mod tests;

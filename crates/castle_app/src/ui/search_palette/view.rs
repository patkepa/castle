//! The search. It unfolds from its stone in the top bar, whose words turn into
//! the search field.

use std::{cell::Cell, rc::Rc};

use gpui::{
    AnyElement, BoxShadow, Corners, Div, FontWeight, HighlightStyle, SpringConfig, Stateful,
    StyledText, black, canvas, div, rgb, rgba,
};
use gpui::{Bounds, Pixels, point, px};
use gpui_kit::{
    base::StyledExt,
    component::{
        button::Button,
        input::{Enter, Input, MoveDown, MoveUp},
    },
};

use super::{commands::ActiveAction, projects::PROJECT_PROMPT, *};
use crate::{
    theme::*,
    ui::{
        brick::{self, Inks, Place},
        controls::{button, stone_button},
        elastic::ElasticScrollExt,
        icons::{self, glyph},
        motion::{POPOVER, Reveal},
        panel,
        preview::marks,
    },
};

/// The space around the results, and between the words and a result's edge.
const INSET: f32 = 5.;
const WORDS: f32 = 11.;
const ROW_CORNER: Pixels = px(5.);
/// How wide it is at least, even if its stone only has room for an icon.
const MIN_WIDTH: f32 = 480.;
/// How high the results can get before they scroll.
const MAX_HEIGHT: f32 = 560.;
const UNFOLD: SpringConfig = SpringConfig::new(729., 54., 1.);
const FOLD: SpringConfig = SpringConfig::new(1156., 68., 1.);

/// Where the search opens.
#[derive(Clone, Copy, PartialEq)]
pub(in crate::ui) enum Host {
    /// From its stone in the top bar. The stone either has words on it or only
    /// has room for an icon.
    Stone { wide: bool },
    /// Over the page, where there is no top bar.
    Page,
}

/// How far the search has unfolded. This outlives the palette, which folds
/// back without its contents.
#[derive(Default)]
pub(in crate::ui) struct Unfolding {
    height: Reveal,
    /// Width of the button under the palette, even while the button is hidden.
    stone: Rc<Cell<Pixels>>,
    /// How high everything below the search field is when nothing cuts it off.
    full: Rc<Cell<Pixels>>,
}

impl Unfolding {
    pub(in crate::ui) fn measure_stone(&self) -> impl IntoElement + use<> {
        let stone = self.stone.clone();
        canvas(
            move |bounds, _, _| stone.set(bounds.size.width),
            |_, _, _, _| (),
        )
        .absolute()
        .inset_0()
    }
}

impl CastleApp {
    /// Takes the next step of opening or closing.
    pub(in crate::ui) fn animate_search(&mut self, window: &Window, cx: &Context<Self>) {
        let open = self.search_palette.is_some();
        let snap = cx.reduce_motion() || self.library_chooser_visible;
        let now = cx.background_executor().now();
        let fades = self.search_reveal.advance(POPOVER, open, snap, now);
        let unfolding = &mut self.search_unfolding;
        let (config, height) = if open {
            (UNFOLD, f32::from(unfolding.full.get()))
        } else {
            (FOLD, 0.)
        };
        let unfolds = unfolding.height.follow(config, height, 0.5, snap, now);
        if fades || unfolds {
            window.request_animation_frame();
        }
    }

    /// Whether there is anything of the search to see, even while it closes.
    pub(in crate::ui) fn search_shows(&self) -> bool {
        self.search_palette.is_some()
            || self.search_reveal.shown() > 0.
            || self.search_unfolding.height.position() > 0.
    }

    /// Lies over the window while the search is open and closes it with a
    /// click. Without a top bar, the search itself is on it too.
    pub(in crate::ui) fn search_layer(
        &self,
        in_bar: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if !self.search_shows() {
            return None;
        }
        // Dismiss the input and results immediately so that the fading
        // backdrop can't catch a keystroke or click meant for the page.
        let backdrop = div()
            .id("search-backdrop")
            .debug_selector(|| "search-backdrop".into())
            .absolute()
            .inset_0()
            .when(self.search_palette.is_some(), |backdrop| {
                backdrop.occlude().on_click(
                    cx.listener(|this, _, window, cx| this.close_search_palette(window, cx)),
                )
            });
        let layer = div().absolute().inset_0();
        Some(if in_bar {
            layer.child(backdrop)
        } else {
            layer
                .flex()
                .justify_center()
                .items_start()
                .pt_16()
                .child(backdrop.children(self.search_dimming()))
                .children(self.search_panel(Host::Page, window, cx))
                .child(self.brick.flight())
        })
    }

    /// Darkens the page behind the search.
    pub(in crate::ui) fn search_dimming(&self) -> Option<Div> {
        let shown = self.search_reveal.shown();
        let dimmed = (DIMMED_PAGE & 0xff) as f32 * shown;
        (shown > 0.).then(|| div().absolute().inset_0().bg(rgba(dimmed.round() as u32)))
    }

    /// The search, or an empty rest of it that folds back into its stone.
    pub(in crate::ui) fn search_panel(
        &self,
        host: Host,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !self.search_shows() {
            return None;
        }
        let shown = self.search_reveal.shown();
        let height = self.metrics().course + px(self.search_unfolding.height.position());
        let corners = Corners {
            bottom_left: panel::FLOAT_CORNER,
            bottom_right: panel::FLOAT_CORNER,
            ..Corners::all(brick::CORNER)
        };
        let shade = BoxShadow::new(px(0.), px(30.), black().opacity(shown))
            .blur_radius(px(70.))
            .spread_radius(px(10.));
        let view = window.fully_visible_bounds().size.width - px(2. * brick::GAP);
        let minimum = view.clamp(px(0.), px(MIN_WIDTH));
        let surface = div()
            .id("search-palette")
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(rgb(RAISED))
            .corner_radii(corners)
            .shadow(vec![shade, panel::edge()])
            .text_size(px(UI_SIZE))
            .line_height(px(UI_LINE));
        let surface = match host {
            Host::Stone { .. } => {
                // Grow left over the other stones. Only the extra width moves,
                // on the same spring as the magnifier and the backdrop.
                let start = self.search_unfolding.stone.get().min(minimum);
                surface
                    .absolute()
                    .top_0()
                    .right_0()
                    .w_full()
                    .min_w(start + (minimum - start) * shown)
            }
            Host::Page => surface
                .w(px(720.))
                .max_w(gpui::relative(0.94))
                .mt(px(6. * (1. - shown)))
                .opacity(shown),
        };
        let Some(palette) = self.search_palette.as_ref() else {
            return Some(surface.h(height));
        };
        let (field, contents) = match &palette.active_action {
            Some(active) => (
                self.action_field(active, host, window, cx),
                self.action_contents(active, window, cx).into_any_element(),
            ),
            None => (
                self.search_field(palette, host, window, cx),
                self.search_contents(palette, window, cx).into_any_element(),
            ),
        };
        let full = self.search_unfolding.full.clone();
        let measure = canvas(
            move |bounds, window, _| {
                if full.replace(bounds.size.height) != bounds.size.height {
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| (),
        );
        Some(
            surface
                .debug_selector(|| "search-palette".into())
                .key_context("CastlePalette")
                .occlude()
                .when(!cx.reduce_motion(), |surface| surface.h(height))
                .child(field)
                .child(
                    div()
                        .relative()
                        .flex_none()
                        // Keep the names with the moving edge and reveal the
                        // trailing details without rewrapping the results.
                        .when(matches!(host, Host::Stone { .. }), |body| {
                            body.w_full().min_w(minimum).opacity(shown)
                        })
                        .child(measure.absolute().inset_0())
                        .child(contents),
                ),
        )
    }

    /// The first row, exactly over the stone it opened from. The magnifier
    /// turns into a cross where it is.
    fn field_row(
        &self,
        host: Host,
        back: Option<Button>,
        field: Div,
        cx: &mut Context<Self>,
    ) -> Div {
        let field = field.flex_1().min_w_0().relative();
        let row = div()
            .flex_none()
            .w_full()
            .h(self.metrics().course)
            .flex()
            .items_center();
        match host {
            Host::Stone { wide: true } => row
                .child(match back {
                    Some(back) => back.into_any_element(),
                    None => self.search_dismissal(cx),
                })
                // The words stay where they were on the stone.
                .child(field.ml(px(-3.)))
                .when(!self.on_tablet(), |row| {
                    row.child(
                        div()
                            .flex_none()
                            .px(px(13.))
                            .text_size(px(12.5))
                            .text_color(rgb(MUTED))
                            .child("Esc"),
                    )
                }),
            Host::Stone { wide: false } => row
                // Even before there is room for the field, keep the cross
                // exactly over the magnifier.
                .justify_end()
                .when(back.is_none(), |row| row.pl(px(INSET + WORDS)))
                .children(back)
                .child(field.overflow_hidden())
                .child(self.search_dismissal(cx)),
            Host::Page => row
                .when(back.is_none(), |row| row.pl(px(INSET + WORDS)))
                .children(back)
                .child(field)
                .pr(px(INSET + WORDS)),
        }
    }

    fn search_dismissal(&self, cx: &mut Context<Self>) -> AnyElement {
        let button = self
            .top_bar_icon("top-bar-search", "Close search", false, cx)
            .aria_expanded(true)
            .child(icons::motion::search(self.search_reveal.shown(), TEXT))
            .on_click(cx.listener(|this, _, window, cx| this.close_search_palette(window, cx)));
        self.lift("search-target", button)
    }

    fn back_button(&self, id: &'static str, label: &'static str, cx: &mut Context<Self>) -> Button {
        stone_button(id, cx)
            .debug_selector(move || id.into())
            .flex_none()
            .w(self.metrics().course)
            .p_0()
            .accessibility_label(label)
            .tooltip(label)
            .child(glyph("chevron-left", 14., MUTED))
    }

    fn search_field(
        &self,
        palette: &SearchPalette,
        host: Host,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (input, id, label) = match &palette.projects {
            Some(step) => (&step.input, "project-step-input", PROJECT_PROMPT),
            None => (&palette.input, "search-palette-input", SEARCH_PROMPT),
        };
        let back = palette.projects.is_some().then(|| {
            self.back_button("leave-projects", "Back to search", cx)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.leave_project_step(window, cx);
                }))
        });
        let field = div()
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
            .child(text_field(input).id(id).aria_label(label))
            // The white is on the result Return opens. Without one, it is
            // where someone types.
            .children(
                palette
                    .displayed_rows()
                    .is_empty()
                    .then(|| self.brick.cursor(input, CURSOR, window, cx))
                    .flatten(),
            );
        self.field_row(host, back, field, cx)
    }

    fn search_contents(
        &self,
        palette: &SearchPalette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let held_height = palette.scroll.bounds().size.height;
        let normalized = castle_runtime::normalize_search_text(&palette.query);
        let tokens: Vec<_> = normalized.split_whitespace().collect();
        let room = f32::from(window.fully_visible_bounds().size.height) * 0.85 - 100.;
        let results = div()
            .id("search-results")
            .role(gpui::Role::ListBox)
            .aria_label(if palette.projects.is_some() {
                "Projects"
            } else {
                "Search results"
            })
            .px(px(INSET))
            .pt(px(2.))
            .pb(px(6.))
            // Keep the last viewport through the debounce. Only
            // live matches remain clickable or reachable by Enter.
            .when(palette.pending && held_height > px(0.), |list| {
                list.h(held_height)
            })
            .max_h(px(MAX_HEIGHT.min(room).max(120.)))
            .when(palette.rows.is_empty() && !palette.pending, |list| {
                list.child(self.empty_palette(palette, cx))
            })
            .children(
                palette
                    .displayed_rows()
                    .iter()
                    .enumerate()
                    .map(|(index, row)| {
                        // The gap belongs to the row below it, so
                        // scrolling to a row by its index still works.
                        div()
                            .when(palette.starts_group(index), |group| group.pt(px(9.)))
                            .child(self.palette_row(palette, index, row, &tokens, window, cx))
                    }),
            )
            .when(palette.show_progress, |list| {
                list.child(
                    self.quiet_row()
                        .gap(px(10.))
                        .child(brick::mark(true, PROGRESS))
                        .child("Searching…"),
                )
            });
        div()
            .child(results.elastic_scroll_with(&palette.scroll))
            .children(palette.backend.map(|label| {
                div()
                    .px(px(INSET + WORDS))
                    .pb(px(12.))
                    .text_size(px(12.5))
                    .text_color(rgb(MUTED))
                    .child(label)
            }))
    }

    /// A row that says something but can't be chosen.
    fn quiet_row(&self) -> Div {
        div()
            .min_h(self.palette_row_height())
            .px(px(WORDS))
            .flex()
            .items_center()
            .text_color(rgb(MUTED))
    }

    fn palette_row_height(&self) -> Pixels {
        px(if self.on_tablet() || self.on_phone() {
            44.
        } else {
            38.
        })
    }

    fn empty_palette(&self, palette: &SearchPalette, cx: &mut Context<Self>) -> Div {
        let input = palette
            .projects
            .as_ref()
            .map_or(&palette.input, |step| &step.input)
            .clone();
        let query = input.read(cx).value();
        self.quiet_row()
            .gap_3()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .child(format!("Nothing matches “{}”", query.trim())),
            )
            .child(
                button("clear-search-palette", "Clear")
                    .mr(px(-8.))
                    .on_click(cx.listener(move |this, _, window, cx| {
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
                    })),
            )
    }

    fn palette_row(
        &self,
        palette: &SearchPalette,
        index: usize,
        row: &ResultRow,
        tokens: &[&str],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let live = !palette.rows.is_empty();
        let last = palette.displayed_rows().len() - 1;
        let selected = palette.selection.min(last) == index;
        let place = Place::Row(("search-result", index).into());
        let inks = if selected {
            self.brick.inks(&place)
        } else {
            Inks::ON_STONE
        };
        let current = matches!(row.target, PaletteTarget::Project { current: true, .. });
        let target = row.target.clone();
        let tokens = if !live || palette.projects.is_some() {
            &[][..]
        } else {
            tokens
        };
        // Results that scrolled out of view give their light back to the edge.
        let mut view = whole(window);
        let list = palette.scroll.bounds();
        if !list.is_empty() {
            // Only the vertical scroll position carries over. The left edge
            // of the palette can have moved since the last frame.
            view.origin.y = list.top();
            view.size.height = list.size.height;
        }
        let title = matched_text(&row.label, tokens, false, inks);
        let detail = (!row.detail.is_empty())
            .then(|| matched_text(&row.detail, tokens, true, inks).text_color(rgb(inks.faint)));
        let words = div().min_w_0().flex_1();
        let words = match detail {
            // There is no room for both beside each other on a phone.
            Some(detail) if self.on_phone() => words
                .py(px(6.))
                .child(title)
                .child(detail.text_size(px(13.))),
            Some(detail) => words
                .flex()
                .items_center()
                .gap(px(10.))
                .child(title.flex_shrink_0().max_w(gpui::relative(0.64)))
                .child(detail.flex_1().min_w_0()),
            None => words.child(title),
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
            .debug_selector(move || format!("search-result-{index}"))
            .relative()
            .min_h(self.palette_row_height())
            .px(px(WORDS))
            .rounded(ROW_CORNER)
            .flex()
            .items_center()
            .gap(px(14.))
            .when(!live && !selected, |item| item.opacity(0.5))
            .when(live, |item| {
                item.role(gpui::Role::ListBoxOption)
                    .aria_label(row.label.clone())
                    .aria_description(if current {
                        format!("Current project, {}", row.detail)
                    } else {
                        row.description()
                    })
                    .aria_selected(selected)
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(ACTIVE)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose_search_result(target.clone(), window, cx)
                    }))
            })
            .when(selected, |item| {
                item.child(self.brick.spot_in(place, ROW_CORNER, Some(view)))
            })
            .children(match row.target {
                PaletteTarget::App(app) => Some(icons::icon(app.icon(), 16, inks.title)),
                _ => None,
            })
            .child(words)
            .child(
                div()
                    .flex_none()
                    .text_color(rgb(row.tone.map_or(inks.faint, |tone| inks.status(tone))))
                    .child(row.about.clone()),
            )
    }

    /// Asks for the name of something new, in the place of the search field.
    fn action_field(
        &self,
        active: &ActiveAction,
        host: Host,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let back = self
            .back_button("back-to-palette", "Back", cx)
            .on_click(cx.listener(|this, _, window, cx| {
                if let Some(palette) = &mut this.search_palette
                    && !palette
                        .active_action
                        .as_ref()
                        .is_some_and(ActiveAction::is_busy)
                {
                    palette.active_action = None;
                    window.focus(&palette.input.focus_handle(cx), cx);
                    this.refresh_palette_search(cx);
                }
            }));
        let label = active.action.label(self);
        let field = match active.input_entity() {
            Some(input) => {
                let prompt = active.action.input().map_or(label, |(prompt, _)| prompt);
                let ready = !input.read(cx).value().trim().is_empty();
                div()
                    .key_context("CastleTextInput")
                    .on_action(cx.listener(|this, _: &Enter, window, cx| {
                        this.open_search_result(&OpenSearchResult, window, cx);
                    }))
                    .child(
                        text_field(input)
                            .id("palette-action-input")
                            .aria_label(prompt),
                    )
                    .children(
                        (!ready)
                            .then(|| self.brick.cursor(input, CURSOR, window, cx))
                            .flatten(),
                    )
            }
            None => div().child(label),
        };
        self.field_row(host, Some(back), field, cx)
    }

    /// What Return does with that name.
    fn action_contents(
        &self,
        active: &ActiveAction,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        const RUN: &str = "run-castle-action";
        let contents = div().px(px(INSET)).pt(px(2.)).pb(px(6.));
        if active.is_busy() {
            return contents.child(
                self.quiet_row()
                    .gap(px(10.))
                    .child(brick::mark(true, PROGRESS))
                    .child("Working…"),
            );
        }
        let submit = match active.action.input() {
            Some((_, submit)) => submit,
            None if active.error.is_some() => "Try again",
            None => active.action.label(self),
        };
        let ready = active
            .input_entity()
            .is_none_or(|input| !input.read(cx).value().trim().is_empty());
        let place = Place::Choice(RUN.into());
        let inks = if ready {
            self.brick.inks(&place)
        } else {
            Inks::ON_STONE
        };
        contents
            .child(
                div()
                    .id(RUN)
                    .debug_selector(|| RUN.into())
                    .role(gpui::Role::Button)
                    .aria_label(submit)
                    .relative()
                    .min_h(self.palette_row_height())
                    .px(px(WORDS))
                    .rounded(ROW_CORNER)
                    .flex()
                    .items_center()
                    .justify_between()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(if ready { inks.title } else { MUTED }))
                    .when(ready, |row| {
                        row.cursor_pointer()
                            .hover(|row| row.bg(rgb(ACTIVE)))
                            .child(self.brick.spot_in(place, ROW_CORNER, Some(whole(window))))
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.execute_palette_action(window, cx);
                    }))
                    .child(div().child(submit))
                    .when(!self.on_tablet() && !self.on_phone(), |row| {
                        row.child(
                            div()
                                .font_weight(FontWeight::NORMAL)
                                .text_color(rgb(inks.faint))
                                .child("Return"),
                        )
                    }),
            )
            .children(active.error.as_ref().map(|error| {
                div()
                    .px(px(WORDS))
                    .py(px(8.))
                    .text_color(rgb(DANGER))
                    .child(error.clone())
            }))
    }
}

/// How high the white is as the text cursor of the search field.
const CURSOR: f32 = 18.;

fn text_field(input: &Entity<InputState>) -> Input {
    Input::new(input)
        .appearance(false)
        .h(px(28.))
        .p_0()
        .text_size(px(UI_SIZE))
        .line_height(px(UI_LINE))
}

fn whole(window: &Window) -> Bounds<Pixels> {
    Bounds::new(point(px(0.), px(0.)), window.viewport_size())
}

/// One line with what was searched for brighter than the rest. A late match in
/// a `passage` stays visible even when the line is cut off.
fn matched_text(text: &str, tokens: &[&str], passage: bool, inks: Inks) -> Div {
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
    // Nothing stands out in a title that was found because of something else.
    let color = if passage || !ranges.is_empty() {
        inks.faint
    } else {
        inks.title
    };
    div()
        .truncate()
        .text_color(rgb(color))
        .when(!passage, |line| line.font_weight(FontWeight::MEDIUM))
        .child(
            StyledText::new(label).with_highlights(ranges.into_iter().map(|range| {
                (
                    range.start - shift..range.end - shift,
                    HighlightStyle {
                        color: Some(rgb(inks.title).into()),
                        ..Default::default()
                    },
                )
            })),
        )
}

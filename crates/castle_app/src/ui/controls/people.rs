//! A search belongs to one editor. Only choosing or removing a result edits
//! the record, and people are always identified by note ID, even for namesakes.
use std::rc::Rc;

use castle_runtime::{AppSnapshot, locale_compare, normalize_search_text};
use gpui::{
    App, Context, Div, Entity, Focusable, MouseButton, ScrollStrategy, SharedString,
    UniformListScrollHandle, Window, div, prelude::*, px, rgb, uniform_list,
};
use gpui_kit::component::{
    Sizable,
    input::{Enter, Input, InputEvent, InputState, MoveDown, MoveUp},
};

use super::{brick, icon, stone_button};
use crate::{
    theme::*,
    ui::{CastleApp, actions::Cancel, form_factor::Metrics},
};

pub(in crate::ui) struct PeopleInput {
    query: Entity<InputState>,
    results: Entity<Results>,
}

#[derive(Default)]
struct Results {
    open: bool,
    cursor: usize,
    scroll: UniformListScrollHandle,
}

pub(in crate::ui) enum PersonChoice {
    Add(String),
    Remove(String),
}

impl PersonChoice {
    pub(in crate::ui) fn apply(&self, ids: &mut Vec<String>) {
        match self {
            Self::Add(id) if !ids.contains(id) => ids.push(id.clone()),
            Self::Remove(id) => ids.retain(|known| known != id),
            _ => {}
        }
    }
}

impl PeopleInput {
    pub(in crate::ui) fn new(window: &mut Window, cx: &mut Context<CastleApp>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search people"));
        let results = cx.new(|cx| {
            cx.subscribe(&query, |results: &mut Results, _, event, cx| {
                match event {
                    InputEvent::Focus | InputEvent::Change => results.open = true,
                    InputEvent::Blur => results.open = false,
                    InputEvent::PressEnter { .. } => return,
                }
                results.cursor = 0;
                results.scroll.scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            })
            .detach();
            Results::default()
        });
        cx.observe(&results, |_, _, cx| cx.notify()).detach();
        Self { query, results }
    }

    pub(in crate::ui) fn render(
        &self,
        id: &'static str,
        library: &AppSnapshot,
        selected: &[String],
        metrics: &'static Metrics,
        cx: &mut Context<CastleApp>,
        change: impl Fn(&mut CastleApp, &PersonChoice, &mut Context<CastleApp>) + 'static,
    ) -> Div {
        let query = self.query.clone();
        let results = self.results.clone();
        let change = Rc::new(cx.listener(move |app, choice: &PersonChoice, window, cx| {
            change(app, choice, cx);
            if matches!(choice, PersonChoice::Add(_)) {
                query.update(cx, |input, cx| input.set_value("", window, cx));
                results.update(cx, |results, _| {
                    results.cursor = 0;
                    results.scroll.scroll_to_item(0, ScrollStrategy::Top);
                });
                query.focus_handle(cx).focus(window, cx);
            }
            cx.notify();
        }));
        let height = metrics.task_relation_row;
        let mut group = div().flex_none().flex().flex_col().gap(px(5.));
        if !selected.is_empty() {
            group = group.child(div().flex().flex_wrap().gap(px(brick::GAP)).children(
                selected.iter().map(|person| {
                    let title = library
                        .note_by_id(person)
                        .map_or(person.as_str(), |n| n.title.as_str());
                    let person = person.clone();
                    let remove = change.clone();
                    stone_button(SharedString::from(format!("{id}-remove-{person}")), cx)
                        .accessibility_label(format!("Remove {title}"))
                        .bg(rgb(BUTTON))
                        .h(height)
                        .px_2()
                        .max_w_full()
                        .child(div().min_w_0().truncate().child(title.to_owned()))
                        .child(icon("small-cross", 16, QUIET))
                        .on_click(move |_, window, cx| {
                            remove(&PersonChoice::Remove(person.clone()), window, cx)
                        })
                }),
            ));
        }
        let input = div()
            .key_context("CastleTextInput")
            .debug_selector(move || id.into())
            .child(
                Input::new(&self.query)
                    .id(id)
                    .aria_label("Search people")
                    .prefix(icon("search", 16, MUTED))
                    .small()
                    .min_h(height)
                    .cleanable(true)
                    .rounded(brick::CORNER)
                    .bg(rgb(FIELD)),
            );
        let results = self.results.read(cx);
        if !results.open {
            return group.child(input);
        }
        let query = normalize_search_text(&self.query.read(cx).value());
        let mut matches = library
            .notes
            .iter()
            .filter(|note| note.section == "people" && !selected.contains(&note.id))
            .filter(|note| {
                query.is_empty()
                    || normalize_search_text(&note.title).contains(&query)
                    || note
                        .aliases
                        .iter()
                        .any(|alias| normalize_search_text(alias).contains(&query))
            })
            .collect::<Vec<_>>();
        matches.sort_by(|a, b| locale_compare(&a.title, &b.title));
        let count = matches.len();
        let cursor = results.cursor.min(count.saturating_sub(1));
        let people = Rc::new(
            matches
                .into_iter()
                .map(|person| (person.id.clone(), person.title.clone()))
                .collect::<Vec<_>>(),
        );
        let step = |delta: isize| {
            let state = self.results.clone();
            move |cx: &mut App| {
                cx.stop_propagation();
                state.update(cx, |results, cx| {
                    results.cursor = results
                        .cursor
                        .saturating_add_signed(delta)
                        .min(count.saturating_sub(1));
                    results
                        .scroll
                        .scroll_to_item(results.cursor, ScrollStrategy::Nearest);
                    cx.notify();
                });
            }
        };
        let (up, down) = (step(-1), step(1));
        let add = change.clone();
        let choices = people.clone();
        let state = self.results.clone();
        let input = input
            .capture_action(move |_: &MoveUp, _, cx| up(cx))
            .capture_action(move |_: &MoveDown, _, cx| down(cx))
            .on_action(move |_: &Enter, window, cx| {
                cx.stop_propagation();
                if let Some((person, _)) = choices.get(state.read(cx).cursor) {
                    add(&PersonChoice::Add(person.clone()), window, cx);
                }
            })
            .on_action(cx.listener(|app, _: &Cancel, window, cx| {
                cx.stop_propagation();
                app.focus_shell(window, cx);
            }));
        let group = group.child(input);
        if count == 0 {
            let hint = if !query.is_empty() {
                "No matching people"
            } else if selected.is_empty() {
                "No people in this library"
            } else {
                "Everyone has been added"
            };
            return group.child(div().py_1().text_color(rgb(MUTED)).child(hint));
        }
        let list = uniform_list(
            ("people-results", self.query.entity_id()),
            count,
            move |range, _, _| {
                range
                    .map(|index| {
                        let add = change.clone();
                        let (person_id, title) = people[index].clone();
                        div()
                            .id(SharedString::from(format!("{id}-add-{person_id}")))
                            .debug_selector(move || format!("{id}-result-{index}"))
                            .role(gpui::Role::Button)
                            .aria_label(format!("Add {title}"))
                            .aria_selected(index == cursor)
                            .cursor_pointer()
                            .flex()
                            .w_full()
                            .items_center()
                            .h(height)
                            .gap_2()
                            .px_2()
                            .rounded(brick::CORNER)
                            .when(index == cursor, |row| row.bg(rgb(ACTIVE)))
                            .hover(|row| row.bg(rgb(BUTTON)))
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.prevent_default()
                            })
                            .on_click(move |_, window, cx| {
                                add(&PersonChoice::Add(person_id.clone()), window, cx)
                            })
                            .child(icon("person", 16, MUTED))
                            .child(div().flex_1().min_w_0().truncate().child(title))
                            .child(icon("plus", 16, QUIET))
                    })
                    .collect()
            },
        )
        .track_scroll(&results.scroll)
        .w_full()
        .h(height * count.min(4) as f32);
        // A pull in this list belongs to the suggestions, even at the
        // bottom of the enclosing form.
        group.child(div().occlude().child(crate::ui::elastic::elastic(
            ("people-results", self.query.entity_id()),
            list,
            &results.scroll,
        )))
    }
}

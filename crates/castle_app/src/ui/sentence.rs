//! Sentences that say how things stand. What they name can be opened.

use std::{iter::Peekable, rc::Rc};

use chrono::{Datelike, NaiveDate};
use gpui::{AnyElement, Context, Div, Role, SharedString, Window, div, prelude::*, px, rgb};

use super::CastleApp;
use crate::{route::Route, theme::*};

/// Where a name in a sentence leads.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Target {
    Route(Route),
    Task(String),
    /// Changes when the task with this id is due.
    Due(String),
    /// Changes how long it should take.
    Estimate(String),
    /// The chat that needs an answer.
    Agents,
    /// A page on the web.
    Web(String),
}

impl Target {
    /// The id of what can be changed in place, and what clicking it does.
    fn edits(&self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Due(_) => Some(("task-edit-due", "Edit due date and time")),
            Self::Estimate(_) => Some(("task-edit-estimate", "Edit estimate in minutes")),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Phrase {
    Words(String),
    /// Words as bright as a name that lead nowhere.
    Strong(String),
    Name(String, Target),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Sentence(Vec<Phrase>);

/// How big a sentence is, and in which font.
#[derive(Clone, Copy)]
pub(super) struct Voice {
    pub font: &'static str,
    pub size: f32,
    pub line: f32,
}

impl Sentence {
    pub(super) fn new(words: impl Into<String>) -> Self {
        Self::default().words(words)
    }

    /// Adds words. A space goes before them unless they start with a mark
    /// like a comma.
    pub(super) fn words(mut self, words: impl Into<String>) -> Self {
        let words = words.into();
        match self.0.last_mut() {
            _ if words.is_empty() => {}
            Some(Phrase::Words(before)) => {
                if !closes(&words) {
                    before.push(' ');
                }
                before.push_str(&words);
            }
            _ => self.0.push(Phrase::Words(words)),
        }
        self
    }

    pub(super) fn strong(mut self, words: impl Into<String>) -> Self {
        self.0.push(Phrase::Strong(words.into()));
        self
    }

    /// "One", "one and two" or "one, two and three".
    pub(super) fn strong_list(self, names: &[&str]) -> Self {
        let last = names.len().saturating_sub(1);
        names
            .iter()
            .enumerate()
            .fold(self, |sentence, (index, name)| {
                let sentence = match index {
                    0 => sentence,
                    _ if index == last => sentence.words("and"),
                    _ => sentence.words(","),
                };
                sentence.strong(*name)
            })
    }

    pub(super) fn name(mut self, name: impl Into<String>, target: Target) -> Self {
        self.0.push(Phrase::Name(name.into(), target));
        self
    }

    pub(super) fn and(self, other: Self) -> Self {
        other
            .0
            .into_iter()
            .fold(self, |sentence, phrase| match phrase {
                Phrase::Words(words) => sentence.words(words),
                Phrase::Strong(words) => sentence.strong(words),
                Phrase::Name(name, target) => sentence.name(name, target),
            })
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The sentence as plain words.
    pub(super) fn text(&self) -> String {
        let mut text = String::new();
        for phrase in &self.0 {
            let (Phrase::Words(words) | Phrase::Strong(words) | Phrase::Name(words, _)) = phrase;
            if !text.is_empty() && !closes(words) {
                text.push(' ');
            }
            text.push_str(words);
        }
        text
    }
}

/// Whether these words go right behind the ones before them.
fn closes(words: &str) -> bool {
    words.starts_with(['.', ',', ':', ';', '!', '?'])
}

/// Takes the mark that comes next and the words after it.
fn next_mark<'a>(
    phrases: &mut Peekable<impl Iterator<Item = (usize, &'a Phrase)>>,
) -> (&'a str, &'a str) {
    let next =
        phrases.next_if(|(_, phrase)| matches!(phrase, Phrase::Words(words) if closes(words)));
    match next {
        Some((_, Phrase::Words(words))) => words.split_at(1),
        _ => ("", ""),
    }
}

/// Keeps a mark right behind a word, so a comma or full stop never starts a line.
fn with_mark(word: impl IntoElement, mark: &str) -> AnyElement {
    div()
        .max_w_full()
        .flex()
        .child(word)
        .child(div().flex_none().child(format!("{mark} ")))
        .into_any_element()
}

impl CastleApp {
    pub(super) fn follow(&mut self, target: &Target, window: &mut Window, cx: &mut Context<Self>) {
        match target {
            Target::Route(route) => {
                self.navigate(route.clone(), cx);
            }
            Target::Task(id) => self.show_task_in_tasks(id, window, cx),
            Target::Due(id) => self.edit_task_due(id, window, cx),
            Target::Estimate(id) => self.edit_task_estimate(id, window, cx),
            Target::Agents => {
                self.navigate(Route::Code, cx);
                self.focus_code_activity(window, cx);
            }
            Target::Web(address) => cx.open_url(address),
        }
    }

    /// Sets the words of a sentence like running text, with its names brighter.
    pub(super) fn sentence(
        &self,
        id: impl Into<SharedString>,
        sentence: &Sentence,
        voice: Voice,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = id.into();
        let word = |word: &str| div().child(format!("{word} ")).into_any_element();
        let mut words: Vec<AnyElement> = Vec::new();
        let mut phrases = sentence.0.iter().enumerate().peekable();
        while let Some((index, phrase)) = phrases.next() {
            match phrase {
                Phrase::Words(text) => words.extend(text.split_whitespace().map(word)),
                Phrase::Strong(text) => {
                    let (first, last) = text.rsplit_once(' ').unwrap_or(("", text));
                    let bright = |word: String| div().text_color(rgb(TEXT)).child(word);
                    let first = first.split_whitespace();
                    words.extend(first.map(|word| bright(format!("{word} ")).into_any_element()));
                    let (mark, rest) = next_mark(&mut phrases);
                    words.push(match mark {
                        // A space of its own would be a little wider.
                        "" => bright(format!("{last} ")).into_any_element(),
                        _ => with_mark(bright(last.to_owned()), mark),
                    });
                    words.extend(rest.split_whitespace().map(word));
                }
                Phrase::Name(name, target) => {
                    let target = Rc::new(target.clone());
                    let (key, role, label) = match target.edits() {
                        Some((key, label)) => {
                            (key.to_owned(), Role::Button, format!("{label}, {name}"))
                        }
                        None => (format!("{id}-{index}"), Role::Link, name.clone()),
                    };
                    let link = div()
                        .id(SharedString::from(key.clone()))
                        .debug_selector(move || key)
                        .role(role)
                        .aria_label(label)
                        .tab_index(0)
                        .min_w_0()
                        .truncate()
                        .mx(px(-4.))
                        .px(px(4.))
                        .rounded(px(5.))
                        .text_color(rgb(TEXT))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(LINK_POINTED)))
                        .focus_visible(|style| style.bg(rgb(LINK_POINTED)))
                        .child(name.clone())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.follow(&target, window, cx);
                        }));
                    let (mark, rest) = next_mark(&mut phrases);
                    words.push(with_mark(link, mark));
                    words.extend(rest.split_whitespace().map(word));
                }
            }
        }
        div()
            .flex()
            .flex_wrap()
            .font_family(voice.font)
            .text_size(px(voice.size))
            .line_height(px(voice.line))
            .text_color(rgb(MUTED))
            .children(words)
    }
}

/// The size of a sentence in a panel beside the page.
pub(super) const ASIDE: Voice = Voice {
    font: UI_FONT,
    size: 14.,
    line: 23.,
};

/// The size of the sentence that opens a page.
pub(super) const OPENING: Voice = Voice {
    font: HEAD_FONT,
    size: 20.,
    line: 30.,
};

/// Text that stands for a number of things, such as "a day" or "3 days".
pub(super) fn count(number: i64, one: &str, many: &str) -> String {
    if number == 1 {
        one.to_owned()
    } else {
        format!("{number} {many}")
    }
}

/// A day the way you would say it in a sentence.
pub(super) fn day(date: NaiveDate, today: NaiveDate) -> String {
    match (date - today).num_days() {
        0 => "today".into(),
        1 => "tomorrow".into(),
        -1 => "yesterday".into(),
        -6..=6 => date.format("on %A").to_string(),
        // Within half a year it can only be the closest one.
        -182..=182 => date.format("on %-d %B").to_string(),
        _ if date.year() == today.year() => date.format("on %-d %B").to_string(),
        _ => date.format("on %-d %B %Y").to_string(),
    }
}

/// The same day without the "on" some of them start with.
pub(super) fn day_name(date: NaiveDate, today: NaiveDate) -> String {
    let day = day(date, today);
    day.strip_prefix("on ").map(str::to_owned).unwrap_or(day)
}

/// Starts with a capital letter.
pub(super) fn capitalized(words: &str) -> String {
    let mut letters = words.chars();
    let first = letters.next();
    first
        .into_iter()
        .flat_map(char::to_uppercase)
        .chain(letters)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_close_up_to_the_words_before_them() {
        let sentence = Sentence::new("Due")
            .name("tomorrow", Target::Route(Route::Tasks))
            .words(", but waiting for")
            .name("Review the plan", Target::Task("review".into()))
            .words(".");
        assert_eq!(
            sentence.text(),
            "Due tomorrow, but waiting for Review the plan."
        );
        // Words added one after the other are one run of text.
        let late = Sentence::new("2 tasks").words("are late").words(".");
        assert_eq!(late, Sentence::new("2 tasks are late."));
    }
}

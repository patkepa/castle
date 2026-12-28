use std::sync::Arc;

use castle_runtime::KnowledgeOverview;
use gpui::{Context, Div, div, prelude::*, px, relative, rgb};
use gpui_kit::component::Disableable;

use super::{
    CastleApp, brick,
    controls::choice_button,
    sentence::{ASIDE, OPENING, Sentence, count},
};
use crate::{route::Route, theme::*};

#[derive(Default)]
pub(super) struct InsightsState {
    requested_sequence: Option<u64>,
    loading: bool,
    result: Option<Result<KnowledgeOverview, String>>,
}

impl CastleApp {
    pub(super) fn ensure_knowledge_insights(&mut self, cx: &mut Context<Self>) {
        if self.route == Route::KnowledgeInsights
            && !self.library_chooser_visible
            && self.library_state.snapshot().is_some_and(|snapshot| {
                self.knowledge_insights.requested_sequence != Some(snapshot.sequence())
            })
        {
            self.refresh_knowledge_insights(cx);
        }
    }

    fn refresh_knowledge_insights(&mut self, cx: &mut Context<Self>) {
        if self.knowledge_insights.loading {
            return;
        }
        let (Some(client), Some(snapshot)) = (&self.client, self.library_state.snapshot()) else {
            return;
        };
        let snapshot = Arc::clone(snapshot);
        let client = client.clone();
        let epoch = snapshot.epoch();
        let sequence = snapshot.sequence();
        if self.knowledge_insights.requested_sequence != Some(sequence) {
            self.knowledge_insights.result = None;
        }
        self.knowledge_insights.requested_sequence = Some(sequence);
        self.knowledge_insights.loading = true;
        let task = cx
            .background_executor()
            .spawn(async move { client.knowledge_insights(&snapshot) });
        cx.spawn(async move |this, cx| {
            let result = task.await.map_err(|error| format!("{error:#}"));
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                this.knowledge_insights.loading = false;
                if this
                    .library_state
                    .snapshot()
                    .is_some_and(|snapshot| snapshot.sequence() == sequence)
                {
                    this.knowledge_insights.result = Some(result);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// What the toolbar above this page offers.
    pub(super) fn insights_tools(&self, cx: &mut Context<Self>) -> Div {
        let loading = self.knowledge_insights.loading;
        let label = if loading { "Refreshing…" } else { "Refresh" };
        self.on_stone(
            choice_button("refresh-insights", label, false, cx)
                .disabled(loading)
                .on_click(cx.listener(|this, _, _, cx| this.refresh_knowledge_insights(cx))),
        )
    }

    /// The project in numbers: a sentence above a wall, where the longest
    /// stone stands for what there is most of.
    pub(super) fn render_knowledge_insights(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = &self.knowledge_insights;
        let quiet = |text: String| div().text_color(rgb(MUTED)).child(text);
        let (opening, wall) = match &state.result {
            Some(Ok(overview)) => {
                let sentence = self.sentence("insights-say", &summary(overview), OPENING, cx);
                (sentence, self.insights_wall(overview))
            }
            Some(Err(error)) => {
                let text = format!("Castle couldn’t count this project. {error}");
                (quiet(text), div())
            }
            None => (quiet("Counting…".into()), div()),
        };
        div()
            .id("knowledge-insights")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(brick::GAP))
            .overflow_y_scroll()
            .child(
                div()
                    .flex_none()
                    .px(px(22.))
                    .pt(px(64.))
                    .pb(px(26.))
                    .child(div().max_w(px(520.)).child(opening)),
            )
            .child(wall)
            .child(self.render_search_agreement(cx).flex_1())
    }

    fn insights_wall(&self, overview: &KnowledgeOverview) -> Div {
        let entities = overview.entities.iter();
        let most = entities
            .clone()
            .map(|entity| entity.total)
            .max()
            .unwrap_or(1);
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(brick::GAP))
            .children(entities.map(|entity| {
                let share = entity.total as f32 / most.max(1) as f32;
                let details = entity.statuses.iter();
                let details = details
                    .map(|status| format!("{} {}", status.count, status.label.to_lowercase()))
                    .collect::<Vec<_>>()
                    .join(", ");
                let stone = self.brick.slab().h_full().flex_none().w(relative(share));
                // Its words may reach beyond a short stone.
                let words = div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(22.))
                    .child(
                        div()
                            .figures()
                            .font_family(HEAD_FONT)
                            .text_size(px(19.))
                            .child(kind(&entity.kind, entity.total as i64)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(MUTED))
                            .child(details),
                    );
                div()
                    .relative()
                    .h(px(62.))
                    .flex_none()
                    .flex()
                    .child(stone)
                    .child(words)
            }))
    }

    fn render_search_agreement(&self, cx: &mut Context<Self>) -> Div {
        let search = &self.search_diagnostics;
        let slab = self.brick.slab_of(self.brick.stone(None).back());
        let slab = slab.min_h(px(120.)).px(px(22.)).py(px(20.));
        let sentence = match search.comparisons {
            0 => Sentence::new(
                "Nothing has been searched in this window yet. Once you do, this shows how well the two search engines agree.",
            ),
            comparisons => {
                let share = |value: Option<f64>| {
                    value.map_or_else(|| "none".into(), |value| format!("{:.0}%", value * 100.))
                };
                let places = search.mean_displacement();
                let places = places.map_or_else(|| "0".into(), |value| format!("{value:.1}"));
                let failures = match search.failures {
                    0 => "without a failure".to_owned(),
                    failures => format!("with {}", count(failures as i64, "a failure", "failures")),
                };
                Sentence::new("In")
                    .strong(count(comparisons as i64, "one search", "searches"))
                    .words("the two search engines named the same first result")
                    .strong(share(search.first_result_agreement()))
                    .words("of the time and shared")
                    .strong(share(search.mean_overlap()))
                    .words(format!(
                        "of the first ten, with results {places} places apart on average, {failures}."
                    ))
            }
        };
        let words = self.sentence("search-agreement", &sentence, ASIDE, cx);
        slab.child(div().max_w(px(520.)).child(words))
    }
}

/// How much there is to read.
fn summary(overview: &KnowledgeOverview) -> Sentence {
    let notes = &overview.notes;
    let number = |number: u64| {
        let digits = number.to_string();
        let groups: Vec<_> = digits.as_bytes().rchunks(3).rev().collect();
        let groups = groups
            .into_iter()
            .map(|group| String::from_utf8_lossy(group));
        groups.collect::<Vec<_>>().join(",")
    };
    let of = |amount: u64, one: &str, many: &str| match amount {
        1 => one.to_owned(),
        _ => format!("{} {many}", number(amount)),
    };
    Sentence::default()
        .strong(of(notes.total, "One note", "notes"))
        .words("with")
        .strong(of(notes.word_count, "one word", "words"))
        .words("and")
        .strong(of(overview.links, "one link", "links"))
        .words("between them, about")
        .strong(of(notes.reading_minutes, "a minute", "minutes"))
        .words("of reading.")
}

/// A number of things of a kind Castle knows, such as "2 people".
fn kind(kind: &str, number: i64) -> String {
    let (one, many) = match kind {
        "event" => ("One event", "events"),
        "person" => ("One person", "people"),
        "relationship" => ("One relationship", "relationships"),
        "task" => ("One task", "tasks"),
        "group" => ("One group", "groups"),
        "place" => ("One place", "places"),
        other => return format!("{number} {}", other.replace('_', " ")),
    };
    count(number, one, many)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_are_counted_the_way_people_do() {
        assert_eq!(kind("person", 12), "12 people");
        assert_eq!(kind("person", 1), "One person");
        assert_eq!(kind("video_game", 3), "3 video game");
    }
}

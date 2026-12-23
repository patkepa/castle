use std::sync::Arc;

use castle_runtime::{EmbeddingRuntimeState, KnowledgeInsights};
use gpui::{Context, Div, FontWeight, div, prelude::*, px, rgb};

use gpui_kit::component::Disableable;

use super::{CastleApp, controls::button, library::title_case};
use crate::{route::Route, theme::*};

#[derive(Default)]
pub(super) struct InsightsState {
    requested_sequence: Option<u64>,
    loading: bool,
    result: Option<Result<KnowledgeInsights, String>>,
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

    pub(super) fn render_knowledge_insights(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = &self.knowledge_insights;
        div()
            .id("knowledge-insights")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                div()
                    .mx_auto()
                    .w_full()
                    .max_w(px(940.))
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .gap_3()
                            .child(heading("Castle index and AI diagnostics", true))
                            .child(if state.loading {
                                button("refresh-insights", "Refreshing…").disabled(true)
                            } else {
                                button("refresh-insights", "Refresh").on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.refresh_knowledge_insights(cx)
                                    }),
                                )
                            }),
                    )
                    .child(match &state.result {
                        Some(Ok(insights)) => render_overview(insights),
                        Some(Err(error)) => div()
                            .text_sm()
                            .text_color(rgb(MUTED))
                            .child(format!("Could not load local analytics. {error}")),
                        None => div()
                            .text_sm()
                            .text_color(rgb(MUTED))
                            .child("Loading local analytics…"),
                    })
                    .child(self.render_search_agreement())
                    .child(panel().h(px(360.)).child(self.render_ai_audit(cx))),
            )
    }

    fn render_search_agreement(&self) -> Div {
        let search = &self.search_diagnostics;
        let decimal = |value: Option<f64>| {
            value.map_or_else(|| "—".to_owned(), |value| format!("{value:.2}"))
        };
        let agreement = search
            .first_result_agreement()
            .map_or_else(|| "—".to_owned(), |value| format!("{:.0}%", value * 100.));
        panel()
            .child(heading("Search agreement", false))
            .child(diagnostics([
                ("Comparisons", search.comparisons.to_string()),
                ("First-result agreement", agreement),
                ("Mean overlap at 10", decimal(search.mean_overlap())),
                (
                    "Mean rank displacement",
                    decimal(search.mean_displacement()),
                ),
                ("Backend failures", search.failures.to_string()),
            ]))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child("Castle keeps comparison totals in memory for this window."),
            )
    }
}

fn render_overview(insights: &KnowledgeInsights) -> Div {
    let overview = &insights.overview;
    let max = overview
        .entities
        .iter()
        .map(|entity| entity.total)
        .max()
        .unwrap_or(1)
        .max(1);
    let metrics = [
        ("Notes", overview.notes.total.to_string()),
        ("Words", overview.notes.word_count.to_string()),
        ("Links", overview.links.to_string()),
        ("Search chunks", overview.chunks.to_string()),
        ("Embedded chunks", overview.embedded_chunks.to_string()),
        (
            "Reading time",
            format!("{} min", overview.notes.reading_minutes),
        ),
    ];
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .children(metrics.map(|(label, value)| {
                    panel()
                        .min_w(px(120.))
                        .flex_1()
                        .gap_1()
                        .child(heading(value, false))
                        .child(div().text_xs().text_color(rgb(MUTED)).child(label))
                })),
        )
        .child(
            panel()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_between()
                        .gap_2()
                        .child(heading("Indexed entities", false))
                        .child(div().text_xs().text_color(rgb(MUTED)).child(format!(
                            "Generation {}",
                            overview.generation.chars().take(12).collect::<String>()
                        ))),
                )
                .when(overview.entities.is_empty(), |panel| {
                    panel.child(
                        div()
                            .text_sm()
                            .text_color(rgb(MUTED))
                            .child("No typed entities are indexed."),
                    )
                })
                .children(overview.entities.iter().map(|entity| {
                    let fraction = (entity.total as f32 / max as f32).max(0.02);
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .text_sm()
                                .child(title_case(&entity.kind))
                                .child(entity.total.to_string()),
                        )
                        .child(
                            div().h(px(4.)).rounded_sm().bg(rgb(LINE)).child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(fraction))
                                    .rounded_sm()
                                    .bg(rgb(ACCENT)),
                            ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_2()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .children(entity.statuses.iter().map(|status| {
                                    format!("{} {}", title_case(&status.label), status.count)
                                })),
                        )
                })),
        )
        .child(render_embeddings(insights))
}

fn render_embeddings(insights: &KnowledgeInsights) -> Div {
    let search_mode = if insights.semantic_available {
        "Ready"
    } else {
        "Lexical fallback"
    };
    let section = panel().child(heading("Multilingual embeddings", false));
    let Some(embedding) = &insights.embedding else {
        return section.child(format!("Semantic index · {search_mode}"));
    };
    let scheduler = embedding.scheduler.as_ref();
    let runtime = match embedding.state {
        EmbeddingRuntimeState::Preparing => "Preparing",
        EmbeddingRuntimeState::Ready => "Ready",
        EmbeddingRuntimeState::Scheduled => "Scheduled",
        EmbeddingRuntimeState::Running => "Running",
        EmbeddingRuntimeState::Failed => "Failed",
        EmbeddingRuntimeState::Shutdown => "Shutdown",
    };
    let metrics = [
        ("Runtime", runtime.to_owned()),
        ("Model", embedding.provider.model.clone()),
        ("Semantic index", search_mode.to_owned()),
        ("Dimensions", embedding.provider.dimensions.to_string()),
        (
            "Cache hits",
            scheduler
                .map_or(0, |status| status.last_cache_hits)
                .to_string(),
        ),
        (
            "Generated",
            scheduler
                .map_or(0, |status| status.last_generated)
                .to_string(),
        ),
        (
            "Pending",
            scheduler
                .map_or(0, |status| status.last_pending)
                .to_string(),
        ),
        (
            "Retries",
            scheduler
                .map_or(0, |status| status.last_retries)
                .to_string(),
        ),
    ];
    let last_error = embedding
        .last_error_class
        .as_ref()
        .or_else(|| scheduler.and_then(|status| status.last_error_class.as_ref()));
    section
        .child(diagnostics(metrics))
        .child(div().text_xs().text_color(rgb(MUTED)).child(
            last_error.map_or_else(
                || "Castle downloads the public model once. Note text and vectors stay in the local cache.".to_owned(),
                |error| format!("{}. Lexical search is available.", title_case(error)),
            )
        ))
}

fn diagnostics(metrics: impl IntoIterator<Item = (&'static str, String)>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap_3()
        .children(metrics.into_iter().map(|(label, value)| {
            div()
                .min_w(px(130.))
                .flex_1()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_xs().text_color(rgb(MUTED)).child(label))
                .child(div().text_sm().child(value))
        }))
}

fn heading(label: impl Into<gpui::SharedString>, large: bool) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_sm()
        .when(large, |heading| heading.text_xl())
        .child(label.into())
}

fn panel() -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .border_1()
        .border_color(rgb(LINE))
        .rounded_sm()
        .bg(rgb(PANEL))
        .p_4()
}

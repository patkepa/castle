use castle_runtime::{CHAT_AUDIT_RETENTION, ChatAuditEntry, ChatOutcome, ChatProviderKind};
use chrono::{DateTime, Local};
use gpui::{Context, Div, FontWeight, SharedString, div, prelude::*, rgb};

use super::{CastleApp, button};
use crate::theme::*;

impl CastleApp {
    pub(in crate::ui) fn render_ai_audit(&self, cx: &mut Context<Self>) -> Div {
        let entries = self.ai_chat.audit.entries();
        let active = entries
            .iter()
            .filter(|entry| entry.outcome == ChatOutcome::Active)
            .count();
        let completed = entries.len() - active;
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Chat audit"))
            .child(div().text_xs().text_color(rgb(MUTED)).child(format!(
                "Memory only · {active} active · {completed} of {CHAT_AUDIT_RETENTION} finished requests"
            )))
            .child(div().text_xs().text_color(rgb(MUTED)).child(
                "Audit entries are cleared when you switch libraries or close Castle.",
            ))
            .when(completed > 0, |audit| {
                audit.child(div().child(button("clear-ai-audit", "Clear finished").on_click(
                    cx.listener(|this, _, _, cx| {
                        this.ai_chat.audit.clear_completed();
                        cx.notify();
                    }),
                )))
            })
            .child(
                div()
                    .id("ai-audit-entries")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when(entries.is_empty(), |list| {
                        list.child(div().text_sm().text_color(rgb(MUTED)).child("No requests yet."))
                    })
                    .children(entries.into_iter().map(audit_row)),
            )
    }
}

fn audit_row(entry: ChatAuditEntry) -> impl IntoElement {
    let started: DateTime<Local> = entry.started_at.into();
    let timing = if let Some(duration) = entry.duration {
        format!(
            "{} · {:.2}s",
            started.format("%H:%M:%S"),
            duration.as_secs_f64()
        )
    } else {
        started.format("%H:%M:%S").to_string()
    };
    let dispatch = match (entry.provider, entry.external_dispatch) {
        (ChatProviderKind::Local, _) => "Local",
        (ChatProviderKind::Rig, true) => "Request sent",
        (ChatProviderKind::Rig, false) if entry.outcome == ChatOutcome::Active => {
            "Awaiting dispatch"
        }
        (ChatProviderKind::Rig, false) => "Dispatch skipped",
    };
    div()
        .id(SharedString::from(format!("ai-audit-{}", entry.id)))
        .flex()
        .flex_col()
        .flex_none()
        .gap_1()
        .border_1()
        .border_color(rgb(LINE))
        .rounded_sm()
        .bg(rgb(PANEL))
        .p_2()
        .child(
            div()
                .flex()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("#{} · {}", entry.id, entry.outcome.label())),
                )
                .child(div().text_xs().text_color(rgb(MUTED)).child(timing)),
        )
        .child(div().text_xs().child(format!(
            "{} · {} · {dispatch}",
            entry.provider.label(),
            entry.provider.model()
        )))
        .child(div().text_xs().text_color(rgb(MUTED)).child(format!(
            "{} sources · {} cited · {} unverified · {} response characters",
            entry.source_count,
            entry.cited_source_count,
            entry.unsupported_citation_count,
            entry.response_characters,
        )))
        .child(div().text_xs().text_color(rgb(MUTED)).child(format!(
            "Search calls {} · Note reads {} · Web {}",
            entry.search_calls,
            entry.read_calls,
            if entry.web_enabled { "enabled" } else { "off" }
        )))
}

//! Account usage is shared across Code threads, independent of their context windows.
use super::{
    Action, CastleApp, Coding, Connection,
    view::{caption, column, row},
};
use crate::{theme::*, ui::icons::icon};
use castle_runtime::coding::UsageWindow;
use chrono::{DateTime, Local};
use gpui::{Context, Div, FontWeight, Role, div, prelude::*, px, rgb};
use gpui_kit::component::{Sizable, progress::Progress, tooltip::Tooltip};

fn remaining(window: &UsageWindow) -> String {
    format!("{} · {}% left", window.label, window.remaining_percent)
}

fn usage_meter(index: usize, group: &str, window: &UsageWindow) -> Div {
    let percent = window.remaining_percent;
    let heading = row()
        .justify_between()
        .text_xs()
        .child(format!("{} limit", window.label))
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .child(format!("{percent}% left")),
        );
    let meter = Progress::new(("code-usage-bar", index))
        .xsmall()
        .accessibility_label(format!("{group} {} remaining", window.label))
        .color(rgb(if percent <= 10 { WAITING } else { ACCENT }))
        .value(f32::from(percent));
    let reset = window
        .resets_at
        .filter(|&t| t > Local::now().timestamp())
        .and_then(|t| DateTime::from_timestamp(t, 0));
    column()
        .gap_1()
        .child(heading)
        .child(meter)
        .when_some(reset, |bar, date| {
            bar.child(caption(
                date.with_timezone(&Local)
                    .format("Resets %b %-d at %H:%M")
                    .to_string(),
            ))
        })
}

impl Coding {
    pub(super) fn usage_remaining(&self) -> String {
        let Some(groups) = &self.limits else {
            return "Checking…".into();
        };
        groups
            .first()
            .and_then(|group| group.windows().min_by_key(|w| w.remaining_percent))
            .map_or_else(|| "Unavailable".into(), remaining)
    }

    pub(super) fn usage_summary(&self) -> String {
        let Some(groups) = &self.limits else {
            return "Checking usage…".into();
        };
        if groups.is_empty() {
            return "Usage unavailable".into();
        }
        groups
            .iter()
            .map(|group| {
                let summary = group
                    .windows()
                    .map(remaining)
                    .collect::<Vec<_>>()
                    .join("    ");
                if groups.len() > 1 {
                    format!("{} · {summary}", group.name)
                } else {
                    summary
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn usage_details(&self) -> Div {
        let mut details = column()
            .debug_selector(|| "code-usage-details".into())
            .w(px(236.))
            .gap_3()
            .child(
                row()
                    .justify_between()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("OpenAI"))
                    .child(caption(self.plan_label()).truncate()),
            );
        let Some(groups) = self.limits.as_ref().filter(|groups| !groups.is_empty()) else {
            return details.child(caption(self.usage_summary()));
        };
        let mut index = 0;
        for group in groups {
            if groups.len() > 1 || group.name != "Codex" {
                details = details.child(caption(group.name.clone()).truncate());
            }
            for window in group.windows() {
                details = details.child(usage_meter(index, &group.name, window));
                index += 1;
            }
        }
        details
    }
}

impl CastleApp {
    pub(in crate::ui) fn code_usage_footer(&self, cx: &Context<Self>) -> Option<Div> {
        let coding = &self.coding;
        if !matches!(coding.connection, Connection::Ready(_)) {
            return None;
        }
        let app = cx.weak_entity();
        Some(
            div().border_t_1().border_color(rgb(LINE_SOFT)).p_2().child(
                row()
                    .id("code-usage")
                    .debug_selector(|| "code-usage".into())
                    .role(Role::Group)
                    .aria_label(format!(
                        "OpenAI usage, {}, {}",
                        coding.plan_label(),
                        coding.usage_summary()
                    ))
                    .rounded_md()
                    .p_2()
                    .hover(|style| style.bg(rgb(HOVER)))
                    .child(icon("timeline-line-chart", 15, MUTED))
                    .child(div().flex_1().text_size(px(13.)).child("Usage"))
                    .child(caption(coding.usage_remaining()))
                    .on_hover(cx.listener(|app, hovered, _, _| {
                        if *hovered {
                            app.coding.send(Action::Limits);
                        }
                    }))
                    .tooltip(move |window, cx| {
                        // Read at render time so an open tooltip follows live updates.
                        let app = app.clone();
                        Tooltip::element(move |_, cx| {
                            app.upgrade()
                                .map_or_else(div, |app| app.read(cx).coding.usage_details())
                        })
                        .p_3()
                        .build(window, cx)
                    }),
            ),
        )
    }
}

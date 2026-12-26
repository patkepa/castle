//! Account usage is shared across Code threads, independent of their context windows.
use super::{
    Action, Agent, CastleApp, Coding,
    view::{caption, column, row},
};
use crate::{theme::*, ui::icons::icon};
use castle_runtime::coding::{ResetCredits, UsageWindow};
use chrono::{DateTime, Local};
use gpui::{Context, Div, FontWeight, Role, div, prelude::*, px, rgb};
use gpui_kit::component::{Sizable, progress::Progress, tooltip::Tooltip};
use std::collections::BTreeMap;

fn remaining(window: &UsageWindow) -> String {
    format!("{} · {}% left", window.label, window.remaining_percent)
}

fn reset_summary(credits: &ResetCredits, now: i64) -> (String, Vec<String>) {
    let mut available = credits.available;
    let mut unknown = available.saturating_sub(credits.expirations.len());
    let mut permanent = 0;
    let mut dates = BTreeMap::new();
    for &expiry in &credits.expirations {
        match expiry {
            None => permanent += 1,
            Some(t) if t <= now => available = available.saturating_sub(1),
            Some(t) => *dates.entry(t / 60).or_insert(0) += 1,
        }
    }
    let title = match available {
        1 => "1 reset available".to_owned(),
        n => format!("{n} resets available"),
    };
    let mut lines = Vec::new();
    for (minute, count) in dates {
        let Some(date) = DateTime::from_timestamp(minute * 60, 0) else {
            unknown += count;
            continue;
        };
        let date = date
            .with_timezone(&Local)
            .format("%b %-d, %Y at %H:%M")
            .to_string();
        lines.push(match count {
            1 if available == 1 => format!("Expires {date}"),
            1 => format!("1 expires {date}"),
            n => format!("{n} expire {date}"),
        });
    }
    if permanent > 0 {
        lines.push(if available == 1 {
            "No expiration".into()
        } else {
            format!("{permanent} with no expiration")
        });
    }
    if unknown > 0 {
        lines.push(if unknown == available {
            "Expiration unavailable".into()
        } else {
            format!("Expiration unavailable for {unknown}")
        });
    }
    (title, lines)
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
    fn provider(&self) -> &'static str {
        match self.agent() {
            Agent::Codex => "OpenAI",
            Agent::Claude => "Claude",
        }
    }

    pub(super) fn usage_remaining(&self) -> String {
        let Some(usage) = &self.active().account_usage else {
            return "Checking…".into();
        };
        usage
            .groups
            .first()
            .and_then(|group| group.windows().min_by_key(|w| w.remaining_percent))
            .map(remaining)
            .or_else(|| {
                usage
                    .resets
                    .as_ref()
                    .map(|r| reset_summary(r, Local::now().timestamp()).0)
            })
            .unwrap_or_else(|| "Unavailable".into())
    }

    pub(super) fn usage_summary(&self) -> String {
        let Some(usage) = &self.active().account_usage else {
            return "Checking usage…".into();
        };
        let mut lines = usage
            .groups
            .iter()
            .map(|group| {
                let summary = group
                    .windows()
                    .map(remaining)
                    .collect::<Vec<_>>()
                    .join("    ");
                if usage.groups.len() > 1 {
                    format!("{} · {summary}", group.name)
                } else {
                    summary
                }
            })
            .collect::<Vec<_>>();
        if let Some(credits) = &usage.resets {
            let (title, dates) = reset_summary(credits, Local::now().timestamp());
            lines.push(title);
            lines.extend(dates);
        }
        if lines.is_empty() {
            return "Usage unavailable".into();
        }
        lines.join("\n")
    }

    fn usage_details(&self) -> Div {
        let mut details = column()
            .debug_selector(|| "code-usage-details".into())
            .w(px(236.))
            .gap_3()
            .child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.provider()),
                    )
                    .child(caption(self.plan_label()).truncate()),
            );
        let Some(usage) = self
            .active()
            .account_usage
            .as_ref()
            .filter(|u| !u.groups.is_empty() || u.resets.is_some())
        else {
            return details.child(caption(self.usage_summary()));
        };
        let mut index = 0;
        for group in &usage.groups {
            if usage.groups.len() > 1 || group.name != self.agent().name() {
                details = details.child(caption(group.name.clone()).truncate());
            }
            for window in group.windows() {
                details = details.child(usage_meter(index, &group.name, window));
                index += 1;
            }
        }
        if let Some(credits) = &usage.resets {
            let (title, dates) = reset_summary(credits, Local::now().timestamp());
            details = details.child(
                column()
                    .debug_selector(|| "code-usage-resets".into())
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .pt_2()
                    .gap_1()
                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).child(title))
                    .children(dates.into_iter().map(caption)),
            );
        }
        details
    }
}

impl CastleApp {
    pub(in crate::ui) fn code_usage_footer(&self, cx: &Context<Self>) -> Option<Div> {
        let coding = &self.coding;
        let app = cx.weak_entity();
        let footer = row()
            .border_t_1()
            .border_color(rgb(LINE_SOFT))
            .p_2()
            .gap_1();
        let footer = footer.when(coding.ready(), |footer| {
            footer.child(
                row()
                    .id("code-usage")
                    .flex_1()
                    .debug_selector(|| "code-usage".into())
                    .role(Role::Group)
                    .aria_label(format!(
                        "{} usage, {}, {}",
                        coding.provider(),
                        coding.plan_label(),
                        coding.usage_summary()
                    ))
                    .rounded_md()
                    .p_2()
                    .hover(|style| style.bg(rgb(HOVER)))
                    .child(icon("timeline-line-chart", 15, MUTED))
                    .child(div().flex_none().text_size(px(13.)).child("Usage"))
                    .child(
                        caption(coding.usage_remaining())
                            .flex_1()
                            .min_w_0()
                            .text_right()
                            .truncate(),
                    )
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
            )
        });
        #[cfg(not(target_os = "ios"))]
        if coding
            .threads
            .get(coding.selected)
            .and_then(|t| t.place())
            .is_some()
        {
            return Some(footer.justify_end().child(self.code_terminal_button(cx)));
        }
        coding.ready().then_some(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn groups_resets_by_local_expiration_and_excludes_expired_credits() {
        let first = Local
            .with_ymd_and_hms(2027, 1, 7, 10, 30, 0)
            .unwrap()
            .timestamp();
        let credits = ResetCredits {
            available: 6,
            expirations: vec![
                Some(first + 3600),
                None,
                Some(first),
                Some(first + 1),
                Some(first - 60),
            ],
        };
        let (title, dates) = reset_summary(&credits, first - 60);
        assert_eq!(title, "5 resets available");
        assert_eq!(
            dates,
            [
                "2 expire Jan 7, 2027 at 10:30",
                "1 expires Jan 7, 2027 at 11:30",
                "1 with no expiration",
                "Expiration unavailable for 1",
            ]
        );
    }

    #[test]
    fn missing_credit_details_do_not_imply_a_permanent_reset() {
        let mut credits = ResetCredits {
            available: 1,
            expirations: vec![],
        };
        let (title, dates) = reset_summary(&credits, 1);
        assert_eq!(title, "1 reset available");
        assert_eq!(dates, ["Expiration unavailable"]);
        credits.expirations.push(None);
        assert_eq!(reset_summary(&credits, 1).1, ["No expiration"]);
        credits.expirations = vec![Some(1)];
        assert_eq!(
            reset_summary(&credits, 1),
            ("0 resets available".into(), vec![])
        );
    }
}

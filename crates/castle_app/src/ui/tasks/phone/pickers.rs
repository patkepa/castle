//! The editors that open beneath a row of the iPhone task screen: a month
//! calendar with near days for dates, common times with a nudge for the
//! time, and choices for the group, tags, people and estimate. Nothing on
//! the phone asks for a date or time to be typed.

use std::collections::BTreeMap;

use castle_runtime::{AppSnapshot, TaskFields};
use chrono::{Local, NaiveDate, NaiveTime, Timelike};
use gpui::{AnyElement, Context, Div, div, prelude::*, rgb};
use gpui_kit::component::{Sizable, input::Input};

use super::{
    super::{
        fields::{ESTIMATES, estimate_label, set_due, set_due_time},
        form::{REMINDERS, REPEATS, is_reserved, quick::date_choices},
        presentation::{DEADLINE_TAG, GROUP_TAG},
    },
    detail::{DetailRow, TaskDetail, deadline, group, set_reserved},
    list::list_chip,
};
use crate::{
    theme::*,
    ui::{
        CastleApp,
        controls::{MonthPicker, Picker},
        icons::icon,
    },
};

/// Times a task is most often due at.
const TIMES: [&str; 5] = ["09:00", "12:00", "15:00", "18:00", "21:00"];
/// The time a nudge starts from when the task has none.
const MORNING: &str = "09:00";
/// How many of the library's tags the tag editor suggests.
const SUGGESTED_TAGS: usize = 12;

/// Which date a calendar edits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DateField {
    Due,
    Deadline,
}

/// `time` moved by `minutes`, staying within the day, from 09:00 when the
/// task has no time.
pub(super) fn nudge_time(time: &str, minutes: i64) -> String {
    let start = NaiveTime::parse_from_str(time, "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(MORNING, "%H:%M"))
        .unwrap_or_default();
    let minute =
        (i64::from(start.hour()) * 60 + i64::from(start.minute()) + minutes).clamp(0, 24 * 60 - 1);
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

impl CastleApp {
    /// The editor beneath `row`.
    pub(super) fn phone_detail_editor(
        &self,
        row: DetailRow,
        detail: &TaskDetail,
        fields: &TaskFields,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let editor = match row {
            DetailRow::Due => self.date_editor(DateField::Due, &fields.target_date, cx),
            DetailRow::Deadline => self.date_editor(DateField::Deadline, deadline(fields), cx),
            DetailRow::Time => self.time_editor(fields, cx),
            DetailRow::Repeat => self.schedule_editor(
                fields,
                DetailRow::Repeat,
                fields.recurrence,
                REPEATS,
                |f, r| f.recurrence = r,
                cx,
            ),
            DetailRow::Reminder => self.schedule_editor(
                fields,
                DetailRow::Reminder,
                fields.reminder_minutes,
                REMINDERS,
                |f, m| f.reminder_minutes = m,
                cx,
            ),
            DetailRow::Group => self.group_editor(fields, cx),
            DetailRow::Tags => self.tags_editor(detail, fields, library, cx),
            DetailRow::People => detail.people_input.render(
                "phone-detail-people",
                library,
                &fields.people_ids,
                self.metrics(),
                cx,
                |app, choice, cx| {
                    app.edit_phone_detail(cx, |fields| choice.apply(&mut fields.people_ids))
                },
            ),
            DetailRow::Estimate => self.estimate_editor(fields, cx),
        };
        editor.px_4().pb_4().into_any_element()
    }

    /// Closes the open editor after a choice that finishes it.
    fn close_detail_editor(&mut self) {
        if let Some(detail) = self.tasks.detail.as_mut() {
            detail.open = None;
        }
    }

    fn date_editor(&self, field: DateField, current: &str, cx: &mut Context<Self>) -> Div {
        let today = Local::now().date_naive();
        let selected = NaiveDate::parse_from_str(current, "%Y-%m-%d").ok();
        let choose = move |this: &mut Self, date: Option<NaiveDate>, cx: &mut Context<Self>| {
            this.close_detail_editor();
            this.edit_phone_detail(cx, |fields| match field {
                DateField::Due => set_due(fields, date),
                DateField::Deadline => set_reserved(
                    fields,
                    DEADLINE_TAG,
                    &date
                        .map(|date| date.format("%Y-%m-%d").to_string())
                        .unwrap_or_default(),
                ),
            });
        };
        let chips = date_choices(today)
            .into_iter()
            .enumerate()
            .map(|(index, (label, date))| {
                list_chip(("phone-detail-date-choice", index), date == selected, cx)
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| choose(this, date, cx)))
            })
            .collect::<Vec<_>>();
        let id = match field {
            DateField::Due => "phone-due-calendar",
            DateField::Deadline => "phone-deadline-calendar",
        };
        let calendar = MonthPicker::inline(
            id,
            current,
            self.metrics().menu_row,
            cx.listener(move |this, date: &str, _, cx| {
                if let Ok(date) = date.parse() {
                    choose(this, Some(date), cx);
                }
            }),
        );
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().flex().flex_wrap().gap_2().children(chips))
            .child(calendar)
    }

    fn time_editor(&self, fields: &TaskFields, cx: &mut Context<Self>) -> Div {
        let current = fields.target_time.clone();
        let set = |time: String| move |fields: &mut TaskFields| set_due_time(fields, time);
        let chips = TIMES
            .into_iter()
            .map(str::to_owned)
            .chain([String::new()])
            .enumerate()
            .map(|(index, time)| {
                let label = if time.is_empty() {
                    "No time".to_owned()
                } else {
                    time.clone()
                };
                list_chip(("phone-detail-time", index), time == current, cx)
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.close_detail_editor();
                        this.edit_phone_detail(cx, set(time.clone()));
                    }))
            })
            .collect::<Vec<_>>();
        let nudges = [(-15, "−15 min"), (15, "+15 min"), (60, "+1 h")]
            .into_iter()
            .enumerate()
            .map(|(index, (minutes, label))| {
                let current = current.clone();
                list_chip(("phone-detail-nudge", index), false, cx)
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.edit_phone_detail(cx, set(nudge_time(&current, minutes)));
                    }))
            })
            .collect::<Vec<_>>();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().flex().flex_wrap().gap_2().children(chips))
            .child(div().flex().flex_wrap().gap_2().children(nudges))
            .child(
                Picker::time("phone-detail-clock", "Due time", &current)
                    .placeholder("Choose a time")
                    .on_pick(
                        self.metrics(),
                        cx.listener(move |this, time: &str, _, cx| {
                            this.close_detail_editor();
                            this.edit_phone_detail(cx, set(time.to_owned()));
                        }),
                    ),
            )
    }

    fn schedule_editor<T: Copy + Eq + 'static, const N: usize>(
        &self,
        fields: &TaskFields,
        row: DetailRow,
        selected: Option<T>,
        options: [(Option<T>, &'static str); N],
        set: fn(&mut TaskFields, Option<T>),
        cx: &mut Context<Self>,
    ) -> Div {
        if fields.target_date.is_empty() {
            return div()
                .text_sm()
                .text_color(rgb(MUTED))
                .child("Choose a due date first.");
        }
        let choices = options
            .into_iter()
            .enumerate()
            .map(|(index, (value, label))| {
                list_chip(("phone-task-schedule", index), value == selected, cx)
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.close_detail_editor();
                        this.edit_phone_detail(cx, |f| set(f, value));
                    }))
            });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().flex().flex_wrap().gap_2().children(choices))
            .when(
                fields.target_time.is_empty() && row == DetailRow::Reminder,
                |row| {
                    row.child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child("Without a time, reminders use 09:00."),
                    )
                },
            )
    }

    fn group_editor(&self, fields: &TaskFields, cx: &mut Context<Self>) -> Div {
        let current = group(fields).to_owned();
        let choices = [None]
            .into_iter()
            .chain(self.task_group_names().into_iter().map(Some))
            .enumerate()
            .map(|(index, name)| {
                let selected = match &name {
                    Some(name) => name.eq_ignore_ascii_case(&current),
                    None => current.is_empty(),
                };
                list_chip(("phone-detail-group", index), selected, cx)
                    .label(name.clone().unwrap_or_else(|| "Inbox".into()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let name = name.clone().unwrap_or_default();
                        this.close_detail_editor();
                        this.edit_phone_detail(cx, |fields| set_reserved(fields, GROUP_TAG, &name));
                    }))
            });
        div().flex().flex_wrap().gap_2().children(choices)
    }

    fn tags_editor(
        &self,
        detail: &TaskDetail,
        fields: &TaskFields,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        let own = fields
            .tags
            .iter()
            .filter(|tag| !is_reserved(tag))
            .cloned()
            .collect::<Vec<_>>();
        // The library's most used tags that this task lacks.
        let mut counts = BTreeMap::<String, usize>::new();
        for tag in library.tasks.iter().flat_map(|task| &task.tags) {
            if !is_reserved(tag) && !own.iter().any(|own| own.eq_ignore_ascii_case(tag)) {
                *counts.entry(tag.clone()).or_default() += 1;
            }
        }
        let mut suggested = counts.into_iter().collect::<Vec<_>>();
        suggested.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
        let current = own
            .into_iter()
            .enumerate()
            .map(|(index, tag)| {
                list_chip(("phone-detail-tag", index), true, cx)
                    .accessibility_label(format!("Remove {tag}"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(format!("#{tag}"))
                            .child(icon("small-cross", 16, TEXT)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.edit_phone_detail(cx, |fields| {
                            fields.tags.retain(|known| *known != tag)
                        });
                    }))
            })
            .collect::<Vec<_>>();
        let suggestions = suggested
            .into_iter()
            .take(SUGGESTED_TAGS)
            .enumerate()
            .map(|(index, (tag, _))| {
                list_chip(("phone-detail-suggested-tag", index), false, cx)
                    .label(format!("#{tag}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.edit_phone_detail(cx, |fields| fields.tags.push(tag.clone()));
                    }))
            })
            .collect::<Vec<_>>();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().flex().flex_wrap().gap_2().children(current))
            .child(Input::new(&detail.new_tag).small())
            .child(div().flex().flex_wrap().gap_2().children(suggestions))
    }

    fn estimate_editor(&self, fields: &TaskFields, cx: &mut Context<Self>) -> Div {
        let current = fields.estimate_minutes;
        let chips = [0]
            .into_iter()
            .chain(ESTIMATES)
            .enumerate()
            .map(|(index, minutes)| {
                list_chip(("phone-detail-estimate", index), minutes == current, cx)
                    .label(estimate_label(minutes))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.close_detail_editor();
                        this.edit_phone_detail(cx, |fields| fields.estimate_minutes = minutes);
                    }))
            });
        div().flex().flex_wrap().gap_2().children(chips)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nudging_a_time_stays_within_the_day() {
        assert_eq!(nudge_time("", 15), "09:15");
        assert_eq!(nudge_time("14:50", 15), "15:05");
        assert_eq!(nudge_time("00:05", -15), "00:00");
        assert_eq!(nudge_time("23:50", 60), "23:59");
    }
}

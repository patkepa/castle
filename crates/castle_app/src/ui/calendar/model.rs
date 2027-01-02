use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use super::external::Occurrence;
use castle_runtime::{CalendarEvent, CalendarEventColor, CalendarEventRecurrence, Task};
use chrono::{Datelike, Days, Months, NaiveDate, NaiveDateTime, Timelike};

pub(super) const SLOT_MINUTES: u32 = 15;
pub(super) const DAY_END: u32 = 24 * 60;
/// Stands in for the note of an event that has not been saved.
pub(super) const DRAFT_ID: &str = "new-event";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum View {
    Day,
    Week,
    Month,
    Year,
}

impl View {
    pub(super) const ALL: [View; 4] = [Self::Day, Self::Week, Self::Month, Self::Year];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Day => "Day",
            Self::Week => "Week",
            Self::Month => "Month",
            Self::Year => "Year",
        }
    }

    pub(super) fn shift(self, date: NaiveDate, forward: bool) -> NaiveDate {
        let next = match self {
            Self::Day => shift_days(date, 1, forward),
            Self::Week => shift_days(date, 7, forward),
            Self::Month | Self::Year => {
                let months = Months::new(if self == Self::Year { 12 } else { 1 });
                if forward {
                    date.checked_add_months(months)
                } else {
                    date.checked_sub_months(months)
                }
            }
        };
        next.unwrap_or(date)
    }

    pub(super) fn period_label(self, date: NaiveDate) -> String {
        match self {
            Self::Day => date.format("%A %-d %B %Y").to_string(),
            Self::Month => date.format("%B %Y").to_string(),
            Self::Year => date.format("%Y").to_string(),
            Self::Week => {
                let start = week_start(date);
                let end = start.checked_add_days(Days::new(6)).unwrap_or(date);
                if start.year() != end.year() {
                    format!(
                        "{} to {}",
                        start.format("%-d %B %Y"),
                        end.format("%-d %B %Y")
                    )
                } else if start.month() != end.month() {
                    format!("{} to {}", start.format("%-d %B"), end.format("%-d %B %Y"))
                } else {
                    format!("{} to {}", start.day(), end.format("%-d %B %Y"))
                }
            }
        }
    }
}

fn shift_days(date: NaiveDate, amount: u64, forward: bool) -> Option<NaiveDate> {
    if forward {
        date.checked_add_days(Days::new(amount))
    } else {
        date.checked_sub_days(Days::new(amount))
    }
}

fn week_start(date: NaiveDate) -> NaiveDate {
    date.checked_sub_days(Days::new(date.weekday().num_days_from_monday().into()))
        .unwrap_or(date)
}

pub(super) fn week_days(date: NaiveDate) -> Vec<NaiveDate> {
    let first = week_start(date);
    (0..7)
        .filter_map(|offset| first.checked_add_days(Days::new(offset)))
        .collect()
}

pub(super) fn year_months(year: i32) -> impl Iterator<Item = NaiveDate> {
    (1..=12).filter_map(move |month| NaiveDate::from_ymd_opt(year, month, 1))
}

pub(in crate::ui) fn month_days(date: NaiveDate, fixed_weeks: bool) -> Vec<NaiveDate> {
    let first = date.with_day(1).unwrap_or(date);
    let first_visible = week_start(first);
    let last = first
        .checked_add_months(Months::new(1))
        .and_then(|next| next.pred_opt())
        .unwrap_or(date);
    let count = if fixed_weeks {
        42
    } else {
        (week_start(last) - first_visible).num_days().max(0) as u64 + 7
    };
    (0..count)
        .filter_map(|offset| first_visible.checked_add_days(Days::new(offset)))
        .collect()
}

#[derive(Clone, Copy)]
pub(super) struct Item<'a> {
    pub(super) note_id: &'a str,
    pub(super) title: &'a str,
    pub(super) kind: ItemKind,
    pub(super) color: Option<CalendarEventColor>,
    /// What it stands for, unless it is an event.
    pub(super) task: Option<&'a Task>,
    pub(super) external: Option<&'a Occurrence>,
    pub(super) start: u32,
    pub(super) end: u32,
    // Midnight cuts through a multi-day event without creating a draggable edge.
    pub(super) starts_here: bool,
    pub(super) ends_here: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ItemKind {
    Event,
    /// An event that has not been saved yet.
    Draft,
    Task,
    TaskStart,
    AllDayTask,
    Deadline,
}

impl<'a> Item<'a> {
    fn order(&self) -> (bool, u32, u32, &'a str) {
        (!self.all_day(), self.start, self.end, self.title)
    }

    pub(super) fn all_day(&self) -> bool {
        matches!(self.kind, ItemKind::AllDayTask | ItemKind::Deadline)
            || self.external.is_some_and(|event| event.all_day)
    }

    pub(super) fn editable_event(&self) -> bool {
        self.kind == ItemKind::Event && self.external.is_none()
    }

    pub(super) fn heading(&self) -> String {
        if self.kind == ItemKind::Deadline {
            format!("Deadline · {}", self.title)
        } else {
            self.title.to_owned()
        }
    }

    /// Whether it has come to its end.
    pub(super) fn over(&self, day: NaiveDate, now: NaiveDateTime) -> bool {
        let minute = now.hour() * 60 + now.minute();
        day < now.date() || (day == now.date() && !self.all_day() && self.end <= minute)
    }

    pub(super) fn label(&self, day: NaiveDate) -> String {
        let kind = if self.kind == ItemKind::Event {
            "Event"
        } else {
            "Task"
        };
        let mut label = format!(
            "{kind}, {}, {}, {}",
            self.title,
            day.format("%A %-d %B"),
            self.time()
        );
        if let Some(event) = self.external {
            label.push_str(&format!(", {}, read-only", event.calendar.title));
        }
        if let Some(color) = self.color {
            label.push_str(", ");
            label.push_str(super::color::name(color));
        }
        label
    }

    pub(super) fn time(&self) -> String {
        match self.kind {
            ItemKind::TaskStart => minutes_label(self.start),
            ItemKind::Deadline => "Deadline".to_owned(),
            _ if self.all_day() => "All day".to_owned(),
            _ => format!("{}–{}", minutes_label(self.start), minutes_label(self.end)),
        }
    }
}

pub(super) fn minutes_label(minutes: u32) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

pub(super) fn minute(value: &str) -> Option<u32> {
    let (hour, minute) = value.split_once(':')?;
    let hour = hour.parse::<u32>().ok()?;
    let minute = minute.parse::<u32>().ok()?;
    (hour < 24 && minute < 60).then_some(hour * 60 + minute)
}

/// The last day an event with an end date covers, and when it ends that day.
/// One that ends at midnight covers all of the day before.
pub(super) fn event_end(event: &CalendarEvent) -> Option<(NaiveDate, u32)> {
    let date = NaiveDate::parse_from_str(event.end_date.as_deref()?, "%Y-%m-%d").ok()?;
    match event.end_time.as_deref().and_then(minute) {
        None | Some(0) => Some((date.pred_opt()?, DAY_END)),
        Some(end) => Some((date, end)),
    }
}

fn parse_date(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()
}

/// Jump to the latest possible occurrence at the left edge, including a
/// continuation after repeat_until. A new weekly start supersedes an older
/// occurrence even if the older one spans more than a week.
fn visit_event<'a>(
    event: &'a CalendarEvent,
    kind: ItemKind,
    first: NaiveDate,
    last: NaiveDate,
    mut visit: impl FnMut(NaiveDate, Item<'a>),
) {
    let Some(original) = parse_date(&event.date).filter(|date| *date <= last) else {
        return;
    };
    let weekly = event.recurrence == Some(CalendarEventRecurrence::Weekly);
    let limit = if weekly {
        event
            .repeat_until
            .as_deref()
            .and_then(parse_date)
            .unwrap_or(last)
            .min(last)
    } else {
        original
    };
    if limit < original {
        return;
    }
    let elapsed = (first.min(limit) - original).num_weeks().max(0) as u64;
    let mut start_date = original + Days::new(elapsed * 7);
    let dated_end = event_end(event);
    let duration = dated_end.map_or(0, |(end, _)| (end - original).num_days().max(0) as u64);
    if !weekly && dated_end.map_or(original, |(date, _)| date.max(original)) < first {
        return;
    }
    let start_time = minute(&event.start_time);
    let explicit_end = event.end_time.as_deref().and_then(minute);
    while let Some(end_date) = start_date.checked_add_days(Days::new(duration)) {
        let next = start_date
            .checked_add_days(Days::new(7))
            .filter(|date| *date <= limit);
        let visible_end = next
            .and_then(|date| date.pred_opt())
            .unwrap_or(last)
            .min(end_date);
        for day in start_date
            .max(first)
            .iter_days()
            .take_while(|day| *day <= visible_end)
        {
            let start = if day == start_date {
                let Some(time) = start_time else { continue };
                time
            } else {
                0
            };
            let end = if day < end_date {
                DAY_END
            } else if let Some((_, end)) = dated_end {
                end
            } else if let Some(end) = explicit_end {
                if end > start { end } else { DAY_END }
            } else {
                (start + 60).min(DAY_END)
            };
            visit(
                day,
                Item {
                    note_id: &event.note_id,
                    title: &event.title,
                    kind,
                    color: event.color,
                    task: None,
                    external: None,
                    start,
                    end: end.max(start + SLOT_MINUTES).min(DAY_END),
                    starts_here: day == start_date,
                    ends_here: day == end_date,
                },
            );
        }
        let Some(date) = next else { break };
        start_date = date;
    }
}

fn visit_items<'a>(
    events: impl IntoIterator<Item = &'a CalendarEvent>,
    external: &'a [Occurrence],
    tasks: &'a [Task],
    draft: Option<&'a CalendarEvent>,
    first: NaiveDate,
    last: NaiveDate,
    mut visit: impl FnMut(NaiveDate, Item<'a>),
) {
    for event in events {
        visit_event(event, ItemKind::Event, first, last, &mut visit);
    }
    for event in external {
        // EventKit already expanded repeats. End dates, including all-day
        // events, are exclusive, so midnight belongs to the preceding day.
        let start_day = event.start.date();
        let end_day = event.last_day();
        let minutes = |time: NaiveDateTime| time.hour() * 60 + time.minute();
        for day in start_day
            .max(first)
            .iter_days()
            .take_while(|day| *day <= end_day.min(last))
        {
            let start = if day == start_day {
                minutes(event.start)
            } else {
                0
            };
            let end = if day == event.end.date() {
                minutes(event.end)
            } else {
                DAY_END
            };
            visit(
                day,
                Item {
                    note_id: &event.key,
                    title: &event.title,
                    kind: ItemKind::Event,
                    color: Some(event.calendar.color),
                    task: None,
                    external: Some(event),
                    start,
                    end: end.max(start + SLOT_MINUTES).min(DAY_END),
                    starts_here: day == start_day,
                    ends_here: day == end_day,
                },
            );
        }
    }
    if let Some(event) = draft {
        visit_event(event, ItemKind::Draft, first, last, &mut visit);
    }
    let range = first..=last;
    for task in tasks {
        let target = parse_date(&task.target_date);
        if let Some(day) = target.filter(|date| range.contains(date)) {
            let (kind, start, end) = if let Some(start) = minute(&task.target_time) {
                // A missing estimate needs a visible slot, not a fictional end time.
                if task.estimate_minutes <= 0 {
                    (ItemKind::TaskStart, start, (start + 30).min(DAY_END))
                } else {
                    let duration = task.estimate_minutes.min(i64::from(DAY_END)) as u32;
                    (ItemKind::Task, start, (start + duration).min(DAY_END))
                }
            } else {
                (ItemKind::AllDayTask, 0, 0)
            };
            visit(day, task_item(task, kind, start, end));
        }
        if let Some(day) = crate::ui::tasks::deadline_date(task)
            && Some(day) != target
            && range.contains(&day)
        {
            visit(day, task_item(task, ItemKind::Deadline, 0, 0));
        }
    }
}

fn task_item(task: &Task, kind: ItemKind, start: u32, end: u32) -> Item<'_> {
    Item {
        note_id: &task.note_id,
        title: &task.title,
        kind,
        color: None,
        task: Some(task),
        external: None,
        start,
        end,
        starts_here: true,
        ends_here: true,
    }
}

/// Dates are consecutive and ascending, so an item maps directly to its day.
pub(super) fn schedule<'a>(
    events: impl IntoIterator<Item = &'a CalendarEvent>,
    external: &'a [Occurrence],
    tasks: &'a [Task],
    draft: Option<&'a CalendarEvent>,
    dates: Vec<NaiveDate>,
) -> Vec<super::CalendarDay<'a>> {
    let (Some(&first), Some(&last)) = (dates.first(), dates.last()) else {
        return Vec::new();
    };
    let mut days = dates
        .into_iter()
        .map(|date| super::CalendarDay {
            date,
            items: Vec::new(),
        })
        .collect::<Vec<_>>();
    visit_items(events, external, tasks, draft, first, last, |day, item| {
        days[(day - first).num_days() as usize].items.push(item);
    });
    for day in &mut days {
        day.items.sort_by_key(Item::order);
    }
    days
}

/// A date with entries always has a mark, even when none have a color.
pub(super) fn busy_days(
    events: &[CalendarEvent],
    external: &[Occurrence],
    tasks: &[Task],
    first: NaiveDate,
    last: NaiveDate,
) -> HashMap<NaiveDate, Vec<CalendarEventColor>> {
    let mut busy = HashMap::new();
    visit_items(events, external, tasks, None, first, last, |day, item| {
        let colors = busy.entry(day).or_insert_with(Vec::new);
        if let Some(color) = item.color
            && !colors.contains(&color)
        {
            colors.push(color);
        }
    });
    busy
}

pub(super) const UPCOMING_DAYS: u64 = 7;
const UPCOMING_LIMIT: usize = 10;

/// The next events, scheduled tasks and deadlines by day, from now through the following week. An event that
/// spans days is listed once, on the first day it is still to come or running.
pub(super) fn upcoming<'a>(
    events: &'a [CalendarEvent],
    external: &'a [Occurrence],
    tasks: &'a [Task],
    now: NaiveDateTime,
) -> Vec<(NaiveDate, Vec<Item<'a>>)> {
    let today = now.date();
    let minute = now.hour() * 60 + now.minute();
    let mut room = UPCOMING_LIMIT;
    let dates = (0..=UPCOMING_DAYS)
        .filter_map(|offset| today.checked_add_days(Days::new(offset)))
        .collect();
    schedule(events, external, tasks, None, dates)
        .into_iter()
        .filter_map(|day| {
            let mut items = day.items;
            items.retain(|item| {
                if day.date == today {
                    item.all_day() || item.end > minute
                } else {
                    item.starts_here
                }
            });
            items.truncate(room);
            room -= items.len();
            (!items.is_empty()).then_some((day.date, items))
        })
        .collect()
}

pub(super) struct Placement<'a> {
    pub(super) item: Item<'a>,
    pub(super) lane: usize,
    pub(super) lanes: usize,
}

pub(super) fn place(items: Vec<Item<'_>>) -> Vec<Placement<'_>> {
    let mut placed: Vec<Placement<'_>> = Vec::new();
    let mut lane_ends = Vec::<u32>::new();
    let mut group_start = 0;
    for item in items {
        if !lane_ends.is_empty() && lane_ends.iter().all(|&end| end <= item.start) {
            for entry in &mut placed[group_start..] {
                entry.lanes = lane_ends.len();
            }
            lane_ends.clear();
            group_start = placed.len();
        }
        let lane = if let Some(lane) = lane_ends.iter().position(|&end| end <= item.start) {
            lane_ends[lane] = item.end;
            lane
        } else {
            lane_ends.push(item.end);
            lane_ends.len() - 1
        };
        placed.push(Placement {
            item,
            lane,
            lanes: 1,
        });
    }
    for entry in &mut placed[group_start..] {
        entry.lanes = lane_ends.len();
    }
    placed
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn event_item(event: &CalendarEvent, day: NaiveDate) -> Option<Item<'_>> {
        schedule([event], &[], &[], None, vec![day])
            .pop()?
            .items
            .pop()
    }

    fn date(value: &str) -> NaiveDate {
        NaiveDate::parse_from_str(value, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn period_navigation_respects_monday_and_leap_dates() {
        assert_eq!(week_days(date("2027-01-01"))[0], date("2026-12-28"));
        assert_eq!(
            View::Month.shift(date("2028-01-31"), true),
            date("2028-02-29")
        );
        assert_eq!(month_days(date("2027-02-01"), false).len(), 28);
        assert_eq!(month_days(date("2027-02-01"), true).len(), 42);
    }

    #[test]
    fn weekly_events_continue_after_midnight_of_the_final_occurrence() {
        let event = CalendarEvent {
            id: "event".into(),
            note_id: "note".into(),
            route: String::new(),
            date: "2026-12-07".into(),
            start_time: "23:30".into(),
            end_time: Some("00:30".into()),
            end_date: Some("2026-12-08".into()),
            recurrence: Some(CalendarEventRecurrence::Weekly),
            repeat_until: Some("2026-12-14".into()),
            title: "Test".into(),
            description: String::new(),
            kind: castle_runtime::CalendarEventKind::Work,
            color: Some(CalendarEventColor::Blue),
            people: Vec::new(),
        };
        let start = event_item(&event, date("2026-12-14")).unwrap();
        let continuation = event_item(&event, date("2026-12-15")).unwrap();
        assert_eq!(start.color, event.color);
        assert_eq!(continuation.color, event.color);
        assert!(continuation.label(date("2026-12-15")).ends_with(", Blue"));
        assert_eq!((start.start, start.end), (23 * 60 + 30, DAY_END));
        assert_eq!((continuation.start, continuation.end), (0, 30));
        assert!(start.starts_here && !start.ends_here);
        assert!(!continuation.starts_here && continuation.ends_here);
        assert!(event_item(&event, date("2026-12-21")).is_none());
    }

    #[test]
    fn overlapping_weekly_occurrences_use_the_latest_start_and_keep_the_final_tail() {
        let mut trip = event("trip", "2000-01-03", "08:00", "12:00");
        trip.end_date = Some("2000-01-12".into());
        trip.recurrence = Some(CalendarEventRecurrence::Weekly);
        trip.repeat_until = Some("2026-12-14".into());
        let draft = event("draft", "2026-12-14", "07:00", "07:30");
        let dates = date("2026-12-13").iter_days().take(12).collect();
        let days = schedule([&trip], &[], &[], Some(&draft), dates);
        assert_eq!(days[0].items[0].time(), "00:00–24:00");
        assert_eq!(days[1].items.len(), 2);
        assert!(days[1].items[0].kind == ItemKind::Draft);
        assert_eq!(days[1].items[1].time(), "08:00–24:00");
        assert_eq!(days[10].items[0].time(), "00:00–12:00");
        assert!(days[11].items.is_empty());
    }

    #[test]
    fn calendar_tasks_include_date_only_deadline_and_start_without_estimate() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        let tasks = [
            Task {
                title: "All day".into(),
                target_date: day.to_string(),
                ..Default::default()
            },
            Task {
                title: "File".into(),
                tags: vec![format!("deadline:{day}")],
                ..Default::default()
            },
            Task {
                title: "Call".into(),
                tags: vec![format!("deadline:{day}")],
                target_date: day.to_string(),
                target_time: "09:30".into(),
                ..Default::default()
            },
            Task {
                title: "Write".into(),
                tags: vec!["deadline:2026-12-23".into()],
                target_date: day.to_string(),
                target_time: "23:50".into(),
                estimate_minutes: 30,
                ..Default::default()
            },
        ];
        let items = schedule(&[], &[], &tasks, None, vec![day])
            .pop()
            .unwrap()
            .items;
        assert_eq!(
            items.iter().map(Item::time).collect::<Vec<_>>(),
            ["All day", "Deadline", "09:30", "23:50–24:00"]
        );
        let days = upcoming(&[], &[], &tasks, day.and_hms_opt(12, 0, 0).unwrap());
        assert_eq!(days.len(), 2);
        assert_eq!(
            days[0].1.iter().map(|item| item.title).collect::<Vec<_>>(),
            ["All day", "File", "Write"]
        );
        assert!(days[1].1[0].kind == ItemKind::Deadline);
        let next = day.succ_opt().unwrap();
        assert!(busy_days(&[], &[], &tasks, next, next)[&next].is_empty());
        let items = schedule(&[], &[], &tasks, None, vec![next])
            .pop()
            .unwrap()
            .items;
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Write");
        assert!(items[0].all_day());
    }

    #[test]
    fn placement_separates_overlaps_and_resets_the_next_group() {
        let item = |start, end| Item {
            note_id: "",
            title: "",
            kind: ItemKind::Event,
            color: None,
            task: None,
            external: None,
            start,
            end,
            starts_here: true,
            ends_here: true,
        };
        let placements = place(vec![item(15, 60), item(30, 45), item(45, 70), item(70, 90)]);
        assert_eq!(
            placements
                .iter()
                .map(|p| (p.lane, p.lanes))
                .collect::<Vec<_>>(),
            [(0, 2), (1, 2), (1, 2), (0, 1)]
        );
    }

    fn event(id: &str, date: &str, start: &str, end: &str) -> CalendarEvent {
        CalendarEvent {
            id: id.into(),
            note_id: id.into(),
            route: String::new(),
            date: date.into(),
            start_time: start.into(),
            end_time: Some(end.into()),
            end_date: None,
            recurrence: None,
            repeat_until: None,
            title: id.into(),
            description: String::new(),
            kind: castle_runtime::CalendarEventKind::Work,
            color: None,
            people: Vec::new(),
        }
    }

    #[test]
    fn busy_days_are_the_days_the_calendar_shows_entries() {
        let mut weekly = event("weekly", "2025-11-05", "09:00", "10:00");
        weekly.recurrence = Some(CalendarEventRecurrence::Weekly);
        let mut ended = event("ended", "2026-01-31", "23:00", "01:00");
        ended.end_date = Some("2026-02-01".into());
        ended.recurrence = Some(CalendarEventRecurrence::Weekly);
        ended.repeat_until = Some("2026-03-07".into());
        let mut trip = event("trip", "2025-12-30", "08:00", "18:00");
        trip.end_date = Some("2026-01-02".into());
        let mut away = event("away", "2026-12-30", "08:00", "18:00");
        away.end_date = Some("2027-01-04".into());
        let mut late = event("late", "2026-07-03", "20:00", "00:00");
        late.end_date = Some("2026-07-04".into());
        let events = [weekly, ended, trip, away, late];
        let tasks = [Task {
            title: "File".into(),
            tags: vec!["deadline:2026-06-12".into()],
            target_date: "2026-06-05".into(),
            ..Default::default()
        }];
        let (first, last) = (date("2026-01-01"), date("2026-12-31"));
        let shown = first
            .iter_days()
            .take_while(|day| *day <= last)
            .filter(|day| {
                !schedule(&events, &[], &tasks, None, vec![*day])[0]
                    .items
                    .is_empty()
            })
            .collect::<HashSet<_>>();
        let busy = busy_days(&events, &[], &tasks, first, last);
        assert_eq!(busy.into_keys().collect::<HashSet<_>>(), shown);
        assert!(shown.contains(&date("2026-06-12")) && shown.contains(&date("2026-03-08")));
        // An event that ends at midnight does not touch the next day.
        assert_eq!(
            event_item(&events[4], date("2026-07-03")).unwrap().time(),
            "20:00–24:00"
        );
        assert!(!shown.contains(&date("2026-07-04")));
    }

    #[test]
    fn busy_dates_show_each_chosen_color_once() {
        let day = date("2026-12-24");
        let mut lunch = event("lunch", "2026-12-24", "12:00", "13:00");
        let mut walk = event("walk", "2026-12-24", "15:00", "16:00");
        let mut dinner = event("dinner", "2026-12-24", "18:00", "19:00");
        lunch.color = Some(CalendarEventColor::Amber);
        walk.color = Some(CalendarEventColor::Green);
        dinner.color = lunch.color;
        let busy = busy_days(&[lunch, walk, dinner], &[], &[], day, day);
        assert_eq!(
            busy[&day],
            [CalendarEventColor::Amber, CalendarEventColor::Green]
        );
    }

    fn listed(events: &[CalendarEvent], now: &str) -> Vec<(String, Vec<String>)> {
        let now = NaiveDateTime::parse_from_str(now, "%Y-%m-%d %H:%M").unwrap();
        upcoming(events, &[], &[], now)
            .into_iter()
            .map(|(day, items)| {
                let titles = items.iter().map(|item| item.title.to_owned()).collect();
                (day.to_string(), titles)
            })
            .collect()
    }

    #[test]
    fn upcoming_events_leave_out_what_is_over_or_beyond_a_week() {
        let events = [
            event("over", "2026-12-22", "08:00", "09:00"),
            event("running", "2026-12-22", "11:00", "13:00"),
            event("last day", "2026-12-29", "09:00", "10:00"),
            event("too far", "2026-12-30", "09:00", "10:00"),
        ];
        assert_eq!(
            listed(&events, "2026-12-22 12:00"),
            [
                ("2026-12-22".to_owned(), vec!["running".to_owned()]),
                ("2026-12-29".to_owned(), vec!["last day".to_owned()]),
            ]
        );
        assert!(listed(&events[..1], "2026-12-22 12:00").is_empty());
    }

    #[test]
    fn upcoming_events_repeat_weekly_but_list_a_long_event_once() {
        let mut weekly = event("weekly", "2026-12-01", "09:00", "10:00");
        weekly.recurrence = Some(CalendarEventRecurrence::Weekly);
        let mut trip = event("trip", "2026-12-24", "00:00", "10:00");
        trip.end_date = Some("2026-12-26".into());
        assert_eq!(
            listed(&[weekly, trip], "2026-12-22 08:00"),
            [
                ("2026-12-22".to_owned(), vec!["weekly".to_owned()]),
                ("2026-12-24".to_owned(), vec!["trip".to_owned()]),
                ("2026-12-29".to_owned(), vec!["weekly".to_owned()]),
            ]
        );
    }

    #[test]
    fn upcoming_events_stop_at_ten() {
        let events = (0..14)
            .map(|index| {
                let day = if index < 8 {
                    "2026-12-23"
                } else {
                    "2026-12-24"
                };
                event(&format!("{index:02}"), day, "09:00", "10:00")
            })
            .collect::<Vec<_>>();
        let days = listed(&events, "2026-12-22 08:00");
        assert_eq!(
            days.iter()
                .map(|(_, items)| items.len())
                .collect::<Vec<_>>(),
            [8, 2]
        );
    }
}

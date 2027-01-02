//! The only data retained from EventKit. In particular, meeting invitations
//! are never parsed as Castle Markdown or turned into library records.
use std::{
    collections::{BTreeSet, HashSet},
    sync::LazyLock,
};

use castle_runtime::{CalendarEventColor, source_revision};
use chrono::{NaiveDateTime, TimeDelta};
use serde::Deserialize;

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Access {
    #[default]
    Ask,
    Denied,
    Restricted,
    Granted,
    Error,
}

#[derive(Clone, Deserialize)]
pub(in crate::ui::calendar) struct Calendar {
    pub id: String,
    pub title: String,
    pub account: String,
    pub color: CalendarEventColor,
}

impl Calendar {
    pub(super) fn name(&self) -> String {
        if self.account.is_empty() {
            self.title.clone()
        } else {
            format!("{} · {}", self.title, self.account)
        }
    }
}

pub(in crate::ui::calendar) struct Occurrence {
    pub key: String,
    pub calendar: Calendar,
    pub title: String,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub all_day: bool,
    pub location: String,
    pub meeting: Option<Meeting>,
}

pub(in crate::ui::calendar) struct Meeting {
    pub label: &'static str,
    pub url: String,
}

impl Occurrence {
    pub(in crate::ui::calendar) fn last_day(&self) -> chrono::NaiveDate {
        (self.end - TimeDelta::seconds(1)).date()
    }
}

impl Meeting {
    fn find(text: &str) -> Option<Self> {
        static LINKS: LazyLock<regex::Regex> =
            LazyLock::new(|| regex::Regex::new(r#"(?i)https://[^\s<>"']+"#).unwrap());
        LINKS.find_iter(text).find_map(|link| {
            let url =
                url::Url::parse(link.as_str().trim_end_matches(['.', ',', ')', ']', '>'])).ok()?;
            if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
                return None;
            }
            let host = url.domain()?;
            let path = url.path();
            let label = match host {
                "teams.microsoft.com" | "teams.live.com" | "teams.cloud.microsoft"
                    if path.starts_with("/l/meetup-join/") || path.starts_with("/meet/") =>
                {
                    "Join Teams meeting"
                }
                "meet.google.com" if path.len() > 1 => "Join Google Meet",
                _ if (host == "zoom.us" || host.ends_with(".zoom.us"))
                    && (path.starts_with("/j/") || path.starts_with("/my/")) =>
                {
                    "Join Zoom meeting"
                }
                _ => return None,
            };
            Some(Self {
                label,
                url: url.into(),
            })
        })
    }
}

#[derive(Deserialize)]
struct Event {
    calendar: String,
    id: String,
    occurrence: f64,
    title: String,
    start: String,
    end: String,
    all_day: bool,
    location: String,
    url: String,
    notes: String,
}

#[derive(Deserialize)]
struct Reply {
    access: Access,
    #[serde(default)]
    calendars: Vec<Calendar>,
    #[serde(default)]
    events: Vec<Event>,
}

#[derive(Default)]
pub(super) struct Catalog {
    pub access: Access,
    pub calendars: Vec<Calendar>,
    pub events: Vec<Occurrence>,
}

impl Catalog {
    pub(super) fn read(bytes: &[u8], ids: &BTreeSet<String>) -> Self {
        let Ok(Reply {
            access,
            mut calendars,
            events,
        }) = serde_json::from_slice(bytes)
        else {
            return Self {
                access: Access::Error,
                ..Self::default()
            };
        };
        if access != Access::Granted {
            return Self {
                access,
                ..Self::default()
            };
        }
        calendars.sort_by_cached_key(|c| (c.account.to_lowercase(), c.title.to_lowercase()));
        let mut seen = HashSet::new();
        let events = events
            .into_iter()
            .filter_map(|event| {
                if !ids.contains(&event.calendar) {
                    return None;
                }
                let calendar = calendars.iter().find(|c| c.id == event.calendar)?;
                // The mini-month, grid and Upcoming can overlap. A recurring
                // series shares an item identifier across distinct occurrences.
                let identity =
                    source_revision(&format!("{:?}", (&calendar.id, event.id, event.occurrence)));
                let key = format!("device:{identity}");
                if !seen.insert(key.clone()) {
                    return None;
                }
                let start = event.start.parse::<NaiveDateTime>().ok()?;
                let end = event.end.parse::<NaiveDateTime>().ok()?;
                let end = if end > start {
                    end
                } else {
                    // A zero-length appointment still gets a visible slot.
                    start.checked_add_signed(if event.all_day {
                        TimeDelta::days(1)
                    } else {
                        TimeDelta::minutes(15)
                    })?
                };
                let meeting = [&event.url, &event.location, &event.notes]
                    .into_iter()
                    .find_map(|value| Meeting::find(value));
                let location = if event.location.starts_with("https://") {
                    String::new()
                } else {
                    event.location
                };
                Some(Occurrence {
                    key,
                    calendar: calendar.clone(),
                    title: event.title,
                    start,
                    end,
                    all_day: event.all_day,
                    location,
                    meeting,
                })
            })
            .collect();
        Self {
            access,
            calendars,
            events,
        }
    }
}

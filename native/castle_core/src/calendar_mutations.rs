use std::sync::LazyLock;

use anyhow::{Result, ensure};
use castle_contracts::{CalendarEvent, CalendarEventKind, CalendarEventRecurrence};
use chrono::NaiveDate;
use regex::Regex;
use unicode_normalization::UnicodeNormalization;

use crate::{library_creation::snake_case, tasks::assert_time};

static FILENAME_DATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9]{4}_[0-9]{2}_[0-9]{2}_").unwrap());
static FRONTMATTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)^\x{FEFF}?---[\t ]*\r?\n(.*?)\r?\n---[\t ]*(?:\r?\n|$)").unwrap()
});
static FRONTMATTER_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([a-zA-Z_][a-zA-Z0-9_-]*)\s*:").unwrap());

#[derive(Debug, Clone)]
pub struct CalendarEventFields {
    pub title: String,
    pub description: String,
    pub date: String,
    pub start_time: String,
    pub end_time: String,
    pub end_date: String,
    pub recurrence: Option<CalendarEventRecurrence>,
    pub repeat_until: String,
    pub kind: CalendarEventKind,
    pub project_id: String,
    pub people_ids: Vec<String>,
}

impl From<&CalendarEvent> for CalendarEventFields {
    fn from(event: &CalendarEvent) -> Self {
        Self {
            title: event.title.clone(),
            description: event.description.clone(),
            date: event.date.clone(),
            start_time: event.start_time.clone(),
            end_time: event.end_time.clone().unwrap_or_default(),
            end_date: event.end_date.clone().unwrap_or_default(),
            recurrence: event.recurrence,
            repeat_until: event.repeat_until.clone().unwrap_or_default(),
            kind: event.kind,
            project_id: event
                .project
                .as_ref()
                .map(|project| project.id.clone())
                .unwrap_or_default(),
            people_ids: event
                .people
                .iter()
                .map(|person| person.note_id.clone())
                .collect(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CalendarEventEdit {
    pub note_id: String,
    pub expected_revision: String,
}

impl CalendarEventFields {
    pub fn validate(&self) -> Result<()> {
        let valid_date = |value: &str| {
            value.len() == 10
                && NaiveDate::parse_from_str(value, "%Y-%m-%d")
                    .is_ok_and(|date| date.format("%Y-%m-%d").to_string() == value)
        };
        let valid_time =
            |value: &str| value.is_ascii() && assert_time(value, "time", "Event").is_ok();
        ensure!(!self.title.trim().is_empty(), "Add a title for this event.");
        ensure!(valid_date(&self.date), "Choose a valid event date.");
        ensure!(valid_time(&self.start_time), "Choose a valid start time.");
        ensure!(
            self.end_time.is_empty() || valid_time(&self.end_time),
            "Choose a valid end time."
        );
        ensure!(
            self.end_date.is_empty() || valid_date(&self.end_date),
            "Choose a valid end date."
        );
        ensure!(
            self.end_date.is_empty() || !self.end_time.is_empty(),
            "An end date also needs an end time."
        );
        ensure!(
            self.recurrence.is_some() || self.repeat_until.is_empty(),
            "Choose weekly recurrence before setting an end date for repeats."
        );
        ensure!(
            self.repeat_until.is_empty() || valid_date(&self.repeat_until),
            "Choose a valid repeat-until date."
        );
        ensure!(
            self.repeat_until.is_empty() || self.repeat_until >= self.date,
            "The repeat-until date cannot be before the event date."
        );
        ensure!(
            self.end_date.is_empty() || self.end_date >= self.date,
            "The end date cannot be before the event date."
        );
        ensure!(
            self.end_time != self.start_time
                || (!self.end_date.is_empty() && self.end_date != self.date),
            "The end time must differ from the start time."
        );
        ensure!(
            self.end_date != self.date || self.end_time > self.start_time,
            "The end time must be later when the event ends on the same day."
        );
        Ok(())
    }

    pub(crate) fn date_slug(&self) -> String {
        self.date.replace('-', "_")
    }

    pub(crate) fn source_file(&self, stem: &str) -> String {
        format!("events/{}/{}.md", &self.date[..4], stem)
    }

    pub(crate) fn title_slug(&self) -> String {
        let slug = snake_case(&self.title.nfkc().collect::<String>());
        if slug.is_empty() {
            "event".to_owned()
        } else {
            slug
        }
    }

    pub(crate) fn destination(&self, source_file: &str) -> String {
        let filename = source_file.rsplit('/').next().unwrap_or_default();
        let stem = filename
            .strip_suffix(".md")
            .or_else(|| filename.strip_suffix(".mdx"))
            .unwrap_or(filename);
        let slug = FILENAME_DATE.replace(stem, "");
        let slug = if slug.is_empty() {
            self.title_slug()
        } else {
            slug.into_owned()
        };
        self.source_file(&format!("{}_{}", self.date_slug(), slug))
    }

    pub(crate) fn markdown(
        &self,
        id: &str,
        project: &str,
        people: &[String],
        original: &str,
    ) -> Result<String> {
        let title = self
            .title
            .split(['\r', '\n'])
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let title = title.trim();
        let quote = |value: &str| serde_json::to_string(value);
        let mut rows = vec![
            "type: calendar_event".to_owned(),
            "schema_version: 1".to_owned(),
            format!("id: {id}"),
            format!("title: {}", quote(title)?),
            format!("date: {}", quote(&self.date)?),
            format!("start: {}", quote(&self.start_time)?),
        ];
        for (key, value) in [("end", &self.end_time), ("end_date", &self.end_date)] {
            if !value.is_empty() {
                rows.push(format!("{key}: {}", quote(value)?));
            }
        }
        if self.recurrence == Some(CalendarEventRecurrence::Weekly) {
            rows.push("recurrence: weekly".into());
        }
        if !self.repeat_until.is_empty() {
            rows.push(format!("repeat_until: {}", quote(&self.repeat_until)?));
        }
        let kind = match self.kind {
            CalendarEventKind::Work => "work",
            CalendarEventKind::Social => "social",
        };
        rows.push(format!("kind: {kind}"));
        rows.extend(preserved_block(original, "timezone"));
        if !project.is_empty() {
            rows.push(format!("project: {}", quote(project)?));
        }
        if !people.is_empty() {
            rows.push(format!("people: {}", serde_json::to_string(people)?));
        }
        rows.extend(preserved_block(original, "tags"));

        let description = self.description.trim();
        let body = if description.is_empty() {
            String::new()
        } else {
            format!("\n\n{description}")
        };
        Ok(format!(
            "---\n{}\n---\n\n# {title}{body}\n",
            rows.join("\n")
        ))
    }
}

fn preserved_block(markdown: &str, key: &str) -> Option<String> {
    let frontmatter = FRONTMATTER.captures(markdown)?.get(1)?.as_str();
    let mut lines = frontmatter.lines();
    let start = lines.find(|line| {
        FRONTMATTER_KEY
            .captures(line)
            .is_some_and(|captures| &captures[1] == key)
    })?;
    Some(
        std::iter::once(start)
            .chain(lines.take_while(|line| !FRONTMATTER_KEY.is_match(line)))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

use std::sync::LazyLock;

use anyhow::{Context, Result, ensure};
use castle_contracts::{
    CalendarEvent, CalendarEventColor, CalendarEventKind, CalendarEventRecurrence,
};
use chrono::NaiveDate;
use regex::Regex;
use unicode_normalization::UnicodeNormalization;

use crate::{
    PropertyValue,
    calendar::markdown_description,
    compiler::{first_heading, repeats_title},
    frontmatter::{parse_markdown, split_frontmatter},
    library_creation::snake_case,
    normalization::first_string,
    read_properties, set_property,
    tasks::assert_time,
};

static FILENAME_DATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9]{4}_[0-9]{2}_[0-9]{2}_").unwrap());

// Version 1 readers reject unknown YAML keys for the entire library. Keep
// this optional presentation hint in a comment that those readers preserve.
const COLOR_COMMENT: &str = "# castle-event-color: ";

pub(crate) fn color_comment(line: &str) -> Option<CalendarEventColor> {
    serde_json::from_str(line.strip_prefix(COLOR_COMMENT)?).ok()
}

fn with_color(yaml: String, color: Option<CalendarEventColor>) -> Result<String> {
    if yaml.lines().find_map(color_comment) == color {
        return Ok(yaml);
    }
    let mut result = String::new();
    if let Some(color) = color {
        let newline = if yaml.contains("\r\n") { "\r\n" } else { "\n" };
        result.push_str(COLOR_COMMENT);
        result.push_str(&serde_json::to_string(&color)?);
        result.push_str(newline);
    }
    result.extend(
        yaml.split_inclusive('\n')
            .filter(|line| color_comment(line).is_none()),
    );
    Ok(result)
}

pub(crate) const EVENT_FORM_FIELDS: &[&str] = &[
    "title",
    "date",
    "start",
    "end",
    "end_date",
    "recurrence",
    "repeat_until",
    "kind",
    "color",
    "people",
    "description",
];

#[derive(Debug, Clone, PartialEq, Eq)]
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
    pub color: Option<CalendarEventColor>,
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
            color: event.color,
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

    pub(crate) fn markdown(&self, id: &str, people: &[String], original: &str) -> Result<String> {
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
        if !people.is_empty() {
            rows.push(format!("people: {}", serde_json::to_string(people)?));
        }

        let description = self.description.trim();
        if !original.is_empty() {
            return edit_event(original, &rows.join("\n"), title, description, self.color);
        }
        let body = if description.is_empty() {
            String::new()
        } else {
            format!("\n\n{description}")
        };
        Ok(format!(
            "---\n{}\n---\n\n# {title}{body}\n",
            with_color(rows.join("\n"), self.color)?
        ))
    }
}

/// Preserve the rest of the record, including the distinction between an
/// explicit description and one that the calendar reads from the body.
fn edit_event(
    original: &str,
    fields: &str,
    title: &str,
    description: &str,
    color: Option<CalendarEventColor>,
) -> Result<String> {
    let source = original.strip_prefix('\u{feff}').unwrap_or(original);
    let (yaml, body) = split_frontmatter(source).context("This event has no properties.")?;
    let old = parse_markdown(original)?.frontmatter;
    let old_title = first_string(old.get("title"));
    let separate = !first_string(old.get("description")).is_empty();
    let before = read_properties(yaml).context("This event's properties cannot be read.")?;
    let mut desired = read_properties(fields).context("Invalid event properties.")?;
    if separate && !description.is_empty() {
        desired.push(crate::Property {
            key: "description".to_owned(),
            value: PropertyValue::Text(description.to_owned()),
        });
    }
    let mut updated = yaml.to_owned();
    for &key in EVENT_FORM_FIELDS {
        let current = before.iter().find(|field| field.key == key);
        let next = desired.iter().find(|field| field.key == key);
        if current == next {
            continue;
        }
        let value = next.map(|field| match &field.value {
            // Bare dates are converted to timestamps when loading the catalog.
            PropertyValue::Date(date) => PropertyValue::Text(date.clone()),
            value => value.clone(),
        });
        updated = set_property(&updated, key, value.as_ref())?;
    }

    let start = original.find('\n').unwrap() + 1;
    let mut text = original[..start].to_owned();
    text.push_str(&with_color(updated, color)?);
    text.push_str(&original[start + yaml.len()..original.len() - body.len()]);

    let old_title = if old_title.is_empty() {
        first_heading(body)
    } else {
        old_title
    };
    let has_heading = body.trim_start().starts_with("# ");
    let mut rest = body;
    if has_heading {
        let first = body.trim_start();
        let end = first.find(['\r', '\n']).unwrap_or(first.len());
        if title != old_title && repeats_title(&first[2..end], &old_title) {
            text.push_str(&body[..body.len() - first.len()]);
            text.push_str("# ");
            text.push_str(title);
        } else {
            text.push_str(&body[..body.len() - first.len() + end]);
        }
        rest = &first[end..];
    }
    if separate || markdown_description(body) == description {
        text.push_str(rest);
    } else {
        let newline = if original[..start].ends_with("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        if !description.is_empty() {
            if has_heading {
                text.push_str(newline);
            }
            text.push_str(newline);
            text.push_str(&description.replace("\r\n", "\n").replace('\n', newline));
        }
        text.push_str(newline);
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_a_colored_event_keeps_its_yaml_readable_by_version_one_clients() {
        let fields = "type: calendar_event\nschema_version: 1\nid: event_trip\ntitle: Trip\ndate: \"2026-09-10\"\nstart: \"09:00\"\nkind: work";
        let original =
            format!("---\n{fields}\n# keep this comment\ntags: [travel]\n---\n\n# Trip\n")
                .replace('\n', "\r\n");
        let legacy = original.replace("kind: work", "kind: work\r\ncolor: violet");
        let edit = |source, color| edit_event(source, fields, "Trip", "", color).unwrap();
        let blue = edit(&legacy, Some(CalendarEventColor::Blue));
        assert_eq!(
            parse_markdown(&blue).unwrap().frontmatter,
            parse_markdown(&original).unwrap().frontmatter
        );
        assert_eq!(
            blue.lines().find_map(color_comment),
            Some(CalendarEventColor::Blue)
        );
        let red = edit(&blue, Some(CalendarEventColor::Red));
        assert_eq!(
            red.lines().filter_map(color_comment).collect::<Vec<_>>(),
            [CalendarEventColor::Red]
        );
        assert_eq!(edit(&red, None), original);
    }

    #[test]
    fn editing_an_event_preserves_a_separate_body_and_unmanaged_properties() {
        let fields = "type: calendar_event\nschema_version: 1\nid: event_trip\ntitle: New\ndate: \"2026-09-10\"\nstart: \"09:00\"\nkind: work";
        let original = format!("\u{feff}---\n{fields} # keep\nproject: Travel\ntimezone: Europe/Warsaw\ndescription: Meet here\n---\n\n# New\n\n## Notes\n\n- [x] Send details\n")
            .replace("New", "Old").replace('\n', "\r\n");
        assert_eq!(
            edit_event(&original, fields, "New", "Meet there", None).unwrap(),
            original
                .replace("Old", "New")
                .replace("Meet here", "Meet there")
        );
    }

    #[test]
    fn an_event_description_from_the_body_leaves_a_distinct_heading_alone() {
        let original = "---\ntitle: Old\n---\n\n# Agenda\n\nKeep me  \n";
        let fields = "title: New";
        assert_eq!(
            edit_event(original, fields, "New", "Keep me", None).unwrap(),
            original.replace("Old", "New")
        );
        assert_eq!(
            edit_event(original, fields, "New", "Updated", None).unwrap(),
            "---\ntitle: New\n---\n\n# Agenda\n\nUpdated\n"
        );
    }
}

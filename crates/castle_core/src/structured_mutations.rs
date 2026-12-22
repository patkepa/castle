mod coordinates;
mod recurrence;
pub use coordinates::update_person_coordinates;
pub(crate) use recurrence::reschedule_completion;

use std::sync::LazyLock;

use anyhow::{Context, Result, anyhow, bail};
use castle_contracts::{PersonFields, PersonRelation, PersonStatus, TaskFields, TaskStatus};
use regex::{Captures, Regex};
use serde_yaml::Value as Yaml;

use crate::{compiler::repeats_title, properties::set_field};

static FRONTMATTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)^(\u{FEFF}?---[\t ]*\r?\n)(.*?)(\r?\n---[\t ]*(?:\r?\n|$))")
        .expect("frontmatter regex")
});
static CHECKLIST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^(\s*[-*+]\s+\[)([ xX])(\]\s+.+?)\s*$").expect("checklist regex")
});
static CHECKLIST_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^\s*[-*+]\s+\[[ xX]\]\s+.+?(?:\r?\n|$)").expect("checklist-line regex")
});
static TASK_SLUG_SEPARATOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}]+").expect("task slug regex"));
pub(crate) struct ResolvedTaskFields<'a> {
    pub fields: &'a TaskFields,
    pub sort_order: f64,
    pub people_links: Vec<String>,
}

pub(crate) const TASK_FORM_FIELDS: &[&str] = &[
    "title",
    "description",
    "status",
    "due_date",
    "due_time",
    "recurrence",
    "reminder_minutes",
    "estimate_minutes",
    "sort_order",
    "people",
    "tags",
    "completed_at",
    "parent",
    "blocked_by",
    "related",
];

pub(crate) fn update_task_markdown(
    markdown: &str,
    resolved: ResolvedTaskFields<'_>,
    completed_date: &str,
) -> Result<String> {
    let source = split_source(markdown, "task")?;
    let fields = resolved.fields;
    let title = fields.title.trim();
    if title.is_empty() {
        bail!("A task must have a title.");
    }
    let mut frontmatter = source.frontmatter.to_owned();
    let completed_at = read_scalar(&frontmatter, "completed_at");
    frontmatter = set_scalar(&frontmatter, "title", quoted(title));
    frontmatter = set_scalar(
        &frontmatter,
        "description",
        optional_quoted(&fields.description),
    );
    frontmatter = set_scalar(
        &frontmatter,
        "status",
        Some(fields.status.as_str().to_owned()),
    );
    frontmatter = set_scalar(
        &frontmatter,
        "due_date",
        optional_quoted(&fields.target_date),
    );
    frontmatter = set_scalar(
        &frontmatter,
        "due_time",
        if fields.target_date.trim().is_empty() {
            None
        } else {
            optional_quoted(&fields.target_time)
        },
    );
    frontmatter = set_scalar(
        &frontmatter,
        "recurrence",
        fields.recurrence.map(|r| r.as_str().to_owned()),
    );
    frontmatter = set_scalar(
        &frontmatter,
        "reminder_minutes",
        fields.reminder_minutes.map(|n| n.to_string()),
    );
    frontmatter = set_scalar(
        &frontmatter,
        "estimate_minutes",
        (fields.estimate_minutes > 0).then(|| fields.estimate_minutes.to_string()),
    );
    frontmatter = set_scalar(
        &frontmatter,
        "sort_order",
        Some(format_sort_order(resolved.sort_order)),
    );
    frontmatter = set_scalar(
        &frontmatter,
        "people",
        nonempty_json_array(&resolved.people_links)?,
    );
    frontmatter = set_scalar(&frontmatter, "tags", nonempty_json_array(&fields.tags)?);
    frontmatter = set_scalar(
        &frontmatter,
        "completed_at",
        (fields.status == TaskStatus::Done)
            .then(|| {
                quoted(if completed_at.is_empty() {
                    completed_date
                } else {
                    &completed_at
                })
            })
            .flatten(),
    );
    Ok(join_source(
        &source,
        &frontmatter,
        &rename_heading(
            source.body,
            &read_scalar(source.frontmatter, "title"),
            title,
        ),
    ))
}

pub(crate) fn update_task_status_markdown(
    markdown: &str,
    status: TaskStatus,
    completed_date: &str,
) -> Result<String> {
    let source = split_source(markdown, "task")?;
    let mut frontmatter = set_scalar(
        source.frontmatter,
        "status",
        Some(status.as_str().to_owned()),
    );
    let completed_at = read_scalar(&frontmatter, "completed_at");
    frontmatter = set_scalar(
        &frontmatter,
        "completed_at",
        (status == TaskStatus::Done)
            .then(|| {
                quoted(if completed_at.is_empty() {
                    completed_date
                } else {
                    &completed_at
                })
            })
            .flatten(),
    );
    Ok(join_source(&source, &frontmatter, source.body))
}

pub(crate) fn update_task_placement_markdown(
    markdown: &str,
    status: TaskStatus,
    sort_order: f64,
    completed_date: &str,
) -> Result<String> {
    let with_status = update_task_status_markdown(markdown, status, completed_date)?;
    let source = split_source(&with_status, "task")?;
    let frontmatter = set_scalar(
        source.frontmatter,
        "sort_order",
        Some(format_sort_order(sort_order)),
    );
    Ok(join_source(&source, &frontmatter, source.body))
}

pub(crate) fn create_task_markdown(
    id: &str,
    fields: &TaskFields,
    sort_order: f64,
    people_links: &[String],
    created: &str,
) -> Result<String> {
    let title = fields.title.trim();
    if title.is_empty() {
        bail!("A task must have a title.");
    }
    let mut rows = vec![
        "type: task".to_owned(),
        "schema_version: 1".to_owned(),
        format!("id: {id}"),
        format!("title: {}", quoted(title).expect("quoted task title")),
        format!("status: {}", fields.status.as_str()),
        format!("sort_order: {}", format_sort_order(sort_order)),
        format!("created: {}", quoted(created).expect("quoted created date")),
    ];
    push_optional(&mut rows, "description", &fields.description);
    push_optional(&mut rows, "due_date", &fields.target_date);
    if !fields.target_date.trim().is_empty() {
        push_optional(&mut rows, "due_time", &fields.target_time);
    }
    if let Some(recurrence) = fields.recurrence {
        rows.push(format!("recurrence: {}", recurrence.as_str()));
    }
    if let Some(minutes) = fields.reminder_minutes {
        rows.push(format!("reminder_minutes: {minutes}"));
    }
    if fields.estimate_minutes > 0 {
        rows.push(format!("estimate_minutes: {}", fields.estimate_minutes));
    }
    if !people_links.is_empty() {
        rows.push(format!("people: {}", serde_json::to_string(people_links)?));
    }
    if !fields.tags.is_empty() {
        rows.push(format!("tags: {}", serde_json::to_string(&fields.tags)?));
    }
    if fields.status == TaskStatus::Done {
        rows.push(format!(
            "completed_at: {}",
            quoted(created).expect("quoted completed date")
        ));
    }
    Ok(format!("---\n{}\n---\n\n# {title}\n", rows.join("\n")))
}

pub(crate) fn toggle_task_checklist(markdown: &str, index: usize) -> String {
    let mut current = 0usize;
    CHECKLIST
        .replace_all(markdown, |captures: &Captures<'_>| {
            let line = captures
                .get(0)
                .map(|value| value.as_str())
                .unwrap_or_default();
            let selected = current == index;
            current += 1;
            if !selected {
                return line.to_owned();
            }
            let mark = captures.get(2).map(|value| value.as_str()).unwrap_or(" ");
            format!(
                "{}{}{}",
                captures
                    .get(1)
                    .map(|value| value.as_str())
                    .unwrap_or_default(),
                if mark.eq_ignore_ascii_case("x") {
                    " "
                } else {
                    "x"
                },
                captures
                    .get(3)
                    .map(|value| value.as_str())
                    .unwrap_or_default(),
            )
        })
        .into_owned()
}

pub(crate) fn remove_task_checklist(markdown: &str, index: usize) -> String {
    let mut current = 0usize;
    let removed = CHECKLIST_LINE
        .replace_all(markdown, |captures: &Captures<'_>| {
            let selected = current == index;
            current += 1;
            if selected {
                String::new()
            } else {
                captures
                    .get(0)
                    .map(|value| value.as_str())
                    .unwrap_or_default()
                    .to_owned()
            }
        })
        .into_owned();
    Regex::new(r"\n{3,}")
        .expect("blank-line regex")
        .replace_all(&removed, "\n\n")
        .into_owned()
}

pub(crate) fn append_task_checklist(markdown: &str, title: &str) -> String {
    let normalized = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        return markdown.to_owned();
    }
    let newline = if markdown.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let source = markdown.trim_end();
    let heading = Regex::new(r"(?im)^##\s+(?:Subtasks|Checklist)\s*$")
        .expect("checklist heading regex")
        .find(source);
    let Some(heading) = heading else {
        return format!(
            "{source}{newline}{newline}## Subtasks{newline}{newline}- [ ] {normalized}{newline}"
        );
    };
    let section_start = heading.end();
    let remaining = &source[section_start..];
    let next_section = Regex::new(r"(?m)^#{1,2}\s+.+$")
        .expect("section regex")
        .find(remaining);
    let insertion = next_section
        .map(|section| section_start + section.start())
        .unwrap_or(source.len());
    let before = source[..insertion].trim_end();
    let after = source[insertion..].trim_start();
    format!(
        "{before}{newline}{newline}- [ ] {normalized}{newline}{}",
        if after.is_empty() {
            String::new()
        } else {
            format!("{newline}{after}{newline}")
        }
    )
}

/// Reads the references written in one of a task's relation fields.
pub(crate) fn read_task_relation(markdown: &str, key: &str) -> Result<Vec<String>> {
    let source = split_source(markdown, "task")?;
    let fields: Yaml = serde_yaml::from_str(source.frontmatter)
        .context("Could not read the task's YAML frontmatter.")?;
    let values = match fields.get(key) {
        Some(Yaml::Sequence(values)) => values.iter().collect(),
        Some(value) => vec![value],
        None => Vec::new(),
    };
    Ok(values
        .into_iter()
        .filter_map(Yaml::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect())
}

/// Replaces one of a task's relation fields. `parent` holds a single
/// reference; the other fields hold a list. An empty list removes the field.
pub(crate) fn write_task_relation(
    markdown: &str,
    key: &str,
    references: &[String],
) -> Result<String> {
    let source = split_source(markdown, "task")?;
    let value = if key == crate::tasks::PARENT_KEY {
        references.first().and_then(|reference| quoted(reference))
    } else {
        nonempty_json_array(references)?
    };
    let frontmatter = set_scalar(source.frontmatter, key, value);
    Ok(join_source(&source, &frontmatter, source.body))
}

pub(crate) fn task_slug(value: &str) -> String {
    let slug = TASK_SLUG_SEPARATOR
        .replace_all(&value.to_lowercase(), "_")
        .trim_matches('_')
        .chars()
        .take(96)
        .collect::<String>();
    if slug.is_empty() {
        "new_task".to_owned()
    } else {
        slug
    }
}

pub fn read_person_fields(markdown: &str) -> Result<PersonFields> {
    let source = split_source(markdown, "person")?;
    let fields = parse_person_frontmatter(source.frontmatter)?;
    let scalar = |key| {
        fields
            .get(key)
            .and_then(Yaml::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let list = |key, fallback| {
        let values = match fields.get(key) {
            Some(Yaml::Sequence(values)) => values
                .iter()
                .filter_map(Yaml::as_str)
                .map(str::to_owned)
                .collect(),
            Some(Yaml::String(value)) => vec![value.clone()],
            _ => Vec::new(),
        };
        normalized(&values, fallback)
    };
    let location = primary_location(&fields)
        .filter(|address| !address.is_empty())
        .unwrap_or("unknown");
    let status = if scalar("status") == "former" {
        PersonStatus::Former
    } else {
        PersonStatus::Active
    };
    let relation = match scalar("relation").as_str() {
        "positive" => PersonRelation::Positive,
        "flirty" => PersonRelation::Flirty,
        "mixed" => PersonRelation::Mixed,
        "negative" => PersonRelation::Negative,
        _ => PersonRelation::Neutral,
    };
    Ok(PersonFields {
        name: scalar("name"),
        nickname: scalar("nickname"),
        birthday: scalar("birthday"),
        birthplace: scalar("birthplace"),
        nationality: scalar("nationality"),
        status,
        alignments: list("alignment", "unknown"),
        relation,
        known_from: list("known_from", "unknown"),
        company: scalar("company"),
        departments: list("department", ""),
        location: location.to_owned(),
        avatar: scalar("avatar"),
        tags: list("tags", ""),
        met: scalar("met"),
        met_through: scalar("met_through"),
        body: source
            .body
            .strip_prefix("\r\n")
            .or_else(|| source.body.strip_prefix('\n'))
            .unwrap_or(source.body)
            .to_owned(),
    })
}

fn parse_person_frontmatter(frontmatter: &str) -> Result<Yaml> {
    serde_yaml::from_str(frontmatter).context("Could not read the person's YAML frontmatter.")
}

fn primary_location_index(locations: &[Yaml]) -> Option<usize> {
    locations
        .iter()
        .position(|location| location["primary"].as_bool().unwrap_or(false))
        .or_else(|| (!locations.is_empty()).then_some(0))
}

fn primary_location(fields: &Yaml) -> Option<&str> {
    if let Some(locations) = fields["locations"].as_sequence() {
        return locations
            .get(primary_location_index(locations)?)?
            .get("address")?
            .as_str();
    }
    fields["location"].as_str()
}

pub(crate) const PERSON_FORM_FIELDS: &[&str] = &[
    "name",
    "nickname",
    "birthday",
    "birthplace",
    "nationality",
    "company",
    "avatar",
    "met",
    "met_through",
    "status",
    "alignment",
    "relation",
    "known_from",
    "department",
    "tags",
    "location",
    "locations",
    "coordinates",
];

pub(crate) fn update_person_markdown(markdown: &str, fields: &PersonFields) -> Result<String> {
    let source = split_source(markdown, "person")?;
    let name = fields.name.trim();
    if name.is_empty() {
        bail!("A person must have a name.");
    }
    let mut frontmatter = source.frontmatter.to_owned();
    let original = parse_person_frontmatter(&frontmatter)?;
    let original_name = original["name"].as_str().unwrap_or_default().to_owned();
    let name_changed = original_name != name;
    frontmatter = set_scalar(&frontmatter, "name", quoted(name));
    for (key, value) in [
        ("nickname", fields.nickname.as_str()),
        ("birthday", fields.birthday.as_str()),
        ("birthplace", fields.birthplace.as_str()),
        ("nationality", fields.nationality.as_str()),
        ("company", fields.company.as_str()),
        ("avatar", fields.avatar.as_str()),
        ("met", fields.met.as_str()),
        ("met_through", fields.met_through.as_str()),
    ] {
        frontmatter = set_scalar(&frontmatter, key, optional_quoted(value));
    }
    frontmatter = set_scalar(
        &frontmatter,
        "status",
        (fields.status == castle_contracts::PersonStatus::Former).then(|| "former".to_owned()),
    );
    frontmatter = set_block_list(
        &frontmatter,
        "alignment",
        &normalized(&fields.alignments, "unknown"),
    );
    frontmatter = set_scalar(
        &frontmatter,
        "relation",
        Some(
            serde_json::to_value(fields.relation)?
                .as_str()
                .unwrap_or("neutral")
                .to_owned(),
        ),
    );
    frontmatter = set_block_list(
        &frontmatter,
        "known_from",
        &normalized(&fields.known_from, "unknown"),
    );
    frontmatter = set_block_list(
        &frontmatter,
        "department",
        &normalized(&fields.departments, ""),
    );
    frontmatter = set_block_list(&frontmatter, "tags", &normalized(&fields.tags, ""));
    let location = if fields.location.trim().is_empty() {
        "unknown"
    } else {
        fields.location.trim()
    };
    if primary_location(&original) != Some(location) {
        frontmatter = set_person_location(&frontmatter, location, original)?;
    }

    let newline = if source.opening.ends_with("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let normalize_newline = |value: &str| value.replace("\r\n", "\n").replace('\n', newline);
    let frontmatter = normalize_newline(&frontmatter);
    let mut body = normalize_newline(&fields.body);
    if name_changed {
        body = rename_heading(&body, &original_name, name);
        body = normalize_newline(&body);
    }
    let body_ending = if body.ends_with(newline) { "" } else { newline };
    let closing_ending = if source.closing.ends_with('\n') {
        ""
    } else {
        newline
    };
    Ok(format!(
        "{}{}{}{closing_ending}{newline}{body}{body_ending}",
        source.opening, frontmatter, source.closing
    ))
}

struct SourceParts<'a> {
    opening: &'a str,
    frontmatter: &'a str,
    closing: &'a str,
    body: &'a str,
}

fn split_source<'a>(markdown: &'a str, kind: &str) -> Result<SourceParts<'a>> {
    let captures = FRONTMATTER
        .captures(markdown)
        .ok_or_else(|| anyhow!("This {kind} is missing YAML frontmatter."))?;
    let full = captures.get(0).expect("full frontmatter capture");
    Ok(SourceParts {
        opening: captures.get(1).expect("opening capture").as_str(),
        frontmatter: captures.get(2).expect("frontmatter capture").as_str(),
        closing: captures.get(3).expect("closing capture").as_str(),
        body: &markdown[full.end()..],
    })
}

fn join_source(source: &SourceParts<'_>, frontmatter: &str, body: &str) -> String {
    format!(
        "{}{}{}{}",
        source.opening, frontmatter, source.closing, body
    )
}

fn set_scalar(frontmatter: &str, key: &str, value: Option<String>) -> String {
    set_field(
        frontmatter,
        key,
        value.map(|value| vec![format!("{key}: {value}")]),
    )
}

fn set_block_list(frontmatter: &str, key: &str, values: &[String]) -> String {
    let replacement = (!values.is_empty()).then(|| {
        std::iter::once(format!("{key}:"))
            .chain(
                values
                    .iter()
                    .map(|value| format!("  - {}", quoted(value).expect("quoted list value"))),
            )
            .collect()
    });
    set_field(frontmatter, key, replacement)
}

fn read_scalar(frontmatter: &str, key: &str) -> String {
    serde_yaml::from_str::<Yaml>(frontmatter)
        .ok()
        .and_then(|fields| fields[key].as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn set_person_location(frontmatter: &str, address: &str, mut fields: Yaml) -> Result<String> {
    let Some(locations) = fields.get_mut("locations").and_then(Yaml::as_sequence_mut) else {
        let updated = set_scalar(frontmatter, "location", quoted(address));
        return Ok(set_field(&updated, "coordinates", None));
    };
    let index =
        primary_location_index(locations).context("This person has an empty locations list.")?;
    let primary = locations[index]
        .as_mapping_mut()
        .context("The primary location is invalid.")?;
    primary.insert(Yaml::String("address".into()), Yaml::String(address.into()));
    primary.remove("coordinates");
    let yaml = serde_yaml::to_string(locations)?;
    let lines = std::iter::once("locations:".to_owned())
        .chain(yaml.lines().map(|line| format!("  {line}")))
        .collect();
    Ok(set_field(frontmatter, "locations", Some(lines)))
}

/// A record form may rename the heading that supplies or repeats its title.
/// A different heading, including one later in the note, belongs to the body.
fn rename_heading(body: &str, old: &str, title: &str) -> String {
    let first = body.trim_start_matches(['\r', '\n']);
    let Some(heading) = first
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("# "))
    else {
        return body.to_owned();
    };
    if old == title || (!old.is_empty() && !repeats_title(heading, old)) {
        return body.to_owned();
    }
    let at = body.len() - first.len() + 2;
    let mut renamed = body.to_owned();
    renamed.replace_range(at..at + heading.len(), title);
    renamed
}

fn quoted(value: &str) -> Option<String> {
    Some(serde_json::to_string(value).expect("string serialization"))
}

fn optional_quoted(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| serde_json::to_string(value).expect("string serialization"))
}

fn nonempty_json_array(values: &[String]) -> Result<Option<String>> {
    if values.is_empty() {
        Ok(None)
    } else {
        Ok(Some(serde_json::to_string(values)?))
    }
}

fn push_optional(rows: &mut Vec<String>, key: &str, value: &str) {
    if let Some(value) = optional_quoted(value) {
        rows.push(format!("{key}: {value}"));
    }
}

fn normalized(values: &[String], fallback: &str) -> Vec<String> {
    let mut result = Vec::new();
    for value in values
        .iter()
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
    {
        if !result.iter().any(|item| item == value) {
            result.push(value.to_owned());
        }
    }
    if result.is_empty() && !fallback.is_empty() {
        result.push(fallback.to_owned());
    }
    result
}

fn format_sort_order(value: f64) -> String {
    let rounded = (value.max(0.0) * 1_000_000.0).round() / 1_000_000.0;
    rounded.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use castle_contracts::{PersonRelation, PersonStatus};

    #[test]
    fn task_status_and_checklist_edits_preserve_source_shape() {
        let source = "---\ntype: task\nschema_version: 1\nid: task_one\nstatus: todo\n---\n\n# One\n\n- [ ] Check\n";
        let status = update_task_status_markdown(source, TaskStatus::Done, "2026-08-03").unwrap();
        assert!(status.contains("status: done"));
        assert!(status.contains("completed_at: \"2026-08-03\""));
        assert!(toggle_task_checklist(&status, 0).contains("- [x] Check"));
    }

    #[test]
    fn task_field_updates_and_creation_are_owned_by_the_native_engine() {
        let source = "---\ntype: task\nschema_version: 1\nid: task_one\nstatus: todo\n---\n\n# Old\n\nBody.\n";
        let fields = TaskFields {
            title: "New title".to_owned(),
            description: "Description".to_owned(),
            status: TaskStatus::InProgress,
            target_date: "2026-08-05".to_owned(),
            target_time: "09:30".to_owned(),
            recurrence: None,
            reminder_minutes: None,
            estimate_minutes: 45,
            people_ids: vec!["person_alex".to_owned()],
            tags: vec!["important".to_owned()],
        };
        let updated = update_task_markdown(
            source,
            ResolvedTaskFields {
                fields: &fields,
                sort_order: 1500.5,
                people_links: vec!["[[people/alex_morgan|Alex Morgan]]".to_owned()],
            },
            "2026-08-03",
        )
        .unwrap();
        assert!(updated.contains("title: \"New title\""));
        assert!(updated.contains("status: in_progress"));
        assert!(updated.contains("sort_order: 1500.5"));
        assert!(updated.contains("# New title"));
        assert!(updated.contains("Body."));

        let created = create_task_markdown(
            "task_new_title",
            &fields,
            2000.0,
            &["[[people/alex_morgan|Alex Morgan]]".to_owned()],
            "2026-08-03",
        )
        .unwrap();
        assert!(created.contains("id: task_new_title"));
        assert!(created.contains("# New title"));
    }

    #[test]
    fn record_forms_leave_body_headings_and_unrelated_properties_alone() {
        for body in [
            "\n# Agenda\n\nText\n",
            "\nText\n\n# Old\n",
            "\nText without a heading\n",
        ] {
            assert_eq!(rename_heading(body, "Old", "New"), body);
        }
        assert_eq!(
            rename_heading("\r\n# Old\r\n", "Old", "New"),
            "\r\n# New\r\n"
        );
        let yaml = "'status': todo  # keep\r\n  # details\r\nextra: 1";
        let changed = set_scalar(yaml, "status", Some("done".into()));
        assert_eq!(changed, "status: done  # keep\r\n  # details\r\nextra: 1");
        assert_eq!(
            set_scalar(&changed, "extra", None),
            "status: done  # keep\r\n  # details"
        );
    }

    #[test]
    fn task_slugs_are_stable_snake_case() {
        assert_eq!(task_slug(" Żółta Castle task "), "żółta_castle_task");
    }

    #[test]
    fn person_fields_round_trip_inline_locations_and_preserve_line_endings() {
        let source = concat!(
            "---\r\nname: One\r\nbirthday: 1996-05-10\r\n",
            "alignment: [friend]\r\nknown_from:\r\n- community\r\n",
            "locations: [{label: Home, address: Old, primary: true}, {label: Work, address: Office}]\r\n",
            "profession: Researcher # retain this comment\r\n---\r\n\r\n# One\r\n\r\nOriginal notes.\r\n",
        );
        let mut fields = read_person_fields(source).unwrap();
        assert_eq!(fields.birthday, "1996-05-10");
        assert_eq!(fields.known_from, ["community"]);
        assert_eq!(fields.location, "Old");
        fields.name = "One $ Person".into();
        fields.location = "New home".into();
        fields.body = "# One\n\nNew notes.\n".into();
        let updated = update_person_markdown(source, &fields).unwrap();
        assert!(!updated.replace("\r\n", "").contains('\n'));
        assert!(updated.contains("profession: Researcher # retain this comment"));
        assert!(updated.contains("address: Office"));
        assert_eq!(
            read_person_fields(&updated).unwrap().body,
            "# One $ Person\r\n\r\nNew notes.\r\n"
        );
    }

    #[test]
    fn person_notes_can_edit_a_heading_without_renaming_the_record() {
        let source = "---\nname: One\nlocation: unknown\n---\n\n# One\n";
        let mut fields = read_person_fields(source).unwrap();
        fields.body = "# A different heading\n".into();
        let updated = update_person_markdown(source, &fields).unwrap();
        let fields = read_person_fields(&updated).unwrap();
        assert_eq!(fields.name, "One");
        assert_eq!(fields.body, "# A different heading\n");
    }

    #[test]
    fn person_edit_updates_only_the_primary_structured_location() {
        let source = "---\ntype: person\nschema_version: 1\nid: person_one\nname: \"One\"\nlocations:\n  - label: \"Home\"\n    address: \"Old\"\n    primary: true\n    coordinates:\n      latitude: 1\n      longitude: 2\n  - label: \"Work\"\n    address: \"Office\"\n---\n\n# One\n";
        let updated = update_person_markdown(
            source,
            &PersonFields {
                name: "New name".to_owned(),
                nickname: String::new(),
                birthday: String::new(),
                birthplace: String::new(),
                nationality: String::new(),
                status: PersonStatus::Active,
                alignments: vec!["friend".to_owned()],
                relation: PersonRelation::Positive,
                known_from: vec!["work".to_owned()],
                company: String::new(),
                departments: Vec::new(),
                location: "New home".to_owned(),
                avatar: String::new(),
                tags: Vec::new(),
                met: String::new(),
                met_through: String::new(),
                body: "# One\n".to_owned(),
            },
        )
        .unwrap();
        assert!(updated.contains("address: New home"));
        assert!(updated.contains("address: Office"));
        assert!(!updated.contains("latitude:"));
        assert!(!updated.contains("location: \"New home\""));
        assert!(updated.contains("# New name"));
    }
}

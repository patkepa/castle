use std::{
    cell::LazyCell,
    collections::{HashMap, HashSet},
    path::Path,
    sync::{Arc, LazyLock},
};

use anyhow::{Result, bail};
use regex::Regex;
use serde_json::Value;

use crate::{
    model::SourceNote, normalization::first_string, source_storage::without_markdown_extension,
};

static STABLE_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[\p{L}\p{N}]+(?:_[\p{L}\p{N}]+)*$").unwrap());
static WIKI_LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[\[([^\]|#]+)(?:#[^\]|]+)?(?:\|[^\]]+)?\]\]$").unwrap());

const SCHEMAS: [(&str, &str, &str); 3] = [
    (
        "person",
        "person_",
        include_str!("../schemas/person.schema.json"),
    ),
    ("task", "task_", include_str!("../schemas/task.schema.json")),
    (
        "calendar_event",
        "event_",
        include_str!("../schemas/calendar_event.schema.json"),
    ),
];

static RECORD_VALIDATORS: LazyLock<HashMap<&'static str, (&'static str, jsonschema::Validator)>> =
    LazyLock::new(|| {
        SCHEMAS
            .iter()
            .map(|(record_type, prefix, source)| {
                let schema = serde_json::from_str::<Value>(source)
                    .expect("embedded Castle Record schema must be valid JSON");
                let validator = jsonschema::validator_for(&schema)
                    .expect("embedded Castle Record schema must compile");
                (*record_type, (*prefix, validator))
            })
            .collect()
    });

pub(crate) fn validate_records(
    notes: &[Arc<SourceNote>],
    library_root: &Path,
) -> Result<(usize, Vec<String>)> {
    // Only records need path lookups. Plain note collections can be checked
    // in one pass without allocating a second copy of every path.
    let sources = LazyCell::new(|| {
        notes
            .iter()
            .map(|note| without_markdown_extension(&note.source_file))
            .collect::<HashSet<_>>()
    });
    let mut count = 0;
    let mut warnings = Vec::new();
    for note in notes {
        let record_type = checked_record_type(&note.frontmatter, &note.source_file)?;
        if record_type.is_empty() || record_type == "project" {
            continue;
        }
        let Some((prefix, validator)) = RECORD_VALIDATORS.get(record_type.as_str()) else {
            bail!(
                "{}: unsupported Castle Record type \"{}\"",
                note.source_file,
                record_type
            );
        };
        validate_record_location(&record_type, &note.source_file)?;
        if let Err(error) = validator.validate(&note.frontmatter) {
            bail!(
                "{}: invalid {} record: {}",
                note.source_file,
                record_type,
                error
            );
        }
        if record_type == "person" {
            validate_person_coordinates(&note.frontmatter, &note.source_file)?;
        }
        if !STABLE_ID.is_match(&note.id) {
            bail!(
                "{}: id must be a human-readable snake_case identifier",
                note.source_file
            );
        }
        if !note.id.starts_with(prefix) {
            bail!(
                "{}: {} id must start with \"{}\"",
                note.source_file,
                record_type,
                prefix
            );
        }
        count += 1;
        validate_links(
            &note.frontmatter,
            &note.source_file,
            &sources,
            library_root,
            "frontmatter",
            relation_fields(&record_type),
        )?;
        if record_type == "task" {
            collect_missing_relations(
                &note.frontmatter,
                &note.source_file,
                &sources,
                library_root,
                &mut warnings,
            )?;
        }
        collect_empty_warnings(&note.frontmatter, &note.source_file, "", &mut warnings);
    }
    Ok((count, warnings))
}

pub(crate) fn validate_record_frontmatter(
    frontmatter: &Value,
    source_file: &str,
    expected_note_id: &str,
    library_root: &Path,
) -> Result<()> {
    let record_type = checked_record_type(frontmatter, source_file)?;
    if record_type.is_empty() || record_type == "project" {
        return Ok(());
    }
    let Some((prefix, validator)) = RECORD_VALIDATORS.get(record_type.as_str()) else {
        bail!(
            "{source_file}: unsupported Castle Record type \"{}\"",
            record_type
        );
    };
    validate_record_location(&record_type, source_file)?;
    if let Err(error) = validator.validate(frontmatter) {
        bail!("{source_file}: invalid {record_type} record: {error}");
    }
    let id = first_string(frontmatter.get("id"));
    if id != expected_note_id {
        bail!("{source_file}: record id \"{id}\" does not match note id \"{expected_note_id}\"");
    }
    if !STABLE_ID.is_match(&id) {
        bail!("{source_file}: id must be a human-readable snake_case identifier");
    }
    if !id.starts_with(prefix) {
        bail!("{source_file}: {record_type} id must start with \"{prefix}\"");
    }
    if record_type == "person" {
        validate_person_coordinates(frontmatter, source_file)?;
    }
    validate_links(
        frontmatter,
        source_file,
        &HashSet::new(),
        library_root,
        "frontmatter",
        relation_fields(&record_type),
    )?;
    Ok(())
}

/// The form that owns a record's title and structured fields.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NoteForm {
    Person,
    Task,
    Event,
}

impl NoteForm {
    pub fn for_file(source_file: &str) -> Option<Self> {
        match required_record_type(source_file)? {
            "person" => Some(Self::Person),
            "task" => Some(Self::Task),
            "calendar_event" => Some(Self::Event),
            _ => None,
        }
    }

    pub fn owns(self, key: &str) -> bool {
        let fields = match self {
            Self::Person => crate::structured_mutations::PERSON_FORM_FIELDS,
            Self::Task => crate::structured_mutations::TASK_FORM_FIELDS,
            Self::Event => crate::calendar_mutations::EVENT_FORM_FIELDS,
        };
        fields.contains(&key)
    }

    /// Record schemas reject unknown keys and some fields require a list or
    /// number. The note's Add property control creates a text value.
    pub fn allows_new_text(self, key: &str) -> bool {
        let record_type = match self {
            Self::Person => "person",
            Self::Task => "task",
            Self::Event => "calendar_event",
        };
        let Some((_, _, schema)) = SCHEMAS.iter().find(|(kind, _, _)| *kind == record_type) else {
            return false;
        };
        let schema: Value = serde_json::from_str(schema).expect("valid record schema");
        !self.owns(key)
            && schema["properties"]
                .get(key)
                .is_some_and(|field| field["type"] == "string" && field.get("const").is_none())
    }
}

pub(crate) fn required_record_type(source_file: &str) -> Option<&'static str> {
    match source_file.split_once('/')? {
        ("people", file) if !file.contains('/') => Some("person"),
        ("tasks", file) if !file.contains('/') => Some("task"),
        ("events", path) if path.matches('/').count() == 1 => Some("calendar_event"),
        _ => None,
    }
}

fn checked_record_type(frontmatter: &Value, source_file: &str) -> Result<String> {
    let record_type = first_string(frontmatter.get("type"));
    if let Some(expected) = required_record_type(source_file)
        && record_type != expected
    {
        bail!("{source_file}: type must be \"{expected}\"");
    }
    Ok(record_type)
}

fn validate_record_location(record_type: &str, source_file: &str) -> Result<()> {
    if required_record_type(source_file) == Some(record_type) {
        return Ok(());
    }
    let required_root = match record_type {
        "person" => "people/",
        "task" => "tasks/",
        "calendar_event" => "events/<year>/",
        _ => "its required Castle path",
    };
    bail!("{source_file}: {record_type} records must be stored under {required_root}")
}

fn validate_person_coordinates(frontmatter: &Value, source: &str) -> Result<()> {
    if let Some(locations) = frontmatter.get("locations").and_then(Value::as_array) {
        for (index, location) in locations.iter().enumerate() {
            validate_location(
                location.get("address"),
                location.get("coordinates"),
                &format!("{source}: locations[{index}]"),
            )?;
        }
    } else {
        validate_location(
            frontmatter.get("location"),
            frontmatter.get("coordinates"),
            source,
        )?;
    }
    Ok(())
}

fn validate_location(
    location: Option<&Value>,
    coordinates: Option<&Value>,
    source: &str,
) -> Result<()> {
    let location = first_string(location);
    let known = !location.eq_ignore_ascii_case("unknown");
    if known && coordinates.is_none() {
        bail!("{source}: known location is missing generated coordinates");
    }
    if !known && coordinates.is_some() {
        bail!("{source}: omit coordinates when location is unknown");
    }
    if known
        && coordinates
            .and_then(|value| value.get("resolved_from"))
            .map(|value| first_string(Some(value)))
            .unwrap_or_default()
            != location
    {
        bail!("{source}: coordinates are stale; resolved_from must match location");
    }
    Ok(())
}

/// Task relation fields may name a task that was deleted. Castle ignores
/// such a relation and warns instead of rejecting the library, so deleting a
/// task never breaks the tasks that pointed at it.
const TASK_RELATION_FIELDS: [&str; 3] = ["parent", "blocked_by", "related"];

fn relation_fields(record_type: &str) -> &'static [&'static str] {
    if record_type == "task" {
        &TASK_RELATION_FIELDS
    } else {
        &[]
    }
}

/// Returns the library path a wiki link names, and whether it exists.
fn link_target(
    value: &str,
    source: &str,
    notes: &HashSet<&str>,
    library_root: &Path,
    field: &str,
) -> Result<(String, bool)> {
    let Some(capture) = WIKI_LINK.captures(value) else {
        bail!("{source}: {field} has an invalid wiki link");
    };
    let target = capture[1]
        .replace('\\', "/")
        .trim_start_matches('/')
        .trim_end_matches(".md")
        .to_owned();
    let exists = notes.contains(target.as_str())
        || library_root.join(&target).exists()
        || library_root.join(format!("{target}.md")).exists()
        || library_root.join(format!("{target}.mdx")).exists();
    Ok((target, exists))
}

fn collect_missing_relations(
    frontmatter: &Value,
    source: &str,
    notes: &HashSet<&str>,
    library_root: &Path,
    warnings: &mut Vec<String>,
) -> Result<()> {
    for key in TASK_RELATION_FIELDS {
        let values = match frontmatter.get(key) {
            Some(Value::Array(values)) => values.iter().collect(),
            Some(value) => vec![value],
            None => Vec::new(),
        };
        for value in values.into_iter().filter_map(Value::as_str) {
            let (target, exists) = link_target(value, source, notes, library_root, key)?;
            if !exists {
                warnings.push(format!(
                    "{source}: {key} names missing task \"{target}\"; Castle ignores it"
                ));
            }
        }
    }
    Ok(())
}

fn validate_links(
    value: &Value,
    source: &str,
    notes: &HashSet<&str>,
    library_root: &Path,
    field: &str,
    skipped: &[&str],
) -> Result<()> {
    match value {
        Value::String(value) if value.starts_with("[[") => {
            let (target, exists) = link_target(value, source, notes, library_root, field)?;
            if !exists {
                bail!("{source}: {field} references missing library file \"{target}\"");
            }
        }
        Value::Array(values) => {
            for (index, value) in values.iter().enumerate() {
                validate_links(
                    value,
                    source,
                    notes,
                    library_root,
                    &format!("{field}[{index}]"),
                    &[],
                )?;
            }
        }
        Value::Object(values) => {
            for (key, value) in values {
                if field == "frontmatter" && (key == "project" || skipped.contains(&key.as_str())) {
                    continue;
                }
                validate_links(
                    value,
                    source,
                    notes,
                    library_root,
                    &format!("{field}.{key}"),
                    &[],
                )?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn collect_empty_warnings(value: &Value, source: &str, field: &str, warnings: &mut Vec<String>) {
    match value {
        Value::String(value) if value.trim().is_empty() && !field.is_empty() => warnings.push(
            format!("{source}: omit empty optional property \"{field}\""),
        ),
        Value::Array(values) => {
            for (index, value) in values.iter().enumerate() {
                collect_empty_warnings(value, source, &format!("{field}[{index}]"), warnings);
            }
        }
        Value::Object(values) => {
            for (key, value) in values {
                let child = if field.is_empty() {
                    key.clone()
                } else {
                    format!("{field}.{key}")
                };
                collect_empty_warnings(value, source, &child, warnings);
            }
        }
        _ => {}
    }
}

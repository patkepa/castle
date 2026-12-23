//! Single properties of a note's frontmatter.
//!
//! A property is changed by replacing the lines it stands on. The result is
//! read back, so a change either is exactly what was asked for or fails.

use std::ops::Range;

use anyhow::{Context, Result, bail, ensure};
use chrono::NaiveDate;
use serde_yaml::{Mapping, Value};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PropertyValue {
    Text(String),
    /// As it is written.
    Number(String),
    /// `2026-12-22`
    Date(String),
    YesNo(bool),
    List(Vec<String>),
    Empty,
    /// Anything else, as the lines it is written on. It cannot be changed.
    Nested(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Property {
    pub key: String,
    pub value: PropertyValue,
}

/// The properties in their order. `frontmatter` is what stands between the
/// `---` lines. `None` if that is not a list of properties.
pub fn read_properties(frontmatter: &str) -> Option<Vec<Property>> {
    parse(frontmatter)?
        .iter()
        .map(|(key, value)| {
            let key = key.as_str()?.to_owned();
            let lines = &frontmatter[field_range(frontmatter, &key)?];
            let value = value_of(value, lines);
            Some(Property { key, value })
        })
        .collect()
}

/// Changes the lines of one property, or adds it at the end. `None` removes
/// it.
pub fn set_property(frontmatter: &str, key: &str, value: Option<&PropertyValue>) -> Result<String> {
    let before = read_properties(frontmatter).context("These properties cannot be read.")?;
    let range = field_range(frontmatter, key);
    let changed = match (value, range) {
        (None, None) => return Ok(frontmatter.to_owned()),
        (None, Some(range)) => {
            format!(
                "{}{}",
                &frontmatter[..range.start],
                &frontmatter[range.end..]
            )
        }
        (Some(value), Some(range)) => {
            let lines = Field::read(&frontmatter[range.clone()]).with(value)?;
            format!(
                "{}{lines}{}",
                &frontmatter[..range.start],
                &frontmatter[range.end..]
            )
        }
        (Some(value), None) => {
            let ending = ending_of(frontmatter);
            let gap = if frontmatter.is_empty() || frontmatter.ends_with('\n') {
                ""
            } else {
                ending
            };
            let line = format!("{}:{ending}", scalar(key, Place::Key));
            format!("{frontmatter}{gap}{}", Field::read(&line).with(value)?)
        }
    };

    let after = read_properties(&changed).context("This property cannot be changed here.")?;
    let is_other = |property: &&Property| property.key != key;
    let others_stay = before
        .iter()
        .filter(is_other)
        .eq(after.iter().filter(is_other));
    let found = after.iter().find(|property| property.key == key);
    ensure!(
        others_stay && found.map(|it| &it.value) == value.map(as_read).as_ref(),
        "This property cannot be changed here."
    );
    Ok(changed)
}

/// A text that is a date is read as one.
fn as_read(value: &PropertyValue) -> PropertyValue {
    match value {
        PropertyValue::Text(text) if is_date(text) => PropertyValue::Date(text.clone()),
        other => other.clone(),
    }
}

fn parse(yaml: &str) -> Option<Mapping> {
    match serde_yaml::from_str(yaml).ok()? {
        Value::Null => Some(Mapping::new()),
        Value::Mapping(mapping) => Some(mapping),
        _ => None,
    }
}

fn is_date(text: &str) -> bool {
    text.len() == 10 && NaiveDate::parse_from_str(text, "%Y-%m-%d").is_ok()
}

fn ending_of(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

fn without_ending(line: &str) -> &str {
    line.trim_end_matches(['\r', '\n'])
}

/// The key that a line begins with, and where its value starts.
fn key_of(line: &str) -> Option<(String, usize)> {
    let line = without_ending(line);
    let first = line.chars().next()?;
    if matches!(first, '"' | '\'') {
        let ends = line[1..].match_indices(first).map(|(at, _)| at + 2);
        return ends.into_iter().find_map(|end| {
            let rest = line[end..].trim_start().strip_prefix(':')?;
            let key = serde_yaml::from_str::<String>(&line[..end]).ok()?;
            (rest.is_empty() || rest.starts_with([' ', '\t']))
                .then(|| (key, line.len() - rest.len()))
        });
    }
    if first.is_whitespace() || matches!(first, '#' | '?' | '[' | '{') || line.starts_with("- ") {
        return None;
    }
    let mut colons = line.match_indices(':').map(|(at, _)| at + 1);
    let end =
        colons.find(|end| line[*end..].is_empty() || line[*end..].starts_with([' ', '\t']))?;
    Some((line[..end - 1].trim_end().to_owned(), end))
}

/// The lines that a property stands on, without what follows it.
pub(crate) fn field_range(frontmatter: &str, key: &str) -> Option<Range<usize>> {
    let mut start = None;
    let mut block_scalar = false;
    let mut end = 0;
    let mut at = 0;
    for line in frontmatter.split_inclusive('\n') {
        if let Some((found, colon)) = key_of(line) {
            if start.is_some() {
                break;
            }
            if found == key {
                start = Some(at);
                block_scalar = line[colon..].trim_start().starts_with(['|', '>']);
            }
        }
        at += line.len();
        let comment =
            line.starts_with('#') || (!block_scalar && line.trim_start().starts_with('#'));
        if start.is_some() && !line.trim().is_empty() && !comment {
            end = at;
        }
    }
    start.map(|start| start..end)
}

/// Person and task forms supply their own serialized rows. Use the same
/// property boundaries and comment handling as an edit in the note.
pub(crate) fn set_field(frontmatter: &str, key: &str, replacement: Option<Vec<String>>) -> String {
    let ending = ending_of(frontmatter);
    let Some(mut range) = field_range(frontmatter, key) else {
        let Some(rows) = replacement else {
            return frontmatter.to_owned();
        };
        let gap = if frontmatter.is_empty() || frontmatter.ends_with('\n') {
            ""
        } else {
            ending
        };
        return format!("{frontmatter}{gap}{}", rows.join(ending));
    };
    let old = &frontmatter[range.clone()];
    let mut updated = frontmatter.to_owned();
    if let Some(mut rows) = replacement {
        if let Some(first) = rows.first_mut() {
            first.push_str(Field::read(old).comment);
        }
        let mut lines = rows.join(ending);
        if old.ends_with('\n') {
            lines.push_str(ending);
        }
        updated.replace_range(range, &lines);
    } else {
        // These callers keep the last newline with the closing delimiter.
        if !old.ends_with('\n') && frontmatter[..range.start].ends_with(ending) {
            range.start -= ending.len();
        }
        updated.replace_range(range, "");
    }
    updated
}

fn value_of(value: &Value, lines: &str) -> PropertyValue {
    match value {
        Value::Null => PropertyValue::Empty,
        Value::Bool(value) => PropertyValue::YesNo(*value),
        Value::Number(number) => {
            let written = Field::read(lines).value.trim().to_owned();
            let is_plain = serde_yaml::from_str(&written).is_ok_and(|it: Value| it == *value)
                && !written.starts_with('&');
            PropertyValue::Number(if is_plain {
                written
            } else {
                number.to_string()
            })
        }
        Value::String(text) if is_date(text) => PropertyValue::Date(text.clone()),
        Value::String(text) => PropertyValue::Text(text.clone()),
        Value::Sequence(items) => items
            .iter()
            .map(item_text)
            .collect::<Option<Vec<_>>>()
            .map_or_else(
                || PropertyValue::Nested(lines.to_owned()),
                PropertyValue::List,
            ),
        Value::Mapping(_) | Value::Tagged(_) => PropertyValue::Nested(lines.to_owned()),
    }
}

fn item_text(item: &Value) -> Option<String> {
    match item {
        Value::Null => Some(String::new()),
        Value::Bool(value) => Some(value.to_string()),
        Value::Number(number) => Some(number.to_string()),
        Value::String(text) => Some(text.clone()),
        _ => None,
    }
}

/// The lines of a property, taken apart.
struct Field<'a> {
    /// Up to the value, with the spaces before it.
    key: &'a str,
    /// What stands on the first line.
    value: &'a str,
    /// With the spaces before it.
    comment: &'a str,
    /// The first line's.
    ending: &'a str,
    /// The lines below.
    rest: &'a str,
}

impl<'a> Field<'a> {
    fn read(lines: &'a str) -> Self {
        let first_end = lines.find('\n').map_or(lines.len(), |at| at + 1);
        let (first, rest) = lines.split_at(first_end);
        let line = without_ending(first);
        let colon = key_of(line).map_or(line.len(), |(_, start)| start);
        let start = line.len() - line[colon..].trim_start().len();
        // A `#` can also be part of the value.
        let whole = parse(lines).and_then(|it| it.values().next().cloned());
        let mut hashes = line[start..].match_indices('#').map(|(at, _)| start + at);
        let comment = hashes.find(|at| {
            let before = &line[start..*at];
            let is_apart = before.is_empty() || before.ends_with([' ', '\t']);
            is_apart
                && (!rest.is_empty() && before.trim().is_empty()
                    || serde_yaml::from_str::<Value>(before).ok() == whole)
        });
        // On an empty field the spacing after the colon belongs to the comment.
        let start = if comment == Some(start) { colon } else { start };
        let value_end = comment.map_or(line.len(), |at| start + line[start..at].trim_end().len());
        Self {
            key: &line[..start],
            value: line[start..value_end].trim_end(),
            comment: &line[start + line[start..value_end].trim_end().len()..],
            ending: &first[line.len()..],
            rest,
        }
    }

    /// The same lines with another value.
    fn with(&self, value: &PropertyValue) -> Result<String> {
        let on_line = |value: &str| {
            let space = if value.is_empty() || self.key.ends_with([' ', '\t']) {
                ""
            } else {
                " "
            };
            let key = if value.is_empty() {
                self.key.trim_end()
            } else {
                self.key
            };
            // Lines below that are gone took the note's last ending with them.
            let ending = if self.rest.is_empty() || self.rest.ends_with('\n') {
                self.ending
            } else {
                ""
            };
            format!("{key}{space}{value}{}{ending}", self.comment)
        };
        Ok(match value {
            PropertyValue::Empty => on_line(""),
            PropertyValue::YesNo(value) => on_line(&value.to_string()),
            PropertyValue::Number(number) => {
                let is_number = matches!(serde_yaml::from_str(number), Ok(Value::Number(_)));
                ensure!(is_number, "“{number}” is not a number.");
                on_line(number)
            }
            PropertyValue::Date(date) => {
                ensure!(is_date(date), "“{date}” is not a date like 2026-12-31.");
                match self.value.chars().next() {
                    Some(quote @ ('"' | '\'')) => on_line(&format!("{quote}{date}{quote}")),
                    _ => on_line(date),
                }
            }
            PropertyValue::Text(text) => {
                let is_single = !text.contains(|c: char| c.is_control());
                match self.value.chars().next() {
                    Some('\'') if is_single => on_line(&format!("'{}'", text.replace('\'', "''"))),
                    Some('"') => on_line(&serde_json::to_string(text)?),
                    _ => on_line(&scalar(text, Place::Line)),
                }
            }
            PropertyValue::List(items) => match self.block_items() {
                Some((indent, old)) if !items.is_empty() => {
                    let mut lines = on_line("");
                    if !lines.ends_with('\n') {
                        lines.push_str(ending_of(self.rest));
                    }
                    let ending = ending_of(self.rest);
                    let new =
                        |item: &str| format!("{indent}- {}{ending}", scalar(item, Place::Line));
                    lines.extend(reuse(items, old, new));
                    lines
                }
                _ => {
                    let new = |item: &str| scalar(item, Place::Flow);
                    let items = reuse(items, self.flow_items(), new);
                    on_line(&format!("[{}]", items.join(", ")))
                }
            },
            PropertyValue::Nested(_) => bail!("This property cannot be changed here."),
        })
    }

    /// The items of a list that has one on each line, with what stands before
    /// the first dash.
    fn block_items(&self) -> Option<(&'a str, Vec<(String, String)>)> {
        if !self.value.is_empty() {
            return None;
        }
        let first = self
            .rest
            .lines()
            .find(|line| line.trim_start().starts_with('-'))?;
        let indent = &first[..first.len() - first.trim_start().len()];
        let mut items = Vec::new();
        let mut lines = String::new();
        for line in self.rest.split_inclusive('\n') {
            lines.push_str(line);
            if !line.ends_with('\n') {
                lines.push_str(ending_of(self.rest));
            }
            let is_between = line.trim().is_empty() || line.trim_start().starts_with('#');
            if is_between {
                continue;
            }
            let item = line.strip_prefix(indent)?.strip_prefix('-')?;
            let value = serde_yaml::from_str::<Value>(without_ending(item)).ok()?;
            items.push((item_text(&value)?, std::mem::take(&mut lines)));
        }
        Some((indent, items))
    }

    /// The items of a list like `[a, b]`.
    fn flow_items(&self) -> Vec<(String, String)> {
        let inside = self
            .value
            .strip_prefix('[')
            .and_then(|value| value.strip_suffix(']'));
        let mut items = Vec::new();
        let mut quote = None;
        let mut start = 0;
        let inside = inside.unwrap_or_default();
        for (at, c) in inside.char_indices().chain([(inside.len(), ',')]) {
            match quote {
                Some(open) if c == open => quote = None,
                Some(_) => {}
                None if matches!(c, '"' | '\'') => quote = Some(c),
                None if c == ',' => {
                    let written = inside[start..at].trim();
                    let value = serde_yaml::from_str::<Value>(written).ok();
                    if let Some(value) = value.as_ref().and_then(item_text) {
                        items.push((value, written.to_owned()));
                    }
                    start = at + 1;
                }
                None => {}
            }
        }
        items.retain(|(_, written)| !written.is_empty());
        items
    }
}

/// Items that were there already stay as they were written.
fn reuse(
    items: &[String],
    mut old: Vec<(String, String)>,
    new: impl Fn(&str) -> String,
) -> Vec<String> {
    items
        .iter()
        .map(
            |item| match old.iter().position(|(value, _)| value == item) {
                Some(at) => old.remove(at).1,
                None => new(item),
            },
        )
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Key,
    Line,
    Flow,
}

/// Writes a text so that it is read as that text, without quotes if possible.
fn scalar(text: &str, context: Place) -> String {
    let is_text = |value: Option<&Value>| value.and_then(Value::as_str) == Some(text);
    // Other programs read these as yes and no.
    const WORDS: [&str; 6] = ["yes", "no", "on", "off", "y", "n"];
    let is_plain = !text.is_empty()
        && !text.contains(|c: char| c.is_control())
        && !WORDS.iter().any(|word| word.eq_ignore_ascii_case(text))
        // The compiler expands unquoted dates to midnight UTC. A title
        // such as "2026-12-22" is literal text.
        && !(context == Place::Line && is_date(text))
        && match context {
            Place::Key => {
                let line = format!("{text}: 1");
                key_of(&line).is_some_and(|(key, _)| key == text)
                    && parse(&line).is_some_and(|it| is_text(it.keys().next()))
            }
            Place::Line => {
                parse(&format!("k: {text}")).is_some_and(|it| is_text(it.values().next()))
                    && serde_yaml::from_str::<Value>(&format!("- {text}"))
                        .is_ok_and(|it| is_text(it.get(0)))
            }
            Place::Flow => serde_yaml::from_str::<Value>(&format!("[{text}, k]"))
                .is_ok_and(|it| it.as_sequence().map(Vec::len) == Some(2) && is_text(it.get(0))),
        };
    if is_plain {
        text.to_owned()
    } else {
        serde_json::Value::from(text).to_string()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn text(value: &str) -> PropertyValue {
        PropertyValue::Text(value.into())
    }

    fn list(values: &[&str]) -> PropertyValue {
        PropertyValue::List(values.iter().map(|value| (*value).into()).collect())
    }

    fn value(frontmatter: &str, key: &str) -> PropertyValue {
        let properties = read_properties(frontmatter).expect(frontmatter);
        let found = properties.into_iter().find(|property| property.key == key);
        found
            .unwrap_or_else(|| panic!("{key} in {frontmatter:?}"))
            .value
    }

    #[test]
    fn reads_every_kind_of_value() {
        let source = "\
title: Harbor walk # said Alex
\"quoted key\": 'it''s'
steps: 1200
ratio: 0.50
date: 2026-12-22
due: \"2026-12-23\"
pinned: true
nothing:
tags: [a, 'b c', 3]
aliases:
  - One
  # between
  - \"Two: three\"
people:
- '[[Alex]]'
description: >
  Folded
  text
place:
  lat: 1
  lon: 2
";
        let nested = "place:\n  lat: 1\n  lon: 2\n";
        let expected = [
            ("title", text("Harbor walk")),
            ("quoted key", text("it's")),
            ("steps", PropertyValue::Number("1200".into())),
            ("ratio", PropertyValue::Number("0.50".into())),
            ("date", PropertyValue::Date("2026-12-22".into())),
            ("due", PropertyValue::Date("2026-12-23".into())),
            ("pinned", PropertyValue::YesNo(true)),
            ("nothing", PropertyValue::Empty),
            ("tags", list(&["a", "b c", "3"])),
            ("aliases", list(&["One", "Two: three"])),
            ("people", list(&["[[Alex]]"])),
            ("description", text("Folded text\n")),
            ("place", PropertyValue::Nested(nested.into())),
        ];
        let found = read_properties(source).unwrap();
        let found = found.iter().map(|it| (&*it.key, it.value.clone()));
        assert_eq!(found.collect::<Vec<_>>(), expected);
        assert_eq!(read_properties(""), Some(Vec::new()));
        assert_eq!(read_properties("# only a comment\n"), Some(Vec::new()));
    }

    #[test]
    fn invalid_yaml_is_not_a_list_of_properties() {
        for source in [
            "a: b: c\n",
            "just text\n",
            "- a\n- b\n",
            "a: 1\na: 2\n",
            "a: [b\n",
        ] {
            assert_eq!(read_properties(source), None, "{source:?}");
            assert!(
                set_property(source, "a", Some(&text("x"))).is_err(),
                "{source:?}"
            );
        }
    }

    #[test]
    fn changing_one_property_keeps_every_other_byte() {
        let source = "# first\r\ntitle:   'A'   # why\r\n\r\ntags: [ a,b ]\r\n# above\r\naliases:\r\n    - \"One\"   # 1\r\n    - Two\r\n\r\n# below\r\nx: &anchor 1\r\ny: *anchor\r\n";
        let set = |key, value| set_property(source, key, Some(&value)).unwrap();
        assert_eq!(set("title", text("B")), source.replace("'A'", "'B'"));
        assert_eq!(
            set("aliases", list(&["Two", "One", "Three"])),
            source.replace(
                "    - \"One\"   # 1\r\n    - Two\r\n",
                "    - Two\r\n    - \"One\"   # 1\r\n    - Three\r\n"
            )
        );
        assert_eq!(
            set("tags", list(&["a", "c d"])),
            source.replace("[ a,b ]", "[a, c d]")
        );
        assert_eq!(set("new", text("word")), format!("{source}new: word\r\n"));
        assert_eq!(set("y", text("z")), source.replace("*anchor", "z"));
        // Something else needs what would be gone.
        assert!(set_property(source, "x", Some(&text("z"))).is_err());
        assert_eq!(
            set_property(source, "aliases", None).unwrap(),
            source.replace("aliases:\r\n    - \"One\"   # 1\r\n    - Two\r\n", "")
        );
    }

    #[test]
    fn inline_and_indented_comments_survive_an_edit_to_an_empty_field() {
        let source = "author:   # add a name\n  # keep this\ncity: York\n";
        assert_eq!(
            set_property(source, "author", Some(&text("Alex"))).unwrap(),
            source.replace("author:", "author: Alex")
        );
        let source = "tags: # travel\n  - walk\n  # keep this\ncity: York\n";
        assert_eq!(
            set_property(source, "tags", Some(&list(&["walk", "harbor"]))).unwrap(),
            source.replace("  - walk", "  - walk\n  - harbor")
        );
        let source = "caption: |\n  # part of the value\n";
        assert_eq!(
            set_property(source, "caption", Some(&text("Sea"))).unwrap(),
            "caption: Sea\n"
        );
    }

    #[test]
    fn lists_keep_their_form() {
        let set = |source, values: &[&str]| set_property(source, "a", Some(&list(values))).unwrap();
        assert_eq!(set("a: [x]\nb: 1\n", &["x", "z"]), "a: [x, z]\nb: 1\n");
        assert_eq!(set("a:\n- x\nb: 1\n", &["x", "z"]), "a:\n- x\n- z\nb: 1\n");
        assert_eq!(set("a:\n  - x\n", &["z"]), "a:\n  - z\n");
        assert_eq!(set("a:\n  - x\nb: 1\n", &[]), "a: []\nb: 1\n");
        assert_eq!(set("a: []\n", &["x"]), "a: [x]\n");
        assert_eq!(set("b: 1\n", &["x", "w, z"]), "b: 1\na: [x, \"w, z\"]\n");
        assert_eq!(set("a: x\n", &["x", "z"]), "a: [x, z]\n");
    }

    const ODD: [&str; 22] = [
        "yes",
        "true",
        "12",
        "1e3",
        "0x1f",
        "~",
        "null",
        "2026-12-22",
        "a: b",
        "#tag",
        "a #b",
        "\"x\"",
        "'",
        "[a]",
        "{a",
        "- a",
        "*a",
        "&a",
        "",
        " a ",
        "a\nb",
        "tab\there",
    ];

    #[test]
    fn text_that_looks_like_something_else_comes_back_as_text() {
        for odd in ODD {
            for source in [
                "",
                "title: a\n",
                "title: \"a\"\n",
                "title: 'a'\n",
                "title: >\n  a\n",
            ] {
                let changed = set_property(source, "title", Some(&text(odd))).unwrap();
                let found = value(&changed, "title");
                if odd == "2026-12-22" {
                    // Quoted or not, a date is one.
                    assert_eq!(found, PropertyValue::Date(odd.into()), "{changed:?}");
                } else {
                    assert_eq!(found, text(odd), "{changed:?}");
                }
            }
            let changed = set_property("tags: [a]\n", "tags", Some(&list(&[odd, "b"]))).unwrap();
            assert_eq!(value(&changed, "tags"), list(&[odd, "b"]), "{changed:?}");
        }
        let plain = set_property("", "title", Some(&text("Harbor walk"))).unwrap();
        assert_eq!(plain, "title: Harbor walk\n");
        // Other programs would read this as a no.
        let quoted = set_property("", "title", Some(&text("n"))).unwrap();
        assert_eq!(quoted, "title: \"n\"\n");
    }

    #[test]
    fn values_have_to_fit_their_kind() {
        let set = |value| set_property("a: 1\n", "a", Some(&value));
        assert_eq!(
            set(PropertyValue::Number("2.50".into())).unwrap(),
            "a: 2.50\n"
        );
        assert!(set(PropertyValue::Number("two".into())).is_err());
        assert_eq!(
            set(PropertyValue::Date("2026-02-28".into())).unwrap(),
            "a: 2026-02-28\n"
        );
        assert!(set(PropertyValue::Date("2026-02-30".into())).is_err());
        assert_eq!(set(PropertyValue::YesNo(false)).unwrap(), "a: false\n");
        assert_eq!(set(PropertyValue::Empty).unwrap(), "a:\n");
        assert!(set(PropertyValue::Nested("a: {b: 1}\n".into())).is_err());
        let due = set_property(
            "a: '2026-01-01' # x\n",
            "a",
            Some(&PropertyValue::Date("2026-01-02".into())),
        );
        assert_eq!(due.unwrap(), "a: '2026-01-02' # x\n");
    }

    #[test]
    fn removing_the_last_property_leaves_an_empty_frontmatter() {
        assert_eq!(set_property("a: 1\n", "a", None).unwrap(), "");
        assert_eq!(set_property("a: 1", "a", None).unwrap(), "");
        assert_eq!(
            set_property("a: 1", "b", Some(&text("x"))).unwrap(),
            "a: 1\nb: x\n"
        );
        assert_eq!(set_property("a: 1\n", "b", None).unwrap(), "a: 1\n");
    }

    fn some_value() -> impl Strategy<Value = PropertyValue> {
        let odd = || prop::sample::select(ODD.to_vec()).prop_map(str::to_owned);
        let word = || prop_oneof![odd(), "[a-zé :#,'\"-]{0,8}"];
        prop_oneof![
            word().prop_map(PropertyValue::Text),
            any::<i32>().prop_map(|number| PropertyValue::Number(number.to_string())),
            any::<bool>().prop_map(PropertyValue::YesNo),
            Just(PropertyValue::Empty),
            Just(PropertyValue::Date("2026-12-22".into())),
            prop::collection::vec(word(), 0..4).prop_map(PropertyValue::List),
        ]
    }

    proptest! {
        #[test]
        fn a_change_is_exactly_what_was_asked_for(
            start in prop::collection::vec((0..6_usize, some_value(), 0..4_usize), 0..6),
            key in 0..6_usize,
            change in prop::option::of(some_value()),
        ) {
            const KEYS: [&str; 6] = ["a", "b_c", "due date", "é", "x-1", "tags"];
            const BETWEEN: [&str; 4] = ["", "\n", "# note: x\n", "\n  # in\n"];
            let mut source = String::new();
            for (key, value, between) in &start {
                source = set_property(&source, KEYS[*key], Some(value)).unwrap();
                source.push_str(BETWEEN[*between]);
            }
            let before = read_properties(&source).unwrap();
            let changed = set_property(&source, KEYS[key], change.as_ref()).unwrap();
            let after = read_properties(&changed).unwrap();
            let others = |properties: &[Property]| {
                let others = properties.iter().filter(|it| it.key != KEYS[key]);
                others.cloned().collect::<Vec<_>>()
            };
            prop_assert_eq!(others(&before), others(&after), "{:?} {:?}", source, changed);
            let found = after.iter().find(|it| it.key == KEYS[key]).map(|it| &it.value);
            prop_assert_eq!(found.cloned(), change.as_ref().map(as_read));
            // Every line that does not belong to the property is still there.
            let of_key = field_range(&source, KEYS[key]).unwrap_or(source.len()..source.len());
            prop_assert!(changed.starts_with(&source[..of_key.start]));
            prop_assert!(changed.ends_with(&source[of_key.end..]) || change.is_some() && of_key.is_empty());
        }
    }
}

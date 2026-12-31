//! The title is part of the note's undoable frame. A matching first heading
//! keeps its original spelling and spacing until the title is changed.

use std::time::Instant;

use super::{EditorState, NoteDocument, RunKind};
use crate::{
    Property, PropertyValue, TitleSource,
    compiler::{normalize_aliases, note_title, repeats_title},
    frontmatter::{parse_markdown, split_frontmatter},
    normalization::{clean_inline_markdown, normalize_list, normalize_lookup},
    note_document::{Block, Content, Frame, NoteTitle},
    read_properties, set_property,
};
use anyhow::{Context, Result, ensure};

fn heading_lines(blocks: &[Block]) -> &str {
    blocks
        .first()
        .filter(|block| {
            block.containers.is_empty()
                && matches!(block.content, Content::Heading { level: 1, .. })
        })
        .and_then(|block| block.origin.as_ref()?.lines.as_deref())
        .unwrap_or_default()
}

impl NoteDocument {
    pub(super) fn lift_title(&mut self, file: &str) {
        if self.frame.title.is_some() {
            return;
        }
        let fields = parse_markdown(&self.frame.head)
            .map(|p| p.frontmatter)
            .unwrap_or_default();
        let (text, source) = note_title(&fields, heading_lines(&self.blocks), file);
        let has_heading = self.lift_matching_heading(&text);
        self.frame.title = Some(NoteTitle {
            text,
            source,
            has_heading,
            file: file.into(),
        });
    }

    fn lift_matching_heading(&mut self, title: &str) -> bool {
        let lines = heading_lines(&self.blocks);
        let has_heading = lines
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("# "))
            .is_some_and(|heading| !heading.trim().is_empty() && repeats_title(heading, title));
        if has_heading {
            self.frame.head.push_str(lines);
            self.blocks.remove(0);
            if let Some(origin) = self
                .blocks
                .first_mut()
                .and_then(|block| block.origin.as_mut())
            {
                self.frame.head.push_str(&origin.gap);
                origin.gap.clear();
                origin.after = None;
            }
        }
        has_heading
    }
}

impl Frame {
    fn unmarked(&self) -> &str {
        self.head.strip_prefix('\u{feff}').unwrap_or(&self.head)
    }

    fn yaml(&self) -> &str {
        split_frontmatter(self.unmarked()).map_or("", |(yaml, _)| yaml)
    }

    fn change(&mut self, key: &str, value: Option<&PropertyValue>) -> Result<()> {
        let yaml = self.yaml();
        let mut changed = set_property(yaml, key, value)?;
        if yaml == changed {
            return Ok(());
        }
        let ending = if self.ending == "\r\n" { "\r\n" } else { "\n" };
        if yaml.is_empty() && ending == "\r\n" {
            changed = changed.replace('\n', ending);
        }
        let source = self.unmarked();
        let bom = self.head.len() - source.len();
        if split_frontmatter(source).is_some() {
            let at = bom + source.find('\n').unwrap() + 1;
            self.head.replace_range(at..at + yaml.len(), &changed);
        } else {
            let header = format!("---{ending}{changed}---{ending}{ending}");
            self.head.insert_str(bom, &header);
        }
        Ok(())
    }

    fn add_alias(&mut self, alias: &str) -> Result<()> {
        let fields = parse_markdown(&self.head)?.frontmatter;
        let key = if fields.get("aliases").is_none() && fields.get("alias").is_some() {
            "alias"
        } else {
            "aliases"
        };
        let mut aliases = normalize_aliases(fields.get(key));
        if aliases
            .iter()
            .any(|old| normalize_lookup(old) == normalize_lookup(alias))
        {
            return Ok(());
        }
        let properties = read_properties(self.yaml()).context("These aliases cannot be edited.")?;
        if let Some(property) = properties.iter().find(|it| it.key == key) {
            match &property.value {
                PropertyValue::List(items) => aliases.clone_from(items),
                PropertyValue::Text(_) | PropertyValue::Date(_) | PropertyValue::Empty => {}
                _ => anyhow::bail!("These aliases cannot be edited."),
            }
        }
        aliases.push(alias.to_owned());
        self.change(key, Some(&PropertyValue::List(aliases)))
    }
}

impl EditorState {
    pub fn for_note(source: &str, file: &str) -> Self {
        let mut document = NoteDocument::read(source);
        document.lift_title(file);
        Self::new(document)
    }

    /// Edit a note whose title and properties belong to the surrounding form.
    /// A matching heading stays in the saved Markdown, outside body selections.
    pub fn for_note_body(source: &str, title: &str) -> Self {
        let mut document = NoteDocument::read_fragment(source);
        document.frame.field = true;
        document.lift_matching_heading(title);
        Self::new(document)
    }

    pub fn title(&self) -> (&str, TitleSource) {
        self.document
            .frame
            .title
            .as_ref()
            .map_or(("", TitleSource::FileName), |title| {
                (&title.text, title.source)
            })
    }

    pub fn frontmatter(&self) -> &str {
        self.document.frame.yaml()
    }

    pub fn properties(&self) -> Option<Vec<Property>> {
        read_properties(self.frontmatter())
    }

    pub fn tags(&self) -> Vec<String> {
        parse_markdown(&self.document.frame.head)
            .map(|parsed| normalize_list(parsed.frontmatter.get("tags")))
            .unwrap_or_default()
    }

    /// Keep a rename and any alias needed by incoming links in the same step.
    pub fn set_title(&mut self, text: &str, alias: Option<&str>, now: Instant) -> Result<bool> {
        let text = text.trim();
        if text.is_empty() || self.title().0 == text {
            return Ok(false);
        }
        ensure!(
            !text.contains(['\n', '\r']),
            "Use a single line for the title."
        );
        let mut frame = self.document.frame.clone();
        let mut title = frame.title.take().context("This is not a whole note.")?;
        if let Some(alias) = alias.filter(|alias| !alias.is_empty() && *alias != text) {
            frame.add_alias(alias)?;
        }
        // The compiler strips inline Markdown from headings. Keep a literal
        // property too if the heading alone would lose part of the name.
        if title.source == TitleSource::FileName
            || (title.source == TitleSource::Heading && clean_inline_markdown(text) != text)
        {
            title.source = TitleSource::Property("title");
        }
        if let TitleSource::Property(key) = title.source {
            let props =
                read_properties(frame.yaml()).context("These properties cannot be edited.")?;
            let value = match props
                .into_iter()
                .find(|it| it.key == key)
                .map(|it| it.value)
            {
                Some(PropertyValue::List(mut items)) => {
                    let old = items
                        .iter_mut()
                        .find(|item| item.trim() == title.text)
                        .context("This title is not plain text.")?;
                    text.clone_into(old);
                    PropertyValue::List(items)
                }
                Some(PropertyValue::Nested(_)) => anyhow::bail!("This title is not plain text."),
                _ => PropertyValue::Text(text.to_owned()),
            };
            frame.change(key, Some(&value))?;
        }
        if title.has_heading {
            let source = frame.unmarked();
            let body = split_frontmatter(source).map_or(source, |(_, body)| body);
            let heading = body
                .trim_start()
                .strip_prefix("# ")
                .context("The title heading is missing.")?;
            let at = frame.head.len() - heading.len();
            let len = heading.find(['\r', '\n']).unwrap_or(heading.len());
            frame.head.replace_range(at..at + len, text);
        }
        text.clone_into(&mut title.text);
        frame.title = Some(title);
        self.run(RunKind::Title, now, |state| state.swap_frame(frame));
        Ok(true)
    }

    pub fn set_property(&mut self, key: &str, value: Option<PropertyValue>) -> Result<bool> {
        ensure!(
            !key.trim().is_empty() && !key.contains(['\r', '\n']),
            "Enter a property name."
        );
        ensure!(
            !matches!(key, "id" | "type" | "schema_version"),
            "This property is locked."
        );
        ensure!(
            !matches!(self.title().1, TitleSource::Property(name) if name == key),
            "Edit the title above."
        );
        let mut frame = self.document.frame.clone();
        frame.change(key, value.as_ref())?;
        if frame == self.document.frame {
            return Ok(false);
        }
        if let Some(title) = &frame.title
            && matches!(key, "name" | "title")
        {
            let parsed = parse_markdown(&frame.head)?;
            let (new, source) = note_title(&parsed.frontmatter, &parsed.content, &title.file);
            ensure!(
                new == title.text && source == title.source,
                "Edit the title above."
            );
        }
        self.step(|state| state.swap_frame(frame));
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::{EditorState, NoteDocument, PropertyValue::*};

    fn note(source: &str) -> EditorState {
        EditorState::for_note(source, "notes/harbor_walk.md")
    }

    #[test]
    fn a_repeated_heading_is_not_among_the_blocks_and_is_written_back() {
        for source in [
            "# Walk",
            "# Walk\n",
            "\u{feff}---\r\ntitle: 'Walk'\r\n...\r\n\r\n# **WALK**\r\n \r\nBody\r\n",
        ] {
            let state = note(source);
            assert_eq!(state.title().0, "Walk");
            assert_eq!(state.document().blocks().len(), 1);
            assert_eq!(state.document().try_write().unwrap(), source);
        }
        let other = note("---\nname: One\ntitle: Two\n---\n# Three\n\nFour");
        assert_eq!(other.title(), ("One", TitleSource::Property("name")));
        assert_eq!(other.document().blocks().len(), 2);
    }

    #[test]
    fn renaming_changes_the_property_and_the_repeated_heading() {
        let source =
            "\u{feff}---\r\nname: 'Old'  # keep\r\ntitle: X\r\n...\r\n\r\n# Old\r\n\r\n*  Body";
        let mut state = note(source);
        state.set_title("New", None, Instant::now()).unwrap();
        assert_eq!(
            state.document().try_write().unwrap(),
            source.replace("Old", "New")
        );
        assert!(state.undo());
        assert_eq!(state.document().write(), source);
        assert!(state.redo());
        assert_eq!(state.title().0, "New");
    }

    #[test]
    fn punctuation_in_a_renamed_heading_survives_reopening() {
        for title in ["a_b", "[[Harbor]]", "x * y", "`code`"] {
            let mut state = note("# Old\n\nBody\n");
            state.set_title(title, None, Instant::now()).unwrap();
            let source = state.document().try_write().unwrap();
            let reopened = note(&source);
            assert_eq!(reopened.title().0, title);
            assert_eq!(reopened.document().blocks().len(), 1);
            assert!(source.ends_with(&format!("# {title}\n\nBody\n")));
        }
    }

    #[test]
    fn a_title_from_the_file_name_becomes_a_property() {
        let mut state = note("\u{feff}Text\r\n");
        assert_eq!(state.title(), ("Harbor Walk", TitleSource::FileName));
        state.set_title("2026-12-22", None, Instant::now()).unwrap();
        let saved = state.document().try_write().unwrap();
        assert_eq!(
            saved,
            "\u{feff}---\r\ntitle: \"2026-12-22\"\r\n---\r\n\r\nText\r\n"
        );
        assert_eq!(note(&saved).title().0, "2026-12-22");
        assert_eq!(
            EditorState::for_note("", "journal/2026-12-22.md").title().0,
            "2026-12-22"
        );
    }

    #[test]
    fn typing_a_title_is_one_undo_step_and_preserves_a_linked_name_once() {
        let now = Instant::now();
        let source = "---\nalias: Early, First\n---\n# Old\n\nText";
        let mut state = note(source);
        for title in ["N", "Ne", "New", "   "] {
            state.set_title(title, Some("Old"), now).unwrap();
        }
        assert_eq!(
            state.document().try_write().unwrap(),
            "---\nalias: [Early, First, Old]\n---\n# New\n\nText"
        );
        assert!(state.undo());
        assert_eq!(state.document().write(), source);
        assert!(!state.undo());
    }

    #[test]
    fn undo_goes_through_title_tags_and_body_in_order() {
        let mut state = note("# A\n\nBody\n");
        let now = Instant::now();
        state.set_title("B", None, now).unwrap();
        let titled = state.document().write();
        state
            .set_property("tags", Some(List(vec!["tag".into()])))
            .unwrap();
        let tagged = state.document().write();
        state.insert("!", now);
        assert!(state.document().try_write().unwrap().ends_with("!Body\n"));
        assert!(state.undo());
        assert_eq!(state.document().write(), tagged);
        assert!(state.undo());
        assert_eq!(state.document().write(), titled);
        assert!(state.undo());
        assert_eq!(state.document().write(), "# A\n\nBody\n");
    }

    #[test]
    fn another_version_with_another_title_can_be_taken_in() {
        let mut state = note("# Old\n\nBody\n");
        let other = "---\ntitle: New\n---\n# New\n\nBody\n";
        state.take_in(NoteDocument::read(other));
        assert_eq!(state.title().0, "New");
        assert_eq!(state.document().try_write().unwrap(), other);
        assert!(state.undo());
        assert_eq!(state.title().0, "Old");
    }

    #[test]
    fn malformed_properties_stay_intact_when_the_body_changes() {
        let mut state = note("---\nx: [\n---\n# A\n\nBody\n");
        assert!(state.properties().is_none());
        assert!(state.set_property("x", None).is_err());
        state.insert("!", Instant::now());
        assert_eq!(
            state.document().try_write().unwrap(),
            "---\nx: [\n---\n# A\n\n!Body\n"
        );
    }
}

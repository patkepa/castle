use std::sync::LazyLock;

use anyhow::{Result, ensure};
use castle_contracts::{CreateFolderInput, CreateSourceInput};
use regex::Regex;
use unicode_normalization::UnicodeNormalization;

use crate::source_storage::validate_new_source_file;

static STEM_SEPARATOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}]+").unwrap());
static FOLDER_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[\p{Ll}\p{N}]+(?:_[\p{Ll}\p{N}]+)*$").unwrap());

pub(crate) fn note_input(
    directory: &str,
    title: &str,
    mut occupied: impl FnMut(&str, &str) -> Result<bool>,
) -> Result<CreateSourceInput> {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let stem = note_stem(&title, 80);
    ensure!(
        !stem.is_empty(),
        "Use at least one letter or number in the note title."
    );
    for index in 1.. {
        let note_id = if index == 1 {
            format!("{directory}/{stem}")
        } else {
            format!("{directory}/{stem}_{index}")
        };
        let source_file = format!("{note_id}.md");
        validate_new_source_file(&source_file)?;
        if !occupied(&note_id, &source_file)? {
            return Ok(CreateSourceInput {
                note_id,
                source_file,
                markdown: format!("# {title}\n"),
            });
        }
    }
    unreachable!()
}

pub(crate) fn snake_case(value: &str) -> String {
    let lowercase = value.to_lowercase().nfc().collect::<String>();
    STEM_SEPARATOR
        .replace_all(&lowercase, "_")
        .trim_matches('_')
        .to_owned()
}

pub(crate) fn note_stem(value: &str, limit: usize) -> String {
    let slug = snake_case(value);
    let mut units = 0;
    let truncated = slug
        .chars()
        .take_while(|character| {
            units += character.len_utf16();
            units <= limit
        })
        .collect::<String>();
    truncated.trim_end_matches('_').to_owned()
}
pub(crate) fn folder_input(directory: &str, name: &str) -> Result<CreateFolderInput> {
    let name = name.trim();
    ensure!(
        FOLDER_NAME.is_match(name),
        "Use lowercase snake_case, without spaces or path separators."
    );
    Ok(CreateFolderInput {
        source_directory: format!("{directory}/{name}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_creation_matches_desktop_names_and_collision_suffixes() {
        let input = note_input("notes/research", "  Z\u{307}ółta   idea! ", |_, path| {
            Ok(path == "notes/research/żółta_idea.md")
        })
        .unwrap();
        assert_eq!(input.note_id, "notes/research/żółta_idea_2");
        assert_eq!(input.source_file, "notes/research/żółta_idea_2.md");
        assert_eq!(input.markdown, "# Z\u{307}ółta idea!\n");
        assert!(note_input("notes", "!", |_, _| Ok(false)).is_err());
        assert!(note_input("notes/../wiki", "Idea", |_, _| Ok(false)).is_err());
    }

    #[test]
    fn folder_names_follow_the_desktop_dialog() {
        assert_eq!(
            folder_input("notes", "  żółta_idea_2 ")
                .unwrap()
                .source_directory,
            "notes/żółta_idea_2"
        );
        for name in ["Upper", "../escape", "note__folder", "folder name", "name_"] {
            assert!(folder_input("notes", name).is_err());
        }
    }
}

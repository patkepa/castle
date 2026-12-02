use std::sync::LazyLock;

use castle_runtime::{
    CatalogNote, CreateSourceInput, Heading, LibraryClient, NoteContent, SourceDocument,
};

use super::markdown::{self, Block};

pub(super) use crate::route::{MARKDOWN_HELP_ID as NOTE_ID, MARKDOWN_HELP_ROUTE as ROUTE};
const SOURCE: &str = "notes/castle_help.md";
pub(super) const CONTENT_PATH: &str = "builtin:markdown_help";
const MARKDOWN: &str = include_str!("../../../../apps/desktop/src/builtins/markdown_help.md");

pub(super) static DOCUMENT: LazyLock<(CatalogNote, NoteContent)> = LazyLock::new(|| {
    let (_, body) = MARKDOWN
        .strip_prefix("---\n")
        .and_then(|markdown| markdown.split_once("\n---\n"))
        .expect("bundled Markdown help has frontmatter");
    let content = body.trim().to_owned();
    let headings = markdown::parse(&content)
        .into_iter()
        .filter_map(|block| {
            let Block::Heading {
                level,
                text,
                id,
                line,
                ..
            } = block
            else {
                return None;
            };
            Some(Heading {
                depth: level,
                label: text,
                id,
                line,
            })
        })
        .collect();
    let word_count = content.split_whitespace().count();
    (
        CatalogNote {
            id: NOTE_ID.into(),
            section: "notes".into(),
            section_label: "Notes".into(),
            relative_path: "castle_help.md".into(),
            source_file: SOURCE.into(),
            route: ROUTE.into(),
            title: "Markdown help".into(),
            excerpt: content.split("\n\n").next().unwrap_or_default().into(),
            preview: None,
            tags: vec!["castle".into(), "built-in".into()],
            aliases: Vec::new(),
            status: String::new(),
            avatar_url: String::new(),
            created_at: None,
            modified_at: "2026-08-03T00:00:00.000Z".into(),
            content_path: CONTENT_PATH.into(),
            word_count,
            reading_minutes: word_count.div_ceil(220).max(1),
            pinned: false,
            sidebar: None,
        },
        NoteContent {
            id: NOTE_ID.into(),
            content,
            headings,
            outgoing_note_ids: Vec::new(),
            backlink_note_ids: Vec::new(),
            backlinks: Vec::new(),
            related_note_ids: Vec::new(),
        },
    )
});

pub(super) fn editable_source(client: &LibraryClient) -> anyhow::Result<SourceDocument> {
    if let Ok(existing) = client.read_source(NOTE_ID) {
        return Ok(existing);
    }
    let created = client.create_source(CreateSourceInput {
        note_id: NOTE_ID.into(),
        source_file: SOURCE.into(),
        markdown: MARKDOWN.into(),
    });
    match created {
        Ok(created) => client.read_source(created.note_id),
        Err(reason) => client.read_source(NOTE_ID).or(Err(reason)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use castle_runtime::{
        ContentOperation, DeleteSourceInput, LibrarySession, LibrarySessionOptions, RuntimeEvent,
        SaveSourceInput,
    };
    use std::{fs, path::Path, time::Duration};

    #[test]
    fn bundled_help_uses_the_shared_source_and_reader_heading_ids() {
        assert_eq!(DOCUMENT.0.route, ROUTE);
        assert!(DOCUMENT.1.content.starts_with("Castle stores"));
        assert!(
            DOCUMENT
                .1
                .headings
                .iter()
                .any(|heading| heading.id == "built-in-documents-and-overrides")
        );
    }

    #[test]
    fn editing_creates_the_help_override_and_reopening_preserves_edits() {
        let temporary = tempfile::tempdir().unwrap();
        let library = temporary.path().join("library");
        fs::create_dir_all(library.join("notes")).unwrap();
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            crate::ui::import_test_project(&library),
            repository,
            temporary.path().join("cache"),
        ));
        let before = loop {
            if let RuntimeEvent::LibraryReady { snapshot, .. } =
                events.recv_timeout(Duration::from_secs(30)).unwrap()
            {
                break snapshot;
            }
        };
        let library = before.library_root();
        assert!(before.note_by_id(NOTE_ID).is_none());
        assert_eq!(
            super::super::notes::reader_note(&before, NOTE_ID)
                .unwrap()
                .content_path,
            CONTENT_PATH
        );
        assert!(!library.join(SOURCE).exists());

        let original = editable_source(&session.client()).unwrap();
        assert_eq!(original.markdown, MARKDOWN);
        assert_eq!(fs::read_to_string(library.join(SOURCE)).unwrap(), MARKDOWN);
        let custom = "# Custom help\n\nLibrary-specific instructions.\n";
        session
            .save_source(SaveSourceInput {
                note_id: original.note_id,
                source_file: original.source_file,
                expected_revision: original.revision,
                markdown: custom.into(),
            })
            .unwrap();
        let updated = editable_source(&session.client()).unwrap();
        assert_eq!(updated.markdown, custom);
        assert_eq!(fs::read_to_string(library.join(SOURCE)).unwrap(), custom);
        loop {
            if let RuntimeEvent::ContentChanged {
                operation: ContentOperation::SaveSource,
                snapshot,
                ..
            } = events.recv_timeout(Duration::from_secs(30)).unwrap()
            {
                assert_ne!(
                    super::super::notes::reader_note(&snapshot, NOTE_ID)
                        .unwrap()
                        .content_path,
                    CONTENT_PATH
                );
                assert!(
                    snapshot
                        .note_content(NOTE_ID)
                        .unwrap()
                        .content
                        .contains("Library-specific instructions.")
                );
                break;
            }
        }
        session
            .delete_source(DeleteSourceInput {
                note_id: updated.note_id,
                source_file: updated.source_file,
                expected_revision: updated.revision,
            })
            .unwrap();
        loop {
            if let RuntimeEvent::ContentChanged {
                operation: ContentOperation::DeleteSource,
                snapshot,
                ..
            } = events.recv_timeout(Duration::from_secs(30)).unwrap()
            {
                assert_eq!(
                    super::super::notes::reader_note(&snapshot, NOTE_ID)
                        .unwrap()
                        .content_path,
                    CONTENT_PATH
                );
                break;
            }
        }
        assert!(!library.join(SOURCE).exists());
        session.shutdown();
    }
}

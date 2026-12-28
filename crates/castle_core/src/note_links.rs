//! Finding `[[links]]` in Markdown source.

use std::{cell::LazyCell, collections::HashSet, ops::Range, path::Path, sync::LazyLock};

use regex::Regex;

use crate::{
    CastleCompilation, github_slug,
    wiki_links::{self, Resolution, WikiLinkIndex},
};

/// The last `[[` before the closing brackets opens the link, so a bracket
/// before it can open another kind of link around it.
static NOTE_LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(!?)\[\[([^\[\]\r\n](?:\[?[^\[\]\r\n])*)\]\]").unwrap());

/// Something written like `[[a link]]`. It may still turn out to be code.
pub(crate) struct NoteLinkSpan<'a> {
    pub span: Range<usize>,
    pub embed: bool,
    /// What stands between the brackets.
    pub contents: &'a str,
}

/// Matches arrive in byte order. Diagnostics count Unicode scalars, while
/// the editor addresses backlink columns in UTF-16 code units.
#[derive(Default)]
pub(crate) struct LinkPosition {
    offset: usize,
    line: usize,
    column: usize,
}

impl LinkPosition {
    pub fn advance(&mut self, source: &str, at: usize, width: fn(&str) -> usize) -> (usize, usize) {
        let skipped = &source[self.offset..at];
        if let Some((_, tail)) = skipped.rsplit_once('\n') {
            self.line += skipped.matches('\n').count();
            self.column = width(tail);
        } else {
            self.column += width(skipped);
        }
        self.offset = at;
        (self.line + 1, self.column + 1)
    }
}

pub(crate) fn note_link_spans(source: &str) -> impl Iterator<Item = NoteLinkSpan<'_>> {
    let mut from = 0;
    std::iter::from_fn(move || {
        loop {
            let found = NOTE_LINK.captures_at(source, from)?;
            let whole = found.get(0).unwrap();
            let contents = found.get(2).unwrap();
            let brackets = contents.start() - 2;
            if is_escaped(source, brackets) {
                // The second bracket may still open a link, as in `\[[[a]]`.
                from = brackets + 1;
                continue;
            }
            from = whole.end();
            let embed = whole.start() < brackets && !is_escaped(source, whole.start());
            let start = if embed { whole.start() } else { brackets };
            return Some(NoteLinkSpan {
                span: start..whole.end(),
                embed,
                contents: contents.as_str(),
            });
        }
    })
}

/// Finds what `[[links]]` lead to, like the compiler does.
#[derive(Debug)]
pub struct NoteLinkIndex(pub(crate) WikiLinkIndex);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedNoteLink {
    Note {
        route: String,
        title: String,
        /// The slug of the heading to go to.
        heading: Option<String>,
    },
    Asset {
        source_file: String,
    },
}

impl NoteLinkIndex {
    /// Only actual incoming links count. Text in a code sample or an
    /// identically named note elsewhere should not create a new alias.
    pub fn is_linked_by_title(&self, compilation: &CastleCompilation, id: &str) -> bool {
        let Some(note) = compilation.compiled_notes.iter().find(|note| note.id == id) else {
            return false;
        };
        if note.backlink_note_ids.is_empty() {
            return false;
        }
        let backlinks: HashSet<_> = note.backlink_note_ids.iter().collect();
        let title = wiki_links::normalize_note(&note.title);
        compilation
            .source_notes
            .iter()
            .filter(|other| other.id != id && backlinks.contains(&other.id))
            .any(|other| {
                if !other.content.contains("[[") {
                    return false;
                }
                let protected =
                    LazyCell::new(|| crate::markdown_math::literal_ranges(&other.content, true));
                note_link_spans(&other.content).any(|link| {
                    let target = wiki_links::parse_target(link.contents).target;
                    !target.is_empty()
                        && wiki_links::normalize_note(&target) == title
                        && !crate::markdown_math::contains_offset(&protected, link.span.start)
                        && matches!(self.resolve(link.contents, link.embed, &other.source_file),
                        Some(ResolvedNoteLink::Note { route, .. }) if route == note.route)
                })
            })
    }

    pub fn new(compilation: &CastleCompilation) -> Self {
        Self(wiki_links::create_index(
            &compilation.source_notes,
            &compilation.asset_files,
            &compilation.library_root,
        ))
    }

    /// `target` can end in a `#heading`. `source_file` is the note it is in.
    pub fn resolve(
        &self,
        target: &str,
        embed: bool,
        source_file: &str,
    ) -> Option<ResolvedNoteLink> {
        let index = &self.0;
        let parsed = wiki_links::parse_target(target);
        if parsed.target.is_empty() && parsed.heading.is_empty() {
            return None;
        }
        if embed && Path::new(&parsed.target).extension().is_some() {
            let found = wiki_links::resolve_asset(&parsed.target, source_file, index);
            let Resolution::Resolved(asset) = found else {
                return None;
            };
            return Some(ResolvedNoteLink::Asset {
                source_file: index.assets[asset].clone(),
            });
        }
        let note = if parsed.target.is_empty() {
            source_file
        } else {
            &parsed.target
        };
        let note = match wiki_links::resolve_note(note, source_file, index) {
            Resolution::Resolved(note) => note,
            Resolution::Ambiguous(candidates) => candidates[0],
            Resolution::Unresolved => return None,
        };
        let note = &index.notes[note];
        Some(ResolvedNoteLink::Note {
            route: note.route.clone(),
            title: note.title.clone(),
            heading: (!parsed.heading.is_empty()).then(|| github_slug(&parsed.heading)),
        })
    }
}

pub(crate) fn is_escaped(source: &str, index: usize) -> bool {
    !source.as_bytes()[..index]
        .iter()
        .rev()
        .take_while(|byte| **byte == b'\\')
        .count()
        .is_multiple_of(2)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::{
        Atom, Block, CompileOptions, Content, NoteDocument, compile_library, wiki_links::asset_url,
    };

    fn copy_tree(source: &Path, destination: &Path) {
        fs::create_dir_all(destination).unwrap();
        for entry in fs::read_dir(source).unwrap() {
            let entry = entry.unwrap();
            let target = destination.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_tree(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    fn atoms(block: &Block) -> Vec<&Atom> {
        let texts = match block.content() {
            Content::Table(table) => table.rows.iter().flat_map(|row| row.cells()).collect(),
            _ => Vec::from_iter(block.text()),
        };
        texts.into_iter().flat_map(|text| &text.atoms).collect()
    }

    #[test]
    fn the_editor_and_compiler_agree_on_every_example_title() {
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let temporary = tempfile::tempdir().unwrap();
        let library = temporary.path().join("library");
        copy_tree(&repository.join("examples/library"), &library);
        let compilation = compile_library(&CompileOptions::new(&library, &repository)).unwrap();
        for note in &compilation.knowledge_base.notes {
            let source = fs::read_to_string(library.join(&note.source_file)).unwrap();
            let editor = crate::EditorState::for_note(&source, &note.source_file);
            assert_eq!(editor.title().0, note.title, "{}", note.source_file);
            assert_eq!(
                editor.document().try_write().unwrap(),
                source,
                "{}",
                note.source_file
            );
        }
    }

    #[test]
    fn detects_title_links_but_ignores_code_and_other_targets() {
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let temporary = tempfile::tempdir().unwrap();
        let library = temporary.path().join("library");
        let notes = library.join("notes");
        fs::create_dir_all(&notes).unwrap();
        fs::write(notes.join("walk.md"), "# Harbor Walk\n").unwrap();
        fs::write(notes.join("boats.md"), "# Small Boats\n").unwrap();
        fs::write(
            notes.join("today.md"),
            "[[Harbor Walk#Map|here]] and [[boats]], `[[Small Boats]]`",
        )
        .unwrap();
        let compilation = compile_library(&CompileOptions::new(&library, &repository)).unwrap();
        let index = NoteLinkIndex::new(&compilation);
        assert!(index.is_linked_by_title(&compilation, "notes/walk"));
        assert!(!index.is_linked_by_title(&compilation, "notes/boats"));
    }

    #[test]
    fn resolves_every_example_link_like_the_compiler() {
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let temporary = tempfile::tempdir().unwrap();
        let library = temporary.path().join("library");
        copy_tree(&repository.join("examples/library"), &library);
        let compilation = compile_library(&CompileOptions::new(&library, &repository)).unwrap();
        let index = NoteLinkIndex::new(&compilation);
        let mut checked = 0;
        for (source, compiled) in compilation
            .source_notes
            .iter()
            .zip(&compilation.compiled_notes)
        {
            assert_eq!(source.source_file, compiled.source_file);
            let document = NoteDocument::read(&source.content);
            for atom in document.blocks().iter().flat_map(atoms) {
                let Atom::NoteLink { target, embed, .. } = atom else {
                    continue;
                };
                let link = index
                    .resolve(target, *embed, &source.source_file)
                    .unwrap_or_else(|| panic!("{target} in {}", source.source_file));
                let expected = match link {
                    ResolvedNoteLink::Note {
                        route,
                        heading: None,
                        ..
                    } => format!("]({route})"),
                    ResolvedNoteLink::Note {
                        route,
                        heading: Some(heading),
                        ..
                    } => format!("]({route}#{heading})"),
                    ResolvedNoteLink::Asset { source_file } => {
                        format!("]({})", asset_url(&source_file))
                    }
                };
                assert!(
                    compiled.content.contains(&expected),
                    "{target} in {} should be {expected}",
                    source.source_file
                );
                checked += 1;
            }
        }
        assert!(checked > 40, "only {checked} links were checked");
    }

    #[test]
    fn finds_links_after_brackets_that_open_nothing() {
        let found = |source| {
            note_link_spans(source)
                .map(|link| (link.contents, link.embed, link.span.start))
                .collect::<Vec<_>>()
        };
        assert_eq!(found("`x[[` [[a|b]]"), [("a|b", false, 6)]);
        assert_eq!(found(r"\[[[a]]"), [("a", false, 2)]);
        assert_eq!(found(r"![[a]] \![[b]]"), [("a", true, 0), ("b", false, 9)]);
        assert_eq!(found(r"\[[a]] [[]]"), []);
    }
}

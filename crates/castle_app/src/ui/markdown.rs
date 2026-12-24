mod commonmark;
pub(super) mod math;
const MAX_CONTAINER_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Block {
    Heading {
        line: usize,
        level: usize,
        text: String,
        id: String,
        parts: Vec<Inline>,
    },
    Paragraph(Vec<Inline>),
    List {
        start: Option<usize>,
        items: Vec<ListItem>,
    },
    Quote(Vec<Block>),
    Code {
        language: String,
        code: String,
    },
    Table {
        alignments: Vec<TableAlignment>,
        headers: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
    },
    Image {
        alt: String,
        source: String,
    },
    Footnotes(Vec<Footnote>),
    Rule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TableAlignment {
    Default,
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ListItem {
    pub(super) checked: Option<bool>,
    pub(super) blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Footnote {
    pub(super) number: usize,
    pub(super) references: usize,
    pub(super) blocks: Vec<Block>,
}

pub(super) fn list_marker_label(
    start: Option<usize>,
    index: usize,
    checked: Option<bool>,
) -> String {
    let number = start.map(|start| format!("{}.", start.saturating_add(index)));
    match (number, checked) {
        (Some(number), Some(checked)) => format!("{number} {}", if checked { "☑" } else { "☐" }),
        (Some(number), None) => number,
        (None, Some(true)) => "☑".into(),
        (None, Some(false)) => "☐".into(),
        (None, None) => "•".into(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Inline {
    Text(String),
    Strong(Vec<Inline>),
    Emphasis(Vec<Inline>),
    Strike(Vec<Inline>),
    Code(String),
    Math {
        latex: String,
        display: bool,
    },
    Break,
    FootnoteReference {
        number: usize,
        occurrence: usize,
    },
    Image {
        alt: String,
        source: String,
    },
    Link {
        label: Vec<Inline>,
        target: String,
        position: Option<LinkPosition>,
    },
    InternalLink {
        label: String,
        note_id: String,
        heading: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LinkPosition {
    line: usize,
    column: usize,
}

impl LinkPosition {
    pub(super) fn from_anchor(anchor: &str) -> Option<Self> {
        let (line, column) = anchor.strip_prefix("link-occurrence-")?.split_once('-')?;
        Some(Self {
            line: line.parse().ok()?,
            column: column.parse().ok()?,
        })
    }
}

pub(super) fn parse(markdown: &str) -> Vec<Block> {
    commonmark::parse(markdown)
}

fn internal_note_id(target: &str) -> Option<String> {
    let path = target.split('#').next().unwrap_or(target);
    path.strip_prefix("/notes/")
        .map(|id| id.trim_end_matches('/').to_owned())
}

pub(super) fn relative_source(source_file: &str, path: &str) -> String {
    let directory = source_file
        .rsplit_once('/')
        .map_or("", |(parent, _)| parent);
    let mut segments = Vec::new();
    for part in directory.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            _ => segments.push(part),
        }
    }
    segments.join("/")
}

#[cfg(test)]
mod tests {
    use super::{Block, Inline, TableAlignment, list_marker_label, parse, relative_source};

    fn parse_inline(source: &str) -> Vec<Inline> {
        fn clear_positions(parts: &mut [Inline]) {
            for part in parts {
                match part {
                    Inline::Link {
                        label, position, ..
                    } => {
                        *position = None;
                        clear_positions(label);
                    }
                    Inline::Strong(parts) | Inline::Emphasis(parts) | Inline::Strike(parts) => {
                        clear_positions(parts);
                    }
                    _ => {}
                }
            }
        }

        let mut blocks = parse(source);
        let [Block::Paragraph(parts)] = blocks.as_mut_slice() else {
            panic!("expected an inline paragraph: {blocks:#?}");
        };
        clear_positions(parts);
        std::mem::take(parts)
    }

    #[test]
    fn math_is_opaque_to_markdown_and_preserves_surrounding_links() {
        let parts = parse_inline(r"Pay $5 for $x_i * y_j$ or `$z$` and [[Next]].");
        assert!(
            matches!(parts.as_slice(), [
            Inline::Text(price),
            Inline::Math { latex, display: false },
            Inline::Text(_), Inline::Code(code), Inline::Text(_),
            Inline::InternalLink { note_id, .. }, Inline::Text(_)
        ] if price == "Pay $5 for " && latex == "x_i * y_j" && code == "$z$" && note_id == "Next"),
            "{parts:?}"
        );
        let latex = r"\frac{1}{\sqrt{2}}";
        for source in [format!("$${latex}$$"), format!("$$\n{latex}\n$$")] {
            assert_eq!(
                parse_inline(&source),
                [Inline::Math {
                    latex: latex.into(),
                    display: true
                }]
            );
        }
    }

    #[test]
    fn renders_the_shared_reader_parity_fixture() {
        let blocks = parse(include_str!(
            "../../../../fixtures/markdown/reader-parity.md"
        ));
        let [
            Block::Table {
                alignments,
                headers,
                rows,
            },
            Block::Heading { line: 5, .. },
            Block::Paragraph(invalid_table),
            Block::Paragraph(references),
            Block::Image { alt, source },
            Block::Paragraph(link),
            Block::Paragraph(inline_image),
            Block::Quote(quote),
            Block::Paragraph(html),
        ] = blocks.as_slice()
        else {
            panic!("unexpected blocks: {blocks:#?}");
        };
        assert_eq!(
            *alignments,
            [
                TableAlignment::Left,
                TableAlignment::Center,
                TableAlignment::Right
            ]
        );
        assert_eq!(headers.len(), 3);
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows[0],
            [vec![Inline::Text("Short row".into())], vec![], vec![]]
        );
        assert_eq!(rows[1].len(), 3);
        let url = "https://example.com/guide?a=1&b=2";
        assert!(matches!(rows[1][0].as_slice(), [Inline::Link { target, .. }] if target == url));
        assert_eq!(rows[1][1], [Inline::Code("a|b".into())]);
        assert_eq!(rows[1][2], [Inline::Text("🚀".into())]);
        assert_eq!(
            invalid_table,
            &[
                Inline::Text("| Wrong | Width |".into()),
                Inline::Break,
                Inline::Text("| - | - | - |".into()),
            ]
        );
        let display = references
            .iter()
            .map(|part| match part {
                Inline::Text(text) | Inline::Code(text) => text.as_str(),
                _ => panic!("unexpected inline: {part:?}"),
            })
            .collect::<String>();
        assert_eq!(
            display,
            "Named ©, decimal ©, unknown &invalid;, escaped &copy;, code &copy;."
        );
        assert!(references.contains(&Inline::Code("&copy;".into())));
        assert_eq!(alt, "Research & maps");
        assert_eq!(source, "https://example.com/map.png?a=1&b=2");
        assert!(matches!(link.as_slice(), [Inline::Link { target, .. }] if target == url));
        assert_eq!(
            inline_image,
            &[
                Inline::Text("Before the inline image".into()),
                Inline::Break,
                Inline::Image {
                    alt: "Trail map".into(),
                    source: "https://example.com/trail.png".into(),
                },
                Inline::Break,
                Inline::Text("After the inline image".into()),
            ]
        );
        assert_eq!(
            quote,
            &[Block::Paragraph(vec![
                Inline::Text("First line of the quote".into()),
                Inline::Break,
                Inline::Text("Lazy continuation".into()),
            ])]
        );
        assert_eq!(
            html,
            &[
                Inline::Text("<div>".into()),
                Inline::Break,
                Inline::Text("**Literal HTML block**".into()),
                Inline::Break,
                Inline::Text("</div>".into()),
            ]
        );
    }

    #[test]
    fn numbers_footnotes_by_first_use_and_retains_each_return_position() {
        let blocks = parse(concat!(
            "First[^Long], then [^short], then [^LONG] again. Unknown[^missing].\n\n",
            "[^short]: A short note.\n\n",
            "[^long]: First paragraph referencing [^nested].\n\n",
            "    - A list inside the footnote\n\n",
            "[^unused]: An unreferenced note.\n\n",
            "[^nested]: Nested footnote, pointing back to [^long].\n",
        ));
        let [Block::Paragraph(parts), Block::Footnotes(notes)] = blocks.as_slice() else {
            panic!("expected article and footnotes: {blocks:?}");
        };
        let references = parts
            .iter()
            .filter_map(|part| match part {
                Inline::FootnoteReference { number, occurrence } => Some((*number, *occurrence)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(references, [(1, 1), (2, 1), (1, 2)]);
        assert!(
            parts
                .iter()
                .any(|part| matches!(part, Inline::Text(text) if text.contains("[^missing]")))
        );
        assert_eq!(
            notes
                .iter()
                .map(|note| (note.number, note.references))
                .collect::<Vec<_>>(),
            [(1, 3), (2, 1), (3, 1)]
        );
        assert!(matches!(
            notes[0].blocks.as_slice(),
            [Block::Paragraph(_), Block::List { .. }]
        ));
        assert!(
            matches!(&notes[2].blocks[0], Block::Paragraph(parts) if parts.contains(&Inline::FootnoteReference { number: 1, occurrence: 3 }))
        );
    }

    #[test]
    fn parses_reader_structures_and_links() {
        let blocks = parse(
            "# Hello\n\nRead **bold**, [[note-two|Note two]], and [docs](https://example.com).\n\n- One\n- Two\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n```rust\nfn main() {}\n```\n\n![Map](/content-assets/map.png)",
        );
        assert!(matches!(&blocks[0], Block::Heading { id, .. } if id == "hello"));
        assert!(
            matches!(&blocks[1], Block::Paragraph(parts) if parts.iter().any(|part| matches!(part, Inline::InternalLink { note_id, .. } if note_id == "note-two")))
        );
        assert!(matches!(&blocks[2], Block::List { start: None, items } if items.len() == 2));
        assert!(matches!(&blocks[3], Block::Table { rows, .. } if rows.len() == 1));
        assert!(matches!(&blocks[4], Block::Code { language, .. } if language == "rust"));
        assert!(matches!(&blocks[5], Block::Image { source, .. } if source.ends_with("map.png")));
    }

    #[test]
    fn reads_unicode_and_preserves_wiki_fragments() {
        let parts = parse_inline("Łódź [[note-a#Section One|pierwszy]], [[note-b|drugi]]");
        assert!(matches!(&parts[0], Inline::Text(text) if text == "Łódź "));
        assert!(
            matches!(&parts[1], Inline::InternalLink { note_id, heading, .. }
            if note_id == "note-a" && heading.as_deref() == Some("section-one"))
        );
        assert!(matches!(&parts[3], Inline::InternalLink { note_id, .. } if note_id == "note-b"));
        assert_eq!(
            relative_source("notes/research/paper.md", "../café.md"),
            "notes/café.md"
        );

        assert_eq!(
            parse_inline(
                "See [[notatki/Łódź#First Part|*Raw label*]] and `[[code]]` or \\[[escaped]]."
            ),
            [
                Inline::Text("See ".into()),
                Inline::InternalLink {
                    label: "*Raw label*".into(),
                    note_id: "notatki/Łódź".into(),
                    heading: Some("first-part".into()),
                },
                Inline::Text(" and ".into()),
                Inline::Code("[[code]]".into()),
                Inline::Text(" or [[escaped]].".into()),
            ]
        );
    }

    #[test]
    fn recognizes_bare_and_angle_autolinks_without_losing_punctuation() {
        let parts = parse_inline(
            "Visit (https://example.com/search?q=(a)), www.example.org/a_b. \
             Try <https://example.net>, <someone+tag@example.net>, or person_1@example.org.",
        );
        let links = parts.iter().filter_map(|part| match part {
            Inline::Link { label, target, .. } => match label.as_slice() {
                [Inline::Text(label)] => Some((label.as_str(), target.as_str())),
                _ => None,
            },
            _ => None,
        });
        assert_eq!(
            links.collect::<Vec<_>>(),
            [
                (
                    "https://example.com/search?q=(a)",
                    "https://example.com/search?q=(a)"
                ),
                ("www.example.org/a_b", "http://www.example.org/a_b"),
                ("https://example.net", "https://example.net"),
                ("someone+tag@example.net", "mailto:someone+tag@example.net"),
                ("person_1@example.org", "mailto:person_1@example.org"),
            ],
        );
        assert!(parts.contains(&Inline::Text("), ".into())));
        assert!(parts.contains(&Inline::Text(".".into())));
        let invalid = parse_inline("prehttps://example.com https://in_valid.net a@b.c_");
        assert!(
            !invalid
                .iter()
                .any(|part| matches!(part, Inline::Link { .. }))
        );
    }

    #[test]
    fn keeps_balanced_link_targets_and_literal_code_spans() {
        let parts = parse_inline(
            "[Atlas [draft]](Atlas_(working).md#rev \"Open draft\") \
             [space](<with space.md>) [escape](escaped\\).md) \
             `` `https://example.net` ``",
        );
        assert_eq!(
            parts
                .into_iter()
                .filter(|part| !matches!(part, Inline::Text(_)))
                .collect::<Vec<_>>(),
            [
                Inline::Link {
                    label: vec![Inline::Text("Atlas [draft]".into())],
                    target: "Atlas_(working).md#rev".into(),
                    position: None,
                },
                Inline::Link {
                    label: vec![Inline::Text("space".into())],
                    target: "with space.md".into(),
                    position: None,
                },
                Inline::Link {
                    label: vec![Inline::Text("escape".into())],
                    target: "escaped).md".into(),
                    position: None,
                },
                Inline::Code("`https://example.net`".into()),
            ],
        );
        assert_eq!(
            parse("`a\nb`\n\n![Map](<maps/New York (draft).png> \"Map\")"),
            [
                Block::Paragraph(vec![Inline::Code("a b".into())]),
                Block::Image {
                    alt: "Map".into(),
                    source: "maps/New York (draft).png".into()
                },
            ],
        );
    }

    #[test]
    fn formats_nested_spans_links_and_images_without_consuming_code_markers() {
        let parts = parse_inline("**Bold *[link](note_(draft).md)*** ~old~ *`not*italic`*");
        assert_eq!(
            parts,
            [
                Inline::Strong(vec![
                    Inline::Text("Bold ".into()),
                    Inline::Emphasis(vec![Inline::Link {
                        label: vec![Inline::Text("link".into())],
                        target: "note_(draft).md".into(),
                        position: None,
                    }]),
                ]),
                Inline::Text(" ".into()),
                Inline::Strike(vec![Inline::Text("old".into())]),
                Inline::Text(" ".into()),
                Inline::Emphasis(vec![Inline::Code("not*italic".into())]),
            ],
        );
        assert_eq!(
            parse_inline(
                "See ![Map](<maps/New York.png>) and [![Plan](plan.png) **draft**](note.md)."
            ),
            [
                Inline::Text("See ".into()),
                Inline::Image {
                    alt: "Map".into(),
                    source: "maps/New York.png".into()
                },
                Inline::Text(" and ".into()),
                Inline::Link {
                    label: vec![
                        Inline::Image {
                            alt: "Plan".into(),
                            source: "plan.png".into()
                        },
                        Inline::Text(" ".into()),
                        Inline::Strong(vec![Inline::Text("draft".into())]),
                    ],
                    target: "note.md".into(),
                    position: None,
                },
                Inline::Text(".".into()),
            ],
        );
        assert_eq!(
            parse_inline(r"\*literal* ***both***"),
            [
                Inline::Text("*literal* ".into()),
                Inline::Emphasis(vec![Inline::Strong(vec![Inline::Text("both".into())])]),
            ],
        );
    }

    #[test]
    fn preserves_nested_checklists_ordered_starts_and_quote_blocks() {
        let blocks = parse(
            "3. First item\n   - [x] Child\n     continued child\n   - [ ] Another child\n4. Second item\n\n> A quote\n>\n> > Nested quote\n>\n> - Quoted list\n\nEnd\n",
        );
        let Block::List { start, items } = &blocks[0] else {
            panic!("{blocks:?}");
        };
        assert_eq!(*start, Some(3));
        assert_eq!(items.len(), 2);
        let Block::List {
            start: None,
            items: children,
        } = &items[0].blocks[1]
        else {
            panic!("{items:?}");
        };
        assert_eq!(children.len(), 2);
        assert_eq!(children[0].checked, Some(true));
        assert_eq!(children[1].checked, Some(false));
        assert_eq!(
            children[0].blocks,
            [Block::Paragraph(vec![
                Inline::Text("Child".into()),
                Inline::Break,
                Inline::Text("continued child".into())
            ])],
        );
        let Block::Quote(quoted) = &blocks[1] else {
            panic!("{blocks:?}");
        };
        assert!(matches!(
            quoted.as_slice(),
            [Block::Paragraph(_), Block::Quote(_), Block::List { .. }]
        ));
        assert_eq!(list_marker_label(Some(3), 1, None), "4.");
        assert_eq!(list_marker_label(None, 0, Some(false)), "☐");
    }

    #[test]
    fn handles_breaks_setext_escapes_and_gfm_table_cells() {
        let blocks = parse(
            "Section title\n=============\n\nFirst line\nSecond line\\\nThird line\n\n| Key | Value |\n| --- | --- |\n| \\| | ~~old~~ |\n\n~~~rust\nlet value = 2;  \n~~~\n",
        );
        assert!(
            matches!(&blocks[0], Block::Heading { line: 1, level: 1, id, .. } if id == "section-title")
        );
        assert!(
            matches!(&blocks[1], Block::Paragraph(parts) if parts.iter().filter(|item| matches!(item, Inline::Break)).count() == 2
            && !parts.contains(&Inline::Text("Second line\\".into())))
        );
        assert!(
            matches!(&blocks[2], Block::Table { rows, .. } if rows == &vec![vec![vec![Inline::Text("|".into())], vec![Inline::Strike(vec![Inline::Text("old".into())])]]])
        );
        assert!(
            matches!(&blocks[3], Block::Code { language, code } if language == "rust" && code == "let value = 2;  ")
        );
        let content = parse_inline("snake_case_id __strong__ _emphasis_ \\*");
        assert!(content.contains(&Inline::Strong(vec![Inline::Text("strong".into())])));
        assert!(content.contains(&Inline::Emphasis(vec![Inline::Text("emphasis".into())])));
        assert!(matches!(content.last(), Some(Inline::Text(text)) if text.trim() == "*"));
    }
    #[test]
    fn resolves_reference_links_and_images_across_blocks() {
        let blocks = parse(
            "See [**guide**][PLAN   ID], [STRASSE][], [map], or [listed].\n![Map][map]\n\n\
             > [Plan id]: <Planning notes.md#Start> \"Read the plan\"\n\n\
             - [listed]: /tasks\n\n\
             [Straße]: /library\n[map]:\n  <assets/City map.png>\n  'City\n  map'\n\
             [plan id]: /ignored\n",
        );
        let Block::Paragraph(parts) = &blocks[0] else {
            panic!("expected reference paragraph");
        };
        let links = parts
            .iter()
            .filter_map(|part| match part {
                Inline::Link {
                    label,
                    target,
                    position,
                } => Some((label, target.as_str(), *position)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(links.len(), 4);
        assert_eq!(
            links[0].0,
            &vec![Inline::Strong(vec![Inline::Text("guide".into())])]
        );
        assert_eq!(links[0].1, "Planning notes.md#Start");
        assert_eq!(
            links[0].2,
            super::LinkPosition::from_anchor("link-occurrence-1-5")
        );
        assert_eq!(links[1].1, "/library");
        assert_eq!(links[2].1, "assets/City map.png");
        assert_eq!(links[3].1, "/tasks");
        assert!(parts.iter().any(|part| matches!(
            part, Inline::Image { alt, source } if alt == "Map" && source == "assets/City map.png"
        )));
        assert!(matches!(&blocks[1], Block::Quote(children) if children.is_empty()));
        assert!(matches!(&blocks[2], Block::List { items, .. } if items[0].blocks.is_empty()));
        assert_eq!(blocks.len(), 3);
    }

    #[test]
    fn keeps_unresolved_references_and_definition_like_code_as_text() {
        let blocks = parse(
            "Paragraph begins\n[interrupt]: /not-a-definition\n\n\
             ```md\n[code]: /not-a-definition\n```\n\n\
             [Known][missing], [Interrupt], [Code], and [Line\nbreak].\n\n\
             [known]: /shortcut\n[Line\n break]: (/destination)\n",
        );
        assert!(
            matches!(&blocks[1], Block::Code { code, .. } if code == "[code]: /not-a-definition")
        );
        let Block::Paragraph(parts) = &blocks[2] else {
            panic!("expected paragraph");
        };
        let targets = parts
            .iter()
            .filter_map(|part| match part {
                Inline::Link { target, .. } => Some(target.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(targets, ["(/destination)"]);
        assert_eq!(blocks.len(), 3);
    }
}

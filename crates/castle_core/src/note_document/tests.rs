use std::{collections::HashSet, fs, ops::Range, path::Path};

use proptest::{prelude::*, sample::Index};
use walkdir::WalkDir;

use super::*;

#[test]
fn math_keeps_tex_and_its_surrounding_markdown_through_edits() {
    let source = "Cost $5 to $10. **See** $a_i^2 + b_j^2$ or `$literal$`.\r\n\r\n$$\r\n\\frac{1}{\\sqrt{2}}\r\n$$\r\n\r\nNext";
    let mut doc = NoteDocument::read(source);
    assert_eq!(doc.try_write().unwrap(), source);
    let [first, display, _] = doc.blocks() else {
        panic!("{doc:?}")
    };
    let text = first.text().unwrap();
    assert_eq!(
        text.text,
        format!("Cost $5 to $10. See {ATOM} or $literal$.")
    );
    assert!(
        matches!(&text.atoms[..], [Atom::Math { latex, display: false }] if latex=="a_i^2 + b_j^2")
    );
    assert!(
        matches!(&display.text().unwrap().atoms[..], [Atom::Math { latex, display: true }] if latex==r"\frac{1}{\sqrt{2}}")
    );
    let id = first.id();
    doc.block_mut(id)
        .unwrap()
        .text_mut()
        .unwrap()
        .replace(0..4, "Price");
    assert_eq!(
        doc.try_write().unwrap(),
        source.replacen("Cost", "Price", 1)
    );
}

#[test]
fn incomplete_math_does_not_consume_later_blocks() {
    let doc = NoteDocument::read(
        "$$\nunfinished\n\n## Still a heading\n\n\\$x\\$ and $y$\n\n```\n$x$\n```",
    );
    let [_, heading, paragraph, code] = doc.blocks() else {
        panic!("{doc:?}")
    };
    assert!(matches!(heading.content(), Content::Heading { .. }));
    assert_eq!(paragraph.text().unwrap().text, format!("$x$ and {ATOM}"));
    assert!(matches!(code.content(), Content::Code { code, .. } if code == "$x$"));
}

pub(super) fn markdown_soup() -> impl Strategy<Value = String> {
    const PIECES: &[&str] = &[
        "a",
        "b ",
        "é",
        "日本",
        "**",
        "*",
        "_",
        "~~",
        "`",
        "\\",
        "&amp;",
        "<b>",
        "[[note|x]]",
        "![[m.png]]",
        "[x](y)",
        "![i](j)",
        "[foo]",
        "[^1]",
        "\n",
        "\n\n",
        "\r\n",
        "\t",
        "    ",
        "- ",
        "* ",
        "1. ",
        "[ ] ",
        "> ",
        "# ",
        "---\n",
        "```\n",
        "| a | b |\n|-|-|\n",
        "[foo]: /y\n",
        "[t][foo]",
        "https://e.com/a_b",
        "[www.e.com](https://e.com/?q=1)",
        "<tel:+1>",
        "&lt;",
        "\\$",
        "&#x20;",
        "\n\t- ",
        "[^1]: n\n",
    ];
    prop::collection::vec(prop::sample::select(PIECES), 0..=40).prop_map(|pieces| pieces.concat())
}

/// Whether how the parser reads a block can depend on what comes before it.
pub(super) fn is_odd(document: &NoteDocument) -> bool {
    document.blocks.iter().any(|block| match &block.content {
        Content::Raw { text, hidden } => !hidden || text.starts_with("[^"),
        // A line that ends in a bar hides later tables from it.
        Content::Paragraph(text) => text.text.contains('|') || is_split_link(text),
        Content::Heading { text, .. } => is_split_link(text),
        // Markdown has no way to put this into code in a table.
        Content::Table(table) => table.rows.iter().any(|row| {
            let mut cells = row.cells().iter();
            cells.any(|cell| cell.text.contains("\\|") && !cell.marks.is_empty())
        }),
        _ => block.style.unclosed,
    })
}

/// Code that reads `[[`, partly bold, has nothing to keep a link apart with.
fn is_split_link(text: &Text) -> bool {
    text.text.contains("[[") && text.marks.iter().any(|mark| mark.kind == MarkKind::Code)
}

/// Text between blocks, which nobody would see.
fn hidden_text(document: &NoteDocument) -> String {
    document
        .blocks
        .iter()
        .filter_map(|block| Some(block.origin.as_ref()?.gap.as_str()))
        .chain([document.frame.tail.as_str()])
        .collect::<String>()
        .replace(
            |character: char| character == '>' || character.is_whitespace(),
            "",
        )
}

fn outline(source: &str) -> Vec<String> {
    NoteDocument::read(source)
        .blocks()
        .iter()
        .map(describe)
        .collect()
}

/// One line per block: its containers, then its kind and text.
fn describe(block: &Block) -> String {
    let mut parts = Vec::new();
    for container in block.containers() {
        let (mut name, first) = match container {
            Container::Quote { first } => ("Q".to_owned(), first),
            Container::Footnote { label, first } => (format!("F^{label}"), first),
            Container::Item {
                marker,
                checked,
                first,
            } => {
                let marker = match marker {
                    Marker::Bullet(character) => character.to_string(),
                    Marker::Number { value, delimiter } => format!("{value}{delimiter}"),
                };
                let checked = match checked {
                    Some(true) => "[x]",
                    Some(false) => "[ ]",
                    None => "",
                };
                (format!("I{marker}{checked}"), first)
            }
        };
        if *first {
            name.push('!');
        }
        parts.push(name);
    }
    parts.push(match block.content() {
        Content::Paragraph(text) => format!("P {:?}", text.text),
        Content::Heading { level, text } => format!("H{level} {:?}", text.text),
        Content::Code { language, code, .. } => format!("Code {language} {code:?}"),
        Content::Table(table) => format!("Table {}x{}", table.rows.len(), table.alignments.len()),
        Content::Divider => "Rule".to_owned(),
        Content::Raw { text, hidden: true } => format!("Hidden {text:?}"),
        Content::Raw { text, .. } => format!("Raw {text:?}"),
    });
    parts.join(" ")
}

fn text(source: &str) -> Text {
    match NoteDocument::read(source).blocks()[0].content() {
        Content::Paragraph(text) | Content::Heading { text, .. } => text.clone(),
        other => panic!("expected text, found {other:?}"),
    }
}

fn marked(text: &Text) -> Vec<(&str, MarkKind)> {
    text.marks
        .iter()
        .map(|mark| (&text.text[mark.range.clone()], mark.kind.clone()))
        .collect()
}

#[test]
fn reads_containers_as_a_flat_list_of_blocks() {
    assert_eq!(
        outline("- a\n\n  second\n- [ ] do\n-\n- - x\n1) one\n"),
        [
            r#"I-! P "a""#,
            r#"I- P "second""#,
            r#"I-[ ]! P "do""#,
            r#"I-! P """#,
            r#"I-! I-! P "x""#,
            r#"I1)! P "one""#,
        ]
    );
    assert_eq!(
        outline("> q\nlazy\n>\n> - i\n\n> other\n"),
        [r#"Q! P "q\nlazy""#, r#"Q I-! P "i""#, r#"Q! P "other""#]
    );
    assert_eq!(
        outline("[^n]: foot\n\n    more\n"),
        [r#"F^n! P "foot""#, r#"F^n P "more""#]
    );
    assert_eq!(outline("- a\n\n\tb\n"), [r#"I-! P "a""#, r#"I- P "b""#]);
}

#[test]
fn reads_a_checklist_item_that_has_no_text_yet() {
    assert_eq!(
        outline("- [ ] \n- [x]\n- [ ] a\n"),
        [r#"I-[ ]! P """#, r#"I-[x]! P """#, r#"I-[ ]! P "a""#]
    );
}

#[test]
fn reads_every_kind_of_block() {
    let source = "T\n===\n## Two\n---\n```rust x=1\nfn a() {}\n```\n| a | b |\n|:-|-:|\n| 1 |\n\n<b>hi</b>\n\n[a]: /x\n";
    assert_eq!(
        outline(source),
        [
            r#"H1 "T""#,
            r#"H2 "Two""#,
            "Rule",
            r#"Code rust "fn a() {}""#,
            "Table 2x2",
            r#"P "<b>hi</b>""#,
            r#"Hidden "[a]: /x""#,
        ]
    );
    assert_eq!(
        outline("<div>\n**x**\n</div>\n"),
        [r#"Raw "<div>\n**x**\n</div>""#]
    );
}

#[test]
fn reads_formatting_as_marks_over_visible_text() {
    let text = text("Łódź **bold *both*** `a*b` [site](https://e.com \"T\") ~~old~~\n");
    assert_eq!(text.text, "Łódź bold both a*b site old");
    assert_eq!(
        marked(&text),
        [
            ("bold both", MarkKind::Bold),
            ("both", MarkKind::Italic),
            ("a*b", MarkKind::Code),
            (
                "site",
                MarkKind::Link {
                    address: "https://e.com".into(),
                    title: Some("T".into()),
                }
            ),
            ("old", MarkKind::Strike),
        ]
    );
}

#[test]
fn reads_links_and_images_as_single_characters() {
    let text = text(
        "See [[people/sofia|Sofia]] and ![[map.png]] \\[[no]] `[[code]]` ![Alt](a.png)[^1]\n\n[^1]: n\n",
    );
    assert_eq!(
        text.text,
        "See \u{FFFC} and \u{FFFC} [[no]] [[code]] \u{FFFC}\u{FFFC}"
    );
    assert_eq!(
        text.atoms,
        [
            Atom::NoteLink {
                target: "people/sofia".into(),
                label: Some("Sofia".into()),
                embed: false,
            },
            Atom::NoteLink {
                target: "map.png".into(),
                label: None,
                embed: true,
            },
            Atom::Image {
                alt: "Alt".into(),
                address: "a.png".into(),
                title: None,
            },
            Atom::Footnote { label: "1".into() },
        ]
    );
}

#[test]
fn reads_a_labelled_link_inside_a_table_cell() {
    let document = NoteDocument::read("| Who |\n|---|\n| [[people/sofia|Sofia]] |\n");
    let Content::Table(table) = document.blocks()[0].content() else {
        panic!("expected a table");
    };
    assert_eq!(table.rows[1].cells().len(), 1);
    assert_eq!(table.rows[1].cells()[0].text, "\u{FFFC}");
}

#[test]
fn keeps_the_source_of_links_that_only_look_like_links() {
    assert_eq!(
        outline("~~~\n[[a]] and [[b|c]]\n~~~\n"),
        [r#"Code  "[[a]] and [[b|c]]""#]
    );
}

#[test]
fn shows_every_line_break_and_remembers_the_hard_ones() {
    let text = text("a  \nb\\\nc\nd\n");
    assert_eq!(text.text, "a\nb\nc\nd");
    assert_eq!(
        text.marks
            .iter()
            .map(|mark| mark.range.clone())
            .collect::<Vec<_>>(),
        [1..2, 3..4]
    );
}

#[test]
fn opens_deeply_nested_quotes_as_plain_text() {
    let source = format!("{} a\n", ">".repeat(500));
    assert_eq!(NoteDocument::read(&source).blocks().len(), 1);
}

#[test]
fn opens_a_file_the_markdown_parser_fails_on() {
    assert_eq!(outline("- ```\n1. a\n"), [r#"Raw "- ```\n1. a""#]);
}

#[test]
fn shows_a_block_with_a_stand_in_character_as_it_is_written() {
    assert_eq!(outline("*a*\u{fffc}\n"), ["Raw \"*a*\u{fffc}\""]);
    assert_eq!(outline("*a*&#xfffc;\n"), [r#"Raw "*a*&#xfffc;""#]);
}

#[test]
fn shows_an_empty_item_after_another_block() {
    let document = NoteDocument::read("a\n\n- ");
    assert_eq!(hidden_text(&document), "");
}

#[test]
fn writes_every_library_note_back_unchanged() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut notes = 0;
    for entry in ["examples/library", "fixtures/markdown"]
        .iter()
        .flat_map(|directory| WalkDir::new(root.join(directory)))
    {
        let path = entry.unwrap().into_path();
        if path.extension().is_some_and(|extension| extension == "md") {
            let source = fs::read_to_string(&path).unwrap();
            assert_eq!(
                NoteDocument::read(&source).write(),
                source,
                "{}",
                path.display()
            );
            notes += 1;
        }
    }
    assert!(notes > 40);
}

#[test]
fn writes_unusual_files_back_unchanged() {
    for source in [
        "",
        "\n\n",
        "no newline",
        "---\ntitle: x\n---",
        "---\ntitle: x\n---\n\n\n",
        "\u{feff}---\r\ntitle: x\r\n---\r\n\r\nBody\r\n",
        "a\r\nb\n",
        "a\rb\r\rc",
        "\u{fffc}\n",
        "* a\n+ b\n",
        "\ta\n",
        "a   \n\n\n\n",
        "a\n\n- ",
    ] {
        assert_eq!(NoteDocument::read(source).write(), source);
    }
}

proptest! {
    #[test]
    fn writes_any_text_back_unchanged(source in markdown_soup()) {
        let document = NoteDocument::read(&source);
        prop_assert_eq!(document.write(), &source[..]);
        prop_assert_eq!(hidden_text(&document), "");
    }
}

/// Replaces the first `from` in any block's text.
fn edit(source: &str, from: &str, to: &str) -> String {
    let mut document = NoteDocument::read(source);
    let (id, at) = document
        .blocks()
        .iter()
        .find_map(|block| Some((block.id(), block.text()?.text.find(from)?)))
        .unwrap();
    let text = document.block_mut(id).unwrap().text_mut().unwrap();
    text.replace(at..at + from.len(), to);
    let written = document.write();
    assert!(
        document.same_content(&NoteDocument::read(&written)),
        "{written:?}"
    );
    written
}

/// Types at the start of the given block.
fn type_into(source: &str, block: usize, typed: &str) -> String {
    let mut document = NoteDocument::read(source);
    let id = document.blocks()[block].id();
    let text = document.block_mut(id).unwrap().text_mut().unwrap();
    text.replace(0..0, typed);
    let written = document.write();
    assert!(
        document.same_content(&NoteDocument::read(&written)),
        "{written:?}"
    );
    written
}

/// Writes one paragraph with these marks.
fn written(text: &str, marks: &[(Range<usize>, MarkKind)]) -> String {
    let mut document = NoteDocument::read("x\n");
    let id = document.blocks()[0].id();
    let paragraph = document.block_mut(id).unwrap().text_mut().unwrap();
    *paragraph = Text::plain(text);
    paragraph.marks = marks
        .iter()
        .map(|(range, kind)| Mark {
            range: range.clone(),
            kind: kind.clone(),
        })
        .collect();
    document.write()
}

#[test]
fn an_edit_leaves_everything_around_it_alone() {
    for (source, from, to, expected) in [
        (
            "Alex and\nSofia *walked*\n\n\n*  other\n",
            "Sofia",
            "Jamie",
            "Alex and\nJamie *walked*\n\n\n*  other\n",
        ),
        (
            "> * [x] do it\n> * next\n",
            "it",
            "that",
            "> * [x] do that\n> * next\n",
        ),
        (
            "a one\r\nb\r\n\r\n- c\r\n",
            "one",
            "two",
            "a two\r\nb\r\n\r\n- c\r\n",
        ),
        ("__b__ _i_ x\n", "x", "y", "__b__ _i_ y\n"),
        ("a  \nb x\n", "x", "y", "a  \nb y\n"),
        ("see [[n#H|l]] x", "x", "y", "see [[n#H|l]] y"),
        ("Title x\n===\n", "x", "y", "Title y\n=======\n"),
        ("## Two x\n", "x", "y", "## Two y\n"),
    ] {
        assert_eq!(edit(source, from, to), expected);
    }
}

#[test]
fn spells_out_neighbors_that_an_edit_would_change() {
    for (source, block, typed, expected) in [
        // Underlined text needs the blank line that an empty quote stood in for.
        ("> \na\n- ", 0, "!", "> !\n\na\n\n-"),
        // Any text right after a table is its next row.
        (
            "| a | b |\n|-|-|\na---\n_a",
            1,
            "[",
            "| a | b |\n|-|-|\na---\n\n\\[_a",
        ),
        // An item with text takes in indented lines that an empty one does not.
        ("- \n\n\ta x\n", 0, "y", "- y\n\n```\na x\n```\n"),
        ("- \n- \t\taaa", 0, "a", "- a\n- \t\taaa"),
        ("- a\n\n\tb\n- ", 1, "x", "- a\n\n\txb\n- "),
        // Text joins an item after a link definition without being indented.
        ("- [foo]: /y\na\n\nb\n", 1, "x", "- [foo]: /y\n  xa\n\nb\n"),
    ] {
        assert_eq!(type_into(source, block, typed), expected);
    }
    // A bar at the end of a quote hides the next table from the parser.
    assert_eq!(
        edit("> x\n\n| a |\n|-|\n", "x", "x|"),
        "> x\\|\n\n| a |\n|-|\n"
    );
}

#[test]
fn writes_nested_empty_items_without_making_a_divider() {
    let mut document = NoteDocument::read("");
    document.insert(0, vec![item('-'), item('-'), item('-')], p(""));
    assert_eq!(document.write(), "- - +\n");
}

#[test]
fn escapes_only_what_would_turn_into_formatting() {
    for (typed, expected) in [
        ("2 * 3 * 4", "2 * 3 * 4"),
        ("snake_case_name", "snake_case_name"),
        ("*not italic*", r"\*not italic\*"),
        ("1. not a list", r"1\. not a list"),
        ("# no", r"\# no"),
        ("&copy;", r"\&copy;"),
        ("[[no]]", r"\[[no]]"),
        ("https://e.com", "https://e.com"),
        ("me@e.com", "me@e.com"),
        ("50% & more", "50% & more"),
    ] {
        assert_eq!(edit("x\n", "x", typed), format!("{expected}\n"));
    }
    assert_eq!(
        edit("x\n\n[foo]: /y\n", "x", "[foo]"),
        "\\[foo]\n\n[foo]: /y\n"
    );
    assert_eq!(edit("- x\n", "x", "[ ] y"), "- \\[ ] y\n");
}

#[test]
fn writes_formatting_markdown_cannot_express_directly() {
    let bold = |range| (range, MarkKind::Bold);
    assert_eq!(written("bold x", &[bold(0..5)]), "**bold** x\n");
    assert_eq!(written("foo!bar", &[bold(0..4)]), "**foo!**&#98;ar\n");
    assert_eq!(written("a`b", &[(0..3, MarkKind::Code)]), "``a`b``\n");
    assert_eq!(
        written("ab cd ef", &[bold(0..5), (3..8, MarkKind::Italic)]),
        "**ab** ***cd** ef*\n"
    );
    let link = |address: &str| MarkKind::Link {
        address: address.into(),
        title: None,
    };
    assert_eq!(
        written("https://e.com x", &[(0..13, link("https://e.com"))]),
        "https://e.com x\n"
    );
    assert_eq!(
        written("a b", &[(0..1, link("/my notes (1)"))]),
        "[a](</my notes (1)>) b\n"
    );
}

#[test]
fn drops_spaces_that_would_not_show() {
    assert_eq!(edit("x\n", "x", "  hello "), "hello\n");
}

#[test]
fn moves_formatting_along_with_an_edit() {
    let replaced = |range: Range<usize>, with: &str| {
        let mut text = text("ab **cd** [ef](/x) g\n");
        text.replace(range, with);
        (
            text.text.clone(),
            text.marks
                .iter()
                .map(|mark| mark.range.clone())
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(
        replaced(5..5, "x"),
        ("ab cdx ef g".into(), vec![3..6, 7..9])
    );
    assert_eq!(
        replaced(3..3, "x"),
        ("ab xcd ef g".into(), vec![4..6, 7..9])
    );
    assert_eq!(
        replaced(8..8, "x"),
        ("ab cd efx g".into(), vec![3..5, 6..8])
    );
    assert_eq!(replaced(3..5, "x"), ("ab x ef g".into(), vec![3..4, 5..7]));
    assert_eq!(replaced(4..7, ""), ("ab cf g".into(), vec![3..4, 4..5]));

    let mut text = text("a [[b]] ![c](d)\n");
    text.replace(2..5, "");
    assert_eq!(text.text, "a  \u{FFFC}");
    assert!(matches!(&text.atoms[..], [Atom::Image { .. }]));
}

proptest! {
    #[test]
    fn edited_text_reads_back_the_same(
        source in markdown_soup(),
        block in any::<Index>(),
        at in any::<Index>(),
        typed in r"[ a-z*_`\[\]!#>~|&<é日.1\-]{0,12}",
    ) {
        let mut document = NoteDocument::read(&source);
        let ids = document
            .blocks()
            .iter()
            .filter(|block| block.text().is_some())
            .map(Block::id)
            .collect::<Vec<_>>();
        if ids.is_empty() {
            return Ok(());
        }
        let id = *block.get(&ids);
        let was_empty = document.block_mut(id).unwrap().shape() == Shape::Empty;
        let text = document.block_mut(id).unwrap().text_mut().unwrap();
        let offsets = text
            .text
            .char_indices()
            .map(|(offset, _)| offset)
            .chain([text.text.len()])
            .collect::<Vec<_>>();
        let offset = *at.get(&offsets);
        text.replace(offset..offset, &typed);
        let written = document.write();
        prop_assert!(
            document.same_content(&NoteDocument::read(&written)),
            "{written:?}"
        );
        // Blocks the parser misreads for reasons elsewhere are written again.
        let plain = document.compose(&document.shown(), &HashSet::new()).text;
        if !document.same_content(&NoteDocument::read(&plain)) {
            return Ok(());
        }
        let mut rest = written.as_str();
        let mut may_move = false;
        for block in document.blocks() {
            let Some(lines) = block.original() else {
                // An empty item that gets text would take in indented blocks,
                // and five spaces after a marker only work below a paragraph.
                may_move |= was_empty && block.id() == id;
                continue;
            };
            if lines == "---\n" && !written.starts_with("---") {
                // It would have opened frontmatter.
                continue;
            }
            let goes_on = !block.containers().is_empty()
                && !block.containers().iter().any(Container::is_first);
            may_move &= goes_on || lines.starts_with([' ', '\t']) || lines.contains('\t') || lines.contains("     ");
            if may_move {
                continue;
            }
            let found = rest.find(lines);
            prop_assert!(found.is_some(), "lost {lines:?} from {written:?}");
            rest = &rest[found.unwrap() + lines.len()..];
        }
    }
}

fn p(text: &str) -> Content {
    Content::Paragraph(Text::plain(text))
}

fn item(bullet: char) -> Container {
    Container::Item {
        marker: Marker::Bullet(bullet),
        checked: None,
        first: true,
    }
}

fn set_code(source: &str, changed: &str) -> String {
    let mut document = NoteDocument::read(source);
    let id = document.blocks()[0].id();
    let block = document.block_mut(id).unwrap();
    let mut content = block.content().clone();
    let Content::Code { code, .. } = &mut content else {
        panic!("expected code");
    };
    *code = changed.to_owned();
    block.set_content(content);
    document.write()
}

#[test]
fn separates_new_blocks_the_way_their_neighbors_are() {
    let insert = |source: &str, index, containers, content| {
        let mut document = NoteDocument::read(source);
        document.insert(index, containers, content);
        document.write()
    };
    assert_eq!(
        insert("# H\ntext\n", 1, vec![], p("new")),
        "# H\n\nnew\n\ntext\n"
    );
    assert_eq!(
        insert("- a\n- b\n", 1, vec![item('-')], p("new")),
        "- a\n- new\n- b\n"
    );
    assert_eq!(
        insert("* a\n\n* b\n", 2, vec![item('*')], p("new")),
        "* a\n\n* b\n\n* new\n"
    );
    assert_eq!(
        insert(
            "> a\n",
            1,
            vec![Container::Quote { first: false }],
            p("new")
        ),
        "> a\n>\n> new\n"
    );
    assert_eq!(insert("", 0, vec![], p("new")), "new\n");
    assert_eq!(insert("a", 1, vec![], p("new")), "a\n\nnew");
    assert_eq!(
        insert("---\nx: 1\n---", 0, vec![], p("new")),
        "---\nx: 1\n---\nnew"
    );
}

#[test]
fn keeps_paragraphs_apart_when_what_separated_them_goes() {
    let mut document = NoteDocument::read("a\n***\nb\n");
    document.remove(document.blocks()[1].id());
    assert_eq!(document.write(), "a\n\nb\n");
    let mut document = NoteDocument::read("# H\ntext\n");
    let heading = document.blocks()[0].id();
    document.block_mut(heading).unwrap().set_content(p("H"));
    assert_eq!(document.write(), "H\n\ntext\n");
}

#[test]
fn keeps_an_item_when_its_first_paragraph_goes() {
    let mut document = NoteDocument::read("-   a\n\n    b\n- c\n");
    document.remove(document.blocks()[0].id());
    assert_eq!(document.write(), "- b\n- c\n");
}

#[test]
fn does_not_turn_a_leading_divider_into_frontmatter() {
    let mut document = NoteDocument::read("a\n\n---\n\nb\n\n---\n");
    document.remove(document.blocks()[0].id());
    assert_eq!(document.write(), "***\n\nb\n\n---\n");
    let mut document = NoteDocument::read("---\na\n");
    document.insert(2, vec![], Content::Divider);
    assert_eq!(document.write(), "***\na\n\n---\n");
}

#[test]
fn rewrites_code_with_a_fence_that_can_hold_it() {
    assert_eq!(
        set_code("~~~rust x=1\na\n~~~\n", "b"),
        "~~~rust x=1\nb\n~~~\n"
    );
    assert_eq!(set_code("```\na\n```\n", "```\nb"), "````\n```\nb\n````\n");
    assert_eq!(
        set_code("- ```\n  a\n  ```\n", "b\n\nc"),
        "- ```\n  b\n\n  c\n  ```\n"
    );
    assert_eq!(set_code("    a\n", "b"), "```\nb\n```\n");
}

#[test]
fn rewrites_only_the_table_row_that_changed() {
    let mut document = NoteDocument::read("| a | b |\n|:--|--:|\n| 1   | 2 |\n| x | y |\n");
    let id = document.blocks()[0].id();
    *document.block_mut(id).unwrap().cell_mut(2, 1).unwrap() = Text::plain("p|q");
    assert_eq!(
        document.write(),
        "| a | b |\n|:--|--:|\n| 1   | 2 |\n| x | p\\|q |\n"
    );
}

/// Text with up to three marks, as reading could produce it.
fn some_text(lines: bool) -> impl Strategy<Value = Text> {
    let characters = if lines {
        "[ab !*_`#>|.é日\n-]{0,12}"
    } else {
        "[ab !*_`#>|.é日-]{0,12}"
    };
    let kind = prop_oneof![
        Just(MarkKind::Bold),
        Just(MarkKind::Italic),
        Just(MarkKind::Strike),
        Just(MarkKind::Code),
        Just(MarkKind::Link {
            address: "/a (b)".into(),
            title: Some("t\"".into()),
        }),
    ];
    let marks = prop::collection::vec((any::<Index>(), any::<Index>(), kind), 0..=3);
    (characters, marks).prop_map(|(text, marks)| {
        let mut text = Text::plain(text);
        let ends = text
            .text
            .char_indices()
            .map(|(offset, _)| offset)
            .chain([text.text.len()])
            .collect::<Vec<_>>();
        let covers = |marks: &[Mark], range: &Range<usize>, code: bool| {
            marks.iter().any(|mark| {
                let other = matches!(mark.kind, MarkKind::Link { .. });
                (if code {
                    other
                } else {
                    mark.kind == MarkKind::Code
                }) && mark.range.start < range.end
                    && range.start < mark.range.end
            })
        };
        for (start, end, kind) in marks {
            let (start, end) = (*start.get(&ends), *end.get(&ends));
            let range = start.min(end)..start.max(end);
            let link = matches!(kind, MarkKind::Link { .. });
            let clash = (link && covers(&text.marks, &range, false))
                || (kind == MarkKind::Code && covers(&text.marks, &range, true))
                || (link && text.text[range.clone()].trim().is_empty());
            if !range.is_empty() && !clash {
                text.marks.push(Mark { range, kind });
            }
        }
        text.normalize();
        text
    })
}

fn some_content() -> impl Strategy<Value = Content> {
    let row = prop::collection::vec(some_text(false), 2..=2).prop_map(TableRow::new);
    prop_oneof![
        4 => some_text(true).prop_map(Content::Paragraph),
        1 => (1..=6u8, some_text(false))
            .prop_map(|(level, text)| Content::Heading { level, text }),
        1 => ("(rust|c\\+\\+)?", "[a`~\n> -]{0,8}").prop_map(|(language, code)| Content::Code {
            language,
            info: String::new(),
            code,
        }),
        1 => prop::collection::vec(row, 1..=3).prop_map(|rows| Content::Table(Table {
            alignments: vec![Alignment::Default, Alignment::Center],
            rows,
        })),
        1 => Just(Content::Divider),
    ]
}

/// Blocks in nested containers, each opened before it continues.
fn some_document() -> impl Strategy<Value = NoteDocument> {
    let container = (0..5usize, any::<bool>());
    let block = (
        some_content(),
        prop::collection::vec(container, 0..=3),
        0..=3usize,
    );
    prop::collection::vec(block, 0..=12).prop_map(|blocks| {
        let mut document = NoteDocument::read("");
        let mut open: Vec<Container> = Vec::new();
        for (index, (content, containers, keep)) in blocks.into_iter().enumerate() {
            open.truncate(keep);
            open.iter_mut()
                .for_each(|container| container.set_first(false));
            for (kind, checked) in containers {
                if open.len() == 3 {
                    break;
                }
                let item = |marker, first| Container::Item {
                    marker,
                    checked: checked.then_some(true),
                    first,
                };
                open.push(match kind {
                    0 => Container::Quote { first: true },
                    1 => item(Marker::Bullet('-'), true),
                    2 => item(Marker::Bullet('*'), true),
                    3 => item(
                        Marker::Number {
                            value: 3,
                            delimiter: '.',
                        },
                        true,
                    ),
                    _ => Container::Footnote {
                        label: format!("n{index}"),
                        first: true,
                    },
                });
            }
            document.insert(document.blocks().len(), open.clone(), content);
        }
        document
    })
}

proptest! {
    #[test]
    fn built_documents_read_back_the_same(document in some_document()) {
        let written = document.write();
        prop_assert!(
            document.same_content(&NoteDocument::read(&written)),
            "wrote {written:?}\nread {:#?}",
            outline(&written)
        );
    }
}

#[test]
fn reads_a_fragment_that_starts_with_a_divider() {
    let source = "---\na: 1\n---\n";
    let first = |document: NoteDocument| document.blocks().first().map(Block::shape);
    assert_eq!(
        first(NoteDocument::read_fragment(source)),
        Some(Shape::Divider)
    );
    assert_eq!(first(NoteDocument::read(source)), None);
    // A file with these lines would have frontmatter.
    let written = NoteDocument::read_fragment(source).write();
    assert_eq!(written, "***\na: 1\n---\n");
}

#[test]
fn reads_text_from_a_table_cell() {
    let mut document = NoteDocument::read("| a |\n|-|\n| b |\n");
    let id = document.blocks()[0].id();
    let block = document.block_mut(id).unwrap();
    assert_eq!(block.text_at(Some((1, 0))).unwrap().text, "b");
    assert!(block.text_at(None).is_none());
    block.text_at_mut(Some((1, 0))).unwrap().replace(0..1, "c");
    assert_eq!(document.write(), "| a |\n|-|\n| c |\n");
}

proptest! {
    #[test]
    fn swapping_blocks_back_restores_the_file(
        source in markdown_soup(),
        from in any::<Index>(),
        to in any::<Index>(),
    ) {
        let mut document = NoteDocument::read(&source);
        let count = document.blocks().len() + 1;
        let (from, to) = (from.index(count), to.index(count));
        let range = from.min(to)..from.max(to);
        let block = document.new_block(vec![], p("x"));
        let id = block.id();
        let removed = document.splice(range.clone(), vec![block]);
        prop_assert_eq!(removed.len(), range.len());
        prop_assert_eq!(document.index_of(id), Some(range.start));
        document.splice(range.start..range.start + 1, removed);
        prop_assert_eq!(document.index_of(id), None);
        prop_assert_eq!(document.write(), source);
    }
}

#[test]
#[ignore = "measures time"]
fn reads_and_writes_a_long_note() {
    let part = "Alex and **Sofia** walked to the [[places/garden|garden]].\n\n- [ ] Send [photos](https://e.com)\n- Call\n\n";
    let source = part.repeat(10_000 / part.lines().count() + 1);
    let started = std::time::Instant::now();
    let mut document = NoteDocument::read(&source);
    println!(
        "read {} lines into {} blocks in {:?}",
        source.lines().count(),
        document.blocks().len(),
        started.elapsed()
    );
    let id = document.blocks()[3000].id();
    let text = document.block_mut(id).unwrap().text_mut().unwrap();
    text.replace(0..0, "x");
    let started = std::time::Instant::now();
    document.write();
    println!("wrote one edit in {:?}", started.elapsed());
    let started = std::time::Instant::now();
    edit("x\n", "x", &"*a* ".repeat(1600));
    println!("wrote pasted symbols in {:?}", started.elapsed());
}

#[test]
fn an_edit_keeps_the_address_of_every_link() {
    for source in [
        "[www.example.com](https://www.example.com/page?x=1) x\n",
        "Source: [https://e.com/a](https://e.com/a?token=1) x\n",
        "[https://a.com](https://b.com/real) x\n",
        "| [www.a.com](https://b.com) | x |\n|-|-|\n",
        "See <obsidian://open?vault=q> and [Garden](notes/garden_plan.md) x\n",
        "<tel:+123> <https://e.com> <me@e.com> you@e.com www.e.com x\n",
        "[the docs][d] and [d] and ![pic][d] x\n\n[d]: https://e.com/docs 'T'\n",
        "[d][] x\n\n[d]: https://e.com/docs\n",
    ] {
        let mut document = NoteDocument::read(source);
        let id = document.blocks()[0].id();
        let block = document.block_mut(id).unwrap();
        let cell = matches!(block.content(), Content::Table(_)).then_some((0, 1));
        let text = block.text_at_mut(cell).unwrap();
        let at = text.text.rfind('x').unwrap();
        text.replace(at..at + 1, "y");
        assert_eq!(document.write(), source.replacen(" x", " y", 1));
    }
}

#[test]
fn an_edit_keeps_how_the_rest_of_the_text_is_spelled() {
    for source in [
        "\\$5 to \\$6 x\n",
        "$$\\begin{cases} a \\\\ b \\end{cases}$$ x\n",
        "\\<details> x\n",
        "&lt;!-- x\n",
        "&copy; a&nbsp;b &#36; &amp;lt; & x\n",
        "**\\*a** \\_b\\_ [\\$c](/d) x\n",
        "> a \\$1\n> b \\$2 x\n",
        "a \\$1\r\nb \\$2 x\r\n",
        "- a [[n]] \\$1 [[m|k]] \\$2 x\n",
        "# \\$1 x\n",
        "`\\$1` \\$2 x\n",
    ] {
        assert_eq!(edit(source, "x", "y"), source.replace('x', "y"));
    }
    let mut document = NoteDocument::read("| a \\| b | \\$5 | x |\n|-|-|-|\n");
    let id = document.blocks()[0].id();
    let cell = document.block_mut(id).unwrap().cell_mut(0, 2).unwrap();
    *cell = Text::plain("y");
    assert_eq!(document.write(), "| a \\| b | \\$5 | y |\n|-|-|-|\n");
}

#[test]
fn reads_nested_lists_however_they_are_indented() {
    for source in [
        "- a\n\t- b\n",
        "- a\n    - b\n",
        "- a\n   - b\n",
        "- a\n  - b\n",
    ] {
        assert_eq!(outline(source), [r#"I-! P "a""#, r#"I- I-! P "b""#]);
    }
    assert_eq!(
        outline("1. a\n    - b\n"),
        [r#"I1.! P "a""#, r#"I1. I-! P "b""#]
    );
    assert_eq!(outline(" - a\n - b\n"), [r#"I-! P "a""#, r#"I-! P "b""#]);
    assert_eq!(
        outline("- a\n\t- b\n\t\t- c\n"),
        [r#"I-! P "a""#, r#"I- I-! P "b""#, r#"I- I- I-! P "c""#]
    );
}

#[test]
fn keeps_blocks_in_items_indented_with_tabs() {
    let mut document = NoteDocument::read("- a\n\t- b\n");
    let mut containers = document.blocks()[1].containers().to_vec();
    containers
        .iter_mut()
        .for_each(|container| container.set_first(false));
    document.insert(2, containers, p("more"));
    assert_eq!(
        outline(&document.write())[2],
        r#"I- I- P "more""#,
        "{:?}",
        document.write()
    );
    assert_eq!(
        edit("- a\n\t- b\n\n\t\tT x\n\t\t===\n", "x", "y"),
        "- a\n\t- b\n\n\t\tT y\n      ===\n"
    );
}

#[test]
fn a_block_that_cannot_be_kept_leaves_the_others_alone() {
    let mut document = NoteDocument::read(
        "Hello, world (really).[^1] It's fine.\n\n> [!tip] Keep, me.\n\n[^1]: The note.\n",
    );
    document.remove(document.blocks()[2].id());
    assert_eq!(
        document.write(),
        "Hello, world (really).[^1] It's fine.\n\n> [!tip] Keep, me.\n"
    );

    let mut document = NoteDocument::read(
        "- a\n- b \\<x>\n\n<div>\nx\n</div>\n\n> [!note] c\n\n| a | b |\n|-|-|\na---\n_a",
    );
    let raw = document.blocks()[2].id();
    let split = Content::Raw {
        text: "<div>\n\nx\n</div>".into(),
        hidden: false,
    };
    document.block_mut(raw).unwrap().set_content(split);
    let last = document.blocks().last().unwrap().id();
    let text = document.block_mut(last).unwrap().text_mut().unwrap();
    text.replace(0..0, "[");
    assert_eq!(
        document.write(),
        "- a\n- b \\<x>\n\n<div>\n\nx\n</div>\n\n> [!note] c\n\n| a | b |\n|-|-|\na---\n\n\\[_a"
    );
}

#[test]
fn says_when_a_file_would_not_show_the_same() {
    let mut document = NoteDocument::read("a\n");
    assert_eq!(document.try_write(), Ok("a\n".into()));
    // Nothing in Markdown marks a heading that spans lines below level two.
    document.insert(
        1,
        vec![],
        Content::Code {
            language: "a\nb".into(),
            info: String::new(),
            code: "c".into(),
        },
    );
    assert!(matches!(document.try_write(), Err(text) if text.starts_with("a\n\n")));
}

#[test]
fn keeps_children_of_a_checked_item_without_text() {
    let without_first = |source: &str| {
        let mut document = NoteDocument::read(source);
        document.remove(document.blocks()[0].id());
        let written = document.try_write().unwrap();
        (outline(&written), written)
    };
    let (blocks, written) = without_first("- [x] Plan\n  - book hotel\n- next\n");
    assert_eq!(written, "- [x]\n  - book hotel\n- next\n");
    assert_eq!(
        blocks,
        [
            r#"I-[x]! P """#,
            r#"I-[x] I-! P "book hotel""#,
            r#"I-! P "next""#
        ]
    );
    let (blocks, _) = without_first("- [ ] Plan\n\n  > quote\n");
    assert_eq!(blocks, [r#"I-[ ]! P """#, r#"I-[ ] Q! P "quote""#]);
    let (blocks, _) = without_first("- [ ] Plan\n\n  2. two\n");
    assert_eq!(blocks, [r#"I-[ ]! P """#, r#"I-[ ] I2.! P "two""#]);
}

#[test]
fn checks_an_item_without_touching_anything_else() {
    for source in [
        "- [ ] Plan\n  - book hotel\n",
        "- [ ] Plan\n\n\n  details\n",
        ">  *   [ ] Plan \\$5\n>      - [ ] other\n",
        "- [ ]\n- a\n",
    ] {
        let quoted = usize::from(source.starts_with('>'));
        let mut document = NoteDocument::read(source);
        let id = document.blocks()[0].id();
        assert!(document.block_mut(id).unwrap().set_checked(quoted, true));
        assert_eq!(document.write(), source.replacen("[ ]", "[x]", 1));
        let block = document.block_mut(id).unwrap();
        let mut containers = block.containers().to_vec();
        if let Container::Item { checked, .. } = &mut containers[quoted] {
            *checked = Some(false);
        }
        block.set_containers(containers);
        let written = document.try_write().unwrap();
        assert_eq!(outline(&written), outline(source));
    }
    let mut document = NoteDocument::read("- a\n");
    let id = document.blocks()[0].id();
    assert!(!document.block_mut(id).unwrap().set_checked(0, true));
    assert!(!document.block_mut(id).unwrap().set_checked(1, true));
}

#[test]
fn keeps_a_box_whose_text_starts_on_the_next_line() {
    assert_eq!(outline("- [x]  \n  done x\n"), [r#"I-[x]! P "done x""#]);
    assert_eq!(edit("- [x]  \n  done x\n", "x", "y"), "- [x]  \n  done y\n");
}

#[test]
fn keeps_paragraphs_of_spelled_out_spaces() {
    let source = "One x\n\n&#x20;\n\nTwo.\n\n&#32;\n";
    assert_eq!(NoteDocument::read(source).write(), source);
    assert_eq!(edit(source, "x", "y"), source.replacen('x', "y", 1));
}

#[test]
fn opens_a_note_with_a_byte_order_mark_after_its_frontmatter() {
    for source in [
        "---\ntitle: x\n---\n\u{feff}- \n",
        "\u{feff}- \n",
        "\u{feff}\u{feff}- a\n",
    ] {
        assert_eq!(NoteDocument::read(source).write(), source);
    }
}

#[test]
fn keeps_a_wide_space_at_the_end_of_a_heading() {
    assert_eq!(edit("# x\n", "x", "y\u{a0}"), "# y\u{a0}\n");
}

#[test]
fn writes_pasted_symbols_quickly() {
    let started = std::time::Instant::now();
    let written = edit("x\n", "x", &"*a* ".repeat(800));
    assert!(written.starts_with("\\*a\\* \\*a\\*"), "{written}");
    let code = "int *a[3] = { &b[0], *c, d__e__f }; // <x> `y`\n".repeat(100);
    edit("x\n", "x", &code);
    let elapsed = started.elapsed();
    // It takes about a second, or several on a busy machine.
    assert!(elapsed < std::time::Duration::from_secs(20), "{elapsed:?}");
}

/// What the parser itself finds in a file, without its formatting characters:
/// blocks, and visible characters with the marks and links around them.
fn seen(source: &str) -> Vec<String> {
    use markdown::{ParseOptions, mdast::Node, to_mdast};
    fn walk(node: &Node, around: &[String], seen: &mut Vec<String>) {
        let in_link = around.iter().any(|name| name.starts_with("link"));
        let mut around = around.to_vec();
        let mut add = |name: String| {
            around.push(name);
            around.sort();
            around.dedup();
        };
        match node {
            Node::Text(text) => {
                let letters = text.value.chars().filter(|c| !c.is_whitespace());
                seen.extend(letters.map(|letter| format!("{letter} {}", around.join(" "))));
            }
            Node::InlineCode(code) => seen.push(format!("`{}` {}", code.value, around.join(" "))),
            Node::Html(html) => seen.push(format!("html {}", html.value)),
            Node::Code(code) => seen.push(format!("code {:?} {}", code.lang, code.value)),
            Node::Image(image) => seen.push(format!("image {} {}", image.alt, image.url)),
            Node::ImageReference(image) => {
                seen.push(format!("image {} {}", image.alt, image.identifier));
            }
            Node::Paragraph(_) => seen.push("paragraph".into()),
            Node::Heading(heading) => seen.push(format!("heading {}", heading.depth)),
            Node::Blockquote(_) => seen.push("quote".into()),
            Node::ListItem(item) => seen.push(format!("item {:?}", item.checked)),
            Node::TableCell(_) => seen.push("cell".into()),
            Node::Definition(link) => seen.push(format!("{} {}", link.identifier, link.url)),
            Node::Emphasis(_) => add("italic".into()),
            Node::Strong(_) => add("bold".into()),
            Node::Delete(_) => add("strike".into()),
            Node::Link(link) if !in_link => add(format!("link {}", link.url)),
            Node::LinkReference(link) => add(format!("link {}", link.identifier)),
            _ => {}
        }
        for child in node.children().into_iter().flatten() {
            walk(child, &around, seen);
        }
    }
    let mut seen = Vec::new();
    walk(
        &to_mdast(source, &ParseOptions::gfm()).unwrap(),
        &[],
        &mut seen,
    );
    seen
}

/// Ordinary notes, as people write them.
fn ordinary_note() -> impl Strategy<Value = String> {
    const TEXT: &[&str] = &[
        "Alex walked",
        "**bold** and *slanted*",
        "[www.e.com](https://e.com/?q=1)",
        "https://e.com/a_b",
        "[docs][d]",
        "<https://e.com>",
        "see [[places/garden|the garden]]",
        "\\$5 or \\*6\\*",
        "&lt;b> &amp; co",
        "`code_x`",
        "~~old~~ new",
        "me@e.com",
        "é日本",
        "2 * 3 * 4",
        "[x](notes/a_b.md \"T\")",
    ];
    const LEAD: &[&str] = &[
        "\n",
        "\n\n",
        "\n\n# ",
        "\n\n> ",
        "\n\n- ",
        "\n- ",
        "\n- [ ] ",
        "\n\t- ",
        "\n    - ",
        "\n  - [x] ",
        "\n\n1. ",
        "\n2. ",
        " ",
        " ",
        ", ",
    ];
    let part = (prop::sample::select(LEAD), prop::sample::select(TEXT));
    prop::collection::vec(part, 1..=14).prop_map(|parts| {
        let body = parts
            .into_iter()
            .map(|(lead, text)| format!("{lead}{text}"))
            .collect::<String>();
        format!("Start{body}\n\n[d]: https://e.com/docs\n")
    })
}

proptest! {
    #[test]
    fn a_typed_letter_changes_nothing_else(
        source in ordinary_note(),
        block in any::<Index>(),
        at in any::<Index>(),
    ) {
        let mut document = NoteDocument::read(&source);
        let raw = document.blocks().iter().any(|block| block.shape() == Shape::Raw);
        prop_assert!(!raw, "shown as written: {:#?}", outline(&source));
        let ids = document
            .blocks()
            .iter()
            .filter(|block| block.text().is_some())
            .map(Block::id)
            .collect::<Vec<_>>();
        let text = document.block_mut(*block.get(&ids)).unwrap().text_mut().unwrap();
        let ends = text
            .text
            .char_indices()
            .map(|(offset, _)| offset)
            .chain([text.text.len()])
            .collect::<Vec<_>>();
        let offset = *at.get(&ends);
        text.replace(offset..offset, "ж");
        let written = match document.try_write() {
            Ok(written) => written,
            Err(written) => return Err(TestCaseError::fail(format!("inexact {written:?}"))),
        };
        // Alone at the edge of a link's text, the letter makes the address
        // that the parser finds in it longer or shorter.
        let without = seen(&written)
            .into_iter()
            .filter(|seen| !seen.starts_with('ж'))
            .map(|seen| seen.replace('ж', ""))
            .collect::<Vec<_>>();
        prop_assert_eq!(without, seen(&source), "{:?}", written);
    }

    #[test]
    fn restructured_notes_read_back_the_same(
        source in markdown_soup(),
        changes in prop::collection::vec((any::<Index>(), 0..5usize), 1..=4),
    ) {
        let mut document = NoteDocument::read(&source);
        for (block, change) in changes {
            if document.blocks().is_empty() {
                break;
            }
            let block = &document.blocks()[block.index(document.blocks().len())];
            let (id, mut containers) = (block.id(), block.containers().to_vec());
            let level = containers.len().saturating_sub(1);
            let first = containers.last().is_some_and(Container::is_first);
            match change {
                0 => drop(document.remove(id)),
                1 => document.block_mut(id).unwrap().set_content(p("x")),
                2 => {
                    document.block_mut(id).unwrap().set_checked(level, true);
                }
                3 => {
                    if let Some(Container::Item { checked, .. }) =
                        containers.last_mut().filter(|_| first)
                    {
                        *checked = checked.map_or(Some(false), |_| None);
                        document.block_mut(id).unwrap().set_containers(containers);
                    }
                }
                _ => {
                    if let Some(text) = block.text().cloned() {
                        let heading = Content::Heading { level: 2, text };
                        document.block_mut(id).unwrap().set_content(heading);
                    }
                }
            }
        }
        let is_odd = is_odd(&document);
        let written = match document.try_write() {
            Ok(written) => written,
            Err(_) if is_odd => return Ok(()),
            Err(written) => written,
        };
        prop_assert!(
            document.same_content(&NoteDocument::read(&written)),
            "{written:?}\n{:#?}",
            document.blocks().iter().map(describe).collect::<Vec<_>>()
        );
    }
}

#[test]
fn reads_a_note_link_shown_as_code_in_a_table() {
    let source = "| a |\n|-|\n| `[[n\\|x]]` |\n";
    let mut document = NoteDocument::read(source);
    let Content::Table(table) = document.blocks()[0].content() else {
        panic!("not a table");
    };
    assert_eq!(table.rows[1].cells[0].text, "[[n|x]]");
    let id = document.blocks()[0].id();
    let block = document.block_mut(id).unwrap();
    let Content::Table(mut table) = block.content().clone() else {
        panic!("not a table");
    };
    table.rows[1].cells[0].replace(2..2, " ");
    table.rows[1].line = None;
    block.set_content(Content::Table(table));
    assert_eq!(
        document.try_write().unwrap(),
        "| a |\n|-|\n| `[[ n\\|x]]` |\n"
    );
}

#[test]
fn an_address_in_a_table_does_not_open_a_note_link() {
    let mut document = NoteDocument::read("| a | b |\n|-|-|\n| c | x]] |\n");
    let id = document.blocks()[0].id();
    let block = document.block_mut(id).unwrap();
    let Content::Table(mut table) = block.content().clone() else {
        panic!("not a table");
    };
    table.rows[1].cells[0].marks.push(Mark {
        range: 0..1,
        kind: MarkKind::Link {
            address: "https://e.com/[[n".into(),
            title: None,
        },
    });
    table.rows[1].line = None;
    block.set_content(Content::Table(table));
    let written = document.try_write().unwrap();
    assert!(document.same_content(&NoteDocument::read(&written)));
}

#[test]
fn reads_a_link_whose_text_starts_with_a_note_link() {
    let document = NoteDocument::read("[[[n]] a](https://e.com)\n");
    let text = document.blocks()[0].text().unwrap();
    assert_eq!(text.text, format!("{ATOM} a"));
    assert_eq!(text.marks.len(), 1);
    assert_eq!(text.marks[0].range, 0..text.text.len());
}

#[test]
fn reads_an_address_that_runs_into_a_note_link() {
    for source in ["see http://e.com/a[[n]] b\n", "<http://e.com/a[[n]]>\n"] {
        let document = NoteDocument::read(source);
        let text = document.blocks()[0].text().expect("a paragraph");
        assert_eq!(text.atoms.len(), 1);
        let MarkKind::Link { address, .. } = &text.marks[0].kind else {
            panic!("not a link");
        };
        assert_eq!(address, "http://e.com/a[[n]]");
    }
}

#[test]
fn reads_a_long_line_of_dashes() {
    let line = "-".repeat(500);
    let document = NoteDocument::read(&format!("a\n\n{line}\n\nb\n{line}\n"));
    let shapes = document.blocks().iter().map(Block::shape);
    assert_eq!(
        shapes.collect::<Vec<_>>(),
        [Shape::Paragraph, Shape::Divider, Shape::Heading]
    );
}

#[test]
fn a_later_divider_does_not_make_frontmatter_of_the_note() {
    for bom in ["", "\u{feff}"] {
        let mut document = NoteDocument::read(&format!("{bom}---\n\na\n"));
        let code = Content::Code {
            language: String::new(),
            info: String::new(),
            code: "---".into(),
        };
        document.insert(2, Vec::new(), code);
        assert_eq!(
            document.try_write().unwrap(),
            format!("{bom}***\n\na\n\n```\n---\n```\n")
        );
    }
    // Neither of the two repairs this needs helps without the other.
    let mut document = NoteDocument::read("---\n- a\n\n**[^1]: n\n\t---\n");
    let id = document.blocks()[1].id();
    document.block_mut(id).unwrap().set_containers(Vec::new());
    assert_eq!(
        document.try_write().unwrap(),
        "***\n\na\n\n**[^1]: n\n\n```\n---\n```\n"
    );
}

#[test]
fn an_empty_item_in_items_of_another_kind_is_not_a_divider() {
    let mut document = NoteDocument::read("* a\n");
    let mut containers = vec![item('*'), item('-'), item('-'), item('-')];
    let id = document.blocks()[0].id();
    let block = document.block_mut(id).unwrap();
    block.set_containers(containers.clone());
    block.set_content(p(""));
    containers[..3]
        .iter_mut()
        .for_each(|container| container.set_first(false));
    document.insert(1, containers, p("b"));
    assert_eq!(document.try_write().unwrap(), "* - - +\n      - b\n");
}

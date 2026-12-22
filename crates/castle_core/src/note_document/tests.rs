use std::{collections::HashSet, fs, ops::Range, path::Path};

use proptest::{prelude::*, sample::Index};
use walkdir::WalkDir;

use super::*;

fn markdown_soup() -> impl Strategy<Value = String> {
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
        "[^1]: n\n",
    ];
    prop::collection::vec(prop::sample::select(PIECES), 0..=40).prop_map(|pieces| pieces.concat())
}

/// Text between blocks, which nobody would see.
fn hidden_text(document: &NoteDocument) -> String {
    document
        .blocks
        .iter()
        .filter_map(|block| Some(block.origin.as_ref()?.gap.as_str()))
        .chain([document.tail.as_str()])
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
        NoteDocument::read(&written).same_content(&document),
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
        NoteDocument::read(&written).same_content(&document),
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
        ("https://e.com", r"https\://e.com"),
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
            NoteDocument::read(&written).same_content(&document),
            "{written:?}"
        );
        // Blocks the parser misreads for reasons elsewhere are written again.
        let plain = document.compose(&HashSet::new());
        if !NoteDocument::read(&plain).same_content(&document) {
            return Ok(());
        }
        let mut rest = written.as_str();
        let mut before = None;
        for block in document.blocks() {
            // An empty item that gets text would take in an indented block.
            let after_new_item = was_empty && before.replace(block.id()) == Some(id);
            let Some(lines) = block.original() else {
                continue;
            };
            if after_new_item && lines.starts_with([' ', '\t']) {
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
            let paragraph = matches!(content, Content::Paragraph(_));
            let last = containers.len().saturating_sub(1);
            for (at, (kind, checked)) in containers.into_iter().enumerate() {
                if open.len() == 3 {
                    break;
                }
                let item = |marker, first| Container::Item {
                    marker,
                    checked: (paragraph && checked && at == last).then_some(true),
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
            NoteDocument::read(&written).same_content(&document),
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
    assert_eq!(NoteDocument::read_fragment(source).write(), source);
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
fn reads_a_long_note() {
    let part = "Alex and **Sofia** walked to the [[places/garden|garden]].\n\n- [ ] Send [photos](https://e.com)\n- Call\n\n";
    let source = part.repeat(10_000 / part.lines().count() + 1);
    let started = std::time::Instant::now();
    let document = NoteDocument::read(&source);
    println!(
        "read {} lines into {} blocks in {:?}",
        source.lines().count(),
        document.blocks().len(),
        started.elapsed()
    );
}

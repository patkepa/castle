# Note Editor Foundation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Prove GPUI Kit can carry the unified note editor, then build and test the document model that reads and writes notes without damaging them.

**Architecture:** A throwaway view in `castle_app` draws a note with the Kit's `editor_host` and answers whether typing, cursor movement and composed text work well enough. Separately, `castle_core` gains `NoteDocument`: a flat list of blocks, each owning whole lines of the file, so lines nobody edited are written back byte for byte.

**Tech Stack:** Rust 2024, `gpui` 0.3.0, `gpui-kit` 1.1.0, `markdown` 1.0.0, `proptest` 1.12 (tests only).

**Spec:** `docs/superpowers/specs/2026-12-22-unified-note-editor-design.md` (binding)

## Scope

This plan covers stages 1 and 2 of the spec's "Order of work". Nothing a person sees in Castle changes. Three more plans follow, each written once the one before it is done, because stage 1 can change them:

1. **Editing:** stage 3.
2. **Saving, title and properties, menus, links, tables, images and find:** stages 4 and 5.
3. **Touch and takeover:** stages 6 and 7.

## Global Constraints

- If stage 1 does not work well, "stop and bring it back to Patryk instead of working around it."
- "Opening a note and leaving it writes nothing."
- "An edit rewrites only the smallest unit it touches: a paragraph, heading, list item, table row, code block or property. Everything else is written back byte for byte, including blank lines, line endings, list markers, table spacing and a byte order mark."
- "A rewritten unit keeps the style it had: its list marker, code fence, and `*` or `_` for emphasis. New content uses `-` lists, `*italic*`, `**bold**`, `#` headings and backtick fences."
- "Reading a saved file must produce the same document that was on screen, with these exceptions: empty paragraphs are not kept, and spaces at the edges of formatted text move outside it."
- `castle_core` must not depend on GPUI. `castle_app` reaches `castle_core` only through `castle_runtime` re-exports.
- Another session has uncommitted work in this checkout, including `castle_core/src/lib.rs`, `castle_runtime/src/lib.rs`, `Cargo.lock` and `ui/notes.rs`. Re-read a file before editing it, change only the lines a task names, and never restore or reformat other files. Format with `rustfmt --edition 2024 <file>`, not `cargo xtask format`. `rustfmt` follows `mod` lines into other files, so never run it on `lib.rs` or `ui/mod.rs`; keep those edits tidy by hand.
- Leave the work uncommitted unless Patryk asks for commits.
- Run the app on a copy of `examples/Library.castle`. Opening the original changes a tracked file.

## Review Focus

1. **A file with hard-wrapped paragraphs**, like most example notes: changing one word leaves the other words and line breaks of that paragraph alone. (Task 5)
2. **Ordinary writing that resembles Markdown**, such as `2 * 3 * 4`, `snake_case` or a line starting `1. `: it reopens as the same text, with no needless backslashes. (Task 5)
3. **A file with Windows line endings:** edited lines use them too. (Task 5)
4. **An empty file, one with only frontmatter, or one without a final newline:** it is written back unchanged. (Task 4)
5. **Pasted text with hundreds of nested quote markers:** it opens without crashing. (Task 3)

## Files

| File | Responsibility |
| --- | --- |
| `crates/castle_app/src/ui/note_editor.rs`, `ui/note_editor/proof.rs` | The throwaway proof. The first stays as the editor's module root |
| `crates/castle_core/src/note_document.rs` | `NoteDocument`, `Block`, `Container`, `Content` and their operations |
| `crates/castle_core/src/note_document/text.rs` | `Text`, `Mark`, `Atom` |
| `crates/castle_core/src/note_document/read.rs` | Markdown to blocks |
| `crates/castle_core/src/note_document/write.rs`, `write/inline.rs` | Blocks to Markdown, and escaping |
| `crates/castle_core/src/note_document/tests.rs` | All document tests and generators |
| `crates/castle_core/src/note_links.rs` | Finding `[[links]]` in source, and resolving them |

---

### Task 1: Draw and edit a note with the Kit

Throwaway code: enough to answer the question, not a start on the editor.

**Files:**
- Create: `crates/castle_app/src/ui/note_editor.rs`, `crates/castle_app/src/ui/note_editor/proof.rs`
- Modify: `crates/castle_app/src/ui/mod.rs` (declare `mod note_editor;`), `crates/castle_app/src/ui/notes.rs` (`render_note`, after `content` is resolved)

**Interfaces:**
- Consumes: `gpui_kit::base::text::editor_host::{BlockNode, Caret, CaretAffinity, FlowPosition, InlineNode, LeafGeometry, Paragraph, RenderContext, TextMark, collect_leaf_geometry, parse_markdown}`; the actions in `ui/text_input.rs`.
- Produces: `proof::MODE: Option<&'static str>` (`option_env!("CASTLE_NOTE_PROOF")`); `NoteProof::new(markdown: &str, cx: &mut Context<Self>) -> Self`; for tests, `text(&self, leaf: usize) -> &str`, `is_bold(&self, leaf: usize, range: Range<usize>) -> bool`, `caret(&self) -> (usize, usize)`, `place_caret(&mut self, leaf: usize, index: usize)`, `marked(&self) -> Option<Range<usize>>`.

- [ ] **Step 1: Write the failing tests** in `proof.rs`. `open` is a helper that opens a 400 px wide window with `cx.add_window_view`, focuses the view and draws once.

```rust
#[gpui::test]
fn typing_inside_bold_text_keeps_it_bold_after_a_space(cx: &mut TestAppContext) {
    let (proof, cx) = open("Walk **slowly** home", cx);
    proof.update(cx, |proof, _| proof.place_caret(0, "Walk slowly".len()));
    cx.simulate_input(" now");
    proof.read_with(cx, |proof, _| {
        assert_eq!(proof.text(0), "Walk slowly now home");
        assert!(proof.is_bold(0, 5..15));
        assert!(!proof.is_bold(0, 15..20));
    });
}

#[gpui::test]
fn moving_down_then_up_returns_to_the_same_character(cx: &mut TestAppContext) {
    let long = "Alex and **Sofia Rossi** walked from the [harbor](/x) steps to the pocket garden. ".repeat(3);
    let (proof, cx) = open(&format!("{long}\n\nShort\n\n{long}"), cx);
    proof.update(cx, |proof, _| proof.place_caret(0, 30));
    for _ in 0..8 { cx.simulate_keystrokes("down"); }
    assert!(proof.read_with(cx, |proof, _| proof.caret().0) > 0);
    for _ in 0..8 { cx.simulate_keystrokes("up"); }
    assert_eq!(proof.read_with(cx, |proof, _| proof.caret()), (0, 30));
}

#[gpui::test]
fn composed_text_stays_marked_until_it_is_committed(cx: &mut TestAppContext) {
    let (proof, cx) = open("Hi ", cx);
    cx.update(|window, cx| proof.update(cx, |proof, cx| {
        proof.place_caret(0, 3);
        proof.replace_and_mark_text_in_range(None, "に", Some(1..1), window, cx);
        assert_eq!(proof.marked(), Some(3..6));
        proof.replace_text_in_range(None, "日本", window, cx);
        assert_eq!((proof.text(0), proof.marked()), ("Hi 日本", None));
    }));
}
```

- [ ] **Step 2: Run them.** `cargo test -p castle-app note_editor` — expected: does not compile, `NoteProof` is missing.
- [ ] **Step 3: Implement `NoteProof`.**
  - Flatten `parse_markdown(markdown, Default::default())` into leaves: paragraphs, headings and list item paragraphs. Each holds its text, `Vec<(Range<usize>, TextMark)>` and a `u64` key. Draw other blocks read-only with `BlockNode::render_with_id`.
  - Draw leaves with `gpui::list`, so only visible ones are laid out. Rebuild a leaf's `Paragraph` only when it changes.
  - Wrap the list in a custom `Element` that prepaints inside `collect_leaf_geometry`, stores the `HashMap<u64, LeafGeometry>` on the view, paints the caret, and calls `window.handle_input`. `Probe` in the Kit's `editor_host.rs` tests shows the shape.
  - Implement `EntityInputHandler` for the focused leaf, with UTF-16 conversion as in `text_input.rs`. `bounds_for_range` uses `position_for_caret`, so the system can place its accent and candidate windows.
  - Text typed at the end of a mark extends it. Marks after the edit shift.
  - Left and Right move by grapheme and cross leaves. Up and Down keep the starting x position, use `caret_for_position` one line above or below, and go to the neighboring leaf at the edge. If that leaf is not laid out, call `scroll_to_reveal_item` and finish the move on the next frame.
  - A click places the caret, and requests the keyboard when `policy().requests_virtual_keyboard` is set.
  - Use `key_context("CastleTextInput")` and the existing `text_input` actions.
- [ ] **Step 4: Show it.** In `render_note`, when `MODE` is `Some`, return the view from `window.use_keyed_state` keyed by note ID. For `Some("long")`, repeat the note's Markdown until it has at least 10,000 lines.
- [ ] **Step 5: Measure.** Record the time from `replace_text_in_range` to the end of paint for the latest 240 edits, and print the median and 95th percentile to stderr every 60 edits.
- [ ] **Step 6: Run the tests again.** Same command; expected: 3 passed. Then `cargo clippy -p castle-app --all-targets -- -D warnings`; expected: no warnings.

### Task 2: Decide whether to continue

**Files:**
- Modify: `docs/superpowers/specs/2026-12-22-unified-note-editor-design.md` (add a "Stage 1 result" section)

- [ ] **Step 1: Run it on the Mac.**

```bash
SCRATCH=$(mktemp -d)
cp examples/Library.castle "$SCRATCH/proof.castle"
CASTLE_NOTE_PROOF=long cargo run --locked --release -p castle-app -- --library "$SCRATCH/proof.castle"
```

- [ ] **Step 2: Check each point and note the result.**

| Check | Passes when |
| --- | --- |
| Typing in the 10,000-line note | 95th percentile is 8 ms or less, half of a 60 Hz frame |
| Clicking in bold text, a link and a wrapped line | The caret lands on the nearest character edge |
| Holding Down for 5 seconds | No skipped lines and no jump sideways |
| Holding `e`, then choosing `é` | The popup appears at the caret, and `é` replaces `e` |
| Japanese input | Composed text is underlined, and candidates appear at the caret |
| Emoji and `e` with a combining accent | One key press moves over or deletes the whole character |
| Reading quality beside today's reader | Lines wrap normally around bold text and links |
| VoiceOver | It reads a paragraph's text. If not, note what the Kit lacks |

- [ ] **Step 3: Run it on an iPhone.** This needs Patryk: connect an unlocked iPhone, then run `CASTLE_NOTE_PROOF=long cargo xtask ios mobile flash`. Check typing speed with the same 8 ms limit, the accent popup, Japanese input, that a tap places the caret and raises the keyboard, and that scrolling does not.
- [ ] **Step 4: Write "Stage 1 result"** in the spec: the numbers, what failed, and a recommendation.
- [ ] **Step 5: Stop and report to Patryk.** Start later plans only once Patryk agrees to continue. Tasks 3 to 7 do not use the Kit, so they can go ahead while the iPhone check is waiting.

### Task 3: Read a note into blocks

**Files:**
- Create: `crates/castle_core/src/note_document.rs`, `note_document/text.rs`, `note_document/read.rs`, `note_document/tests.rs`, `crates/castle_core/src/note_links.rs`
- Modify: `Cargo.toml` (`markdown = "1.0.0"` under `[workspace.dependencies]`), `crates/castle_core/Cargo.toml` (`markdown.workspace = true`; dev-dependency `proptest = "1.12"`), `crates/castle_app/Cargo.toml` (`markdown.workspace = true`), `crates/castle_core/src/lib.rs`, `crates/castle_core/src/frontmatter.rs` (`split_frontmatter` becomes `pub(crate)`), `crates/castle_runtime/src/lib.rs` (re-exports), `crates/castle_app/src/ui/markdown/commonmark/wiki_links.rs`

**Interfaces:**
- Consumes: `frontmatter::split_frontmatter(&str) -> Option<(&str, &str)>`.
- Produces, exported by `castle_core` and re-exported by `castle_runtime`:

```rust
pub struct NoteDocument { /* private */ }
impl NoteDocument {
    pub fn read(source: &str) -> Self;
    pub fn blocks(&self) -> &[Block];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlockId(u64); // unique within its document, never reused

#[derive(Clone, Debug)]
pub struct Block { /* private */ }
impl Block {
    pub fn id(&self) -> BlockId;
    pub fn containers(&self) -> &[Container]; // outermost first
    pub fn content(&self) -> &Content;
}

pub enum Container {
    Quote { first: bool },
    Item { marker: Marker, checked: Option<bool>, first: bool },
    Footnote { label: String, first: bool },
}
pub enum Marker { Bullet(char), Number { value: u64, delimiter: char } }

pub enum Content {
    Paragraph(Text),
    Heading { level: u8, text: Text },
    Code { language: String, info: String, code: String },
    Table(Table),
    Divider,
    Raw { text: String, hidden: bool },
}
pub struct Table { pub alignments: Vec<Alignment>, pub rows: Vec<TableRow> } // rows[0] is the header
pub enum Alignment { Default, Left, Center, Right }
impl TableRow { pub fn cells(&self) -> &[Text]; }

pub const ATOM: char = '\u{FFFC}';
pub struct Text { pub text: String, pub marks: Vec<Mark>, pub atoms: Vec<Atom> }
pub struct Mark { pub range: Range<usize>, pub kind: MarkKind }
pub enum MarkKind { Bold, Italic, Strike, Code, Link { address: String, title: Option<String> }, HardBreak }
pub enum Atom {
    Image { alt: String, address: String, title: Option<String> },
    NoteLink { target: String, label: Option<String>, embed: bool }, // target keeps "#heading"
    Footnote { label: String },
}

// note_links.rs
pub struct NoteLinkSpans<'a> { pub links: Vec<NoteLinkSpan<'a>> }
pub struct NoteLinkSpan<'a> { pub span: Range<usize>, pub target: &'a str, pub label: Option<&'a str>, pub embed: bool, pub marker: String }
impl<'a> NoteLinkSpans<'a> {
    pub fn find(source: &'a str, nodes: &[markdown::mdast::Node]) -> Self;
    pub fn mask(&self, source: &str) -> Option<String>;
}
```

`first` means the block begins that container. Two neighboring items belong to one list when their bullet characters, or their number delimiters, match. The public types derive `Clone`, `Debug` and `PartialEq`, except `NoteDocument` and `Block`, which leave out `PartialEq`.

- [ ] **Step 1: Write the failing tests.** `outline(source)` returns one string per block: containers as `Q`, `I-`, `I1.` or `F^label`, then `[ ]` or `[x]`, then `!` when `first`; then `P`, `H2`, `Code rust`, `Table 2x3`, `Rule`, `Raw` or `Hidden`, and the text in `{:?}` form. `text(source)` returns the first block's `Text`. `marked(&text)` returns `(&str, MarkKind)` pairs.

```rust
#[test]
fn reads_containers_as_a_flat_list_of_blocks() {
    assert_eq!(outline("- a\n\n  second\n- [ ] do\n-\n- - x\n1) one\n"), [
        r#"I-! P "a""#, r#"I- P "second""#, r#"I-[ ]! P "do""#, r#"I-! P """#,
        r#"I-! I-! P "x""#, r#"I1)! P "one""#,
    ]);
    assert_eq!(outline("> q\nlazy\n>\n> - i\n\n> other\n"),
        [r#"Q! P "q\nlazy""#, r#"Q I-! P "i""#, r#"Q! P "other""#]);
    assert_eq!(outline("[^n]: foot\n\n    more\n"), [r#"F^n! P "foot""#, r#"F^n P "more""#]);
}

#[test]
fn reads_every_kind_of_block() {
    assert_eq!(outline("T\n===\n## Two\n---\n```rust x=1\nfn a() {}\n```\n| a | b |\n|:-|-:|\n| 1 |\n\n<b>hi</b>\n\n[a]: /x\n"), [
        r#"H1 "T""#, r#"H2 "Two""#, "Rule", r#"Code rust "fn a() {}""#, "Table 2x2",
        r#"P "<b>hi</b>""#, r#"Hidden "[a]: /x""#,
    ]);
    assert_eq!(outline("<div>\n**x**\n</div>\n"), [r#"Raw "<div>\n**x**\n</div>""#]);
}

#[test]
fn reads_formatting_as_marks_over_visible_text() {
    let text = text("Łódź **bold *both*** `a*b` [site](https://e.com \"T\") ~~old~~\n");
    assert_eq!(text.text, "Łódź bold both a*b site old");
    assert_eq!(marked(&text), [
        ("bold both", MarkKind::Bold), ("both", MarkKind::Italic), ("a*b", MarkKind::Code),
        ("site", MarkKind::Link { address: "https://e.com".into(), title: Some("T".into()) }),
        ("old", MarkKind::Strike),
    ]);
}

#[test]
fn reads_links_and_images_as_single_characters() {
    let text = text("See [[people/sofia|Sofia]] and ![[map.png]] \\[[no]] `[[code]]` ![Alt](a.png)[^1]\n\n[^1]: n\n");
    assert_eq!(text.text, "See \u{FFFC} and \u{FFFC} [[no]] [[code]] \u{FFFC}\u{FFFC}");
    assert_eq!(text.atoms, [
        Atom::NoteLink { target: "people/sofia".into(), label: Some("Sofia".into()), embed: false },
        Atom::NoteLink { target: "map.png".into(), label: None, embed: true },
        Atom::Image { alt: "Alt".into(), address: "a.png".into(), title: None },
        Atom::Footnote { label: "1".into() },
    ]);
}

#[test]
fn shows_every_line_break_and_remembers_the_hard_ones() {
    let text = text("a  \nb\\\nc\nd\n");
    assert_eq!(text.text, "a\nb\nc\nd");
    assert_eq!(text.marks.iter().map(|mark| mark.range.clone()).collect::<Vec<_>>(), [1..2, 3..4]);
}

#[test]
fn opens_deeply_nested_quotes_as_plain_text() {
    let source = format!("{} a\n", ">".repeat(500));
    assert_eq!(NoteDocument::read(&source).blocks().len(), 1);
}
```

- [ ] **Step 2: Run them.** `cargo test -p castle-core note_document` (without `--locked` once, so `Cargo.lock` picks up the new dependency lines) — expected: does not compile.
- [ ] **Step 3: Move the link finder.** `NoteLinkSpans` is today's `WikiLinks::find` and `mask` from the app, plus `embed` for an unescaped `!` before the link. The span still starts at `[[`. The app's `wiki_links.rs` keeps only `append_text`, built on the shared type; an absent label means the whole contents, as now.
- [ ] **Step 4: Implement `read`.**
  - Set aside the byte order mark and frontmatter verbatim. Parse the rest with `ParseOptions::gfm()`, find links, mask them and parse again, as `commonmark::parse` does.
  - Walk the tree. Each leaf (paragraph, heading, code, table, divider, HTML, definition) and each empty item or quote becomes one block that owns its whole lines. Keep privately, for Task 4: those lines, the first line's text before the content, the lines between this block and the one before, and that block's ID.
  - Marks are sorted by start, longer first. Reference links and images take their address from the definition. A reference without a definition stays literal text. Automatic links are `Link` marks. A table row keeps cells beyond the column count, and short rows are padded.
  - Definitions become `Raw { hidden: true }`. HTML blocks, anything nested more than 64 deep, blocks containing a literal `ATOM` character, and any region where two leaves would share a line become one `Raw { hidden: false }`.
  - Line endings in `text` and `code` are always `\n`.
- [ ] **Step 5: Run the tests again.** `cargo test -p castle-core note_document`, expected: 6 passed. `cargo test -p castle-app markdown`, expected: all pass with no test changed, which shows the move did not alter the reader.

### Task 4: Write an unedited note back exactly

**Files:**
- Create: `crates/castle_core/src/note_document/write.rs`
- Modify: `crates/castle_core/src/note_document.rs`, `note_document/tests.rs`

**Interfaces:**
- Produces: `NoteDocument::write(&self) -> String`; in tests, `markdown_soup() -> impl Strategy<Value = String>`.

- [ ] **Step 1: Write the failing tests.** `markdown_soup` joins 0 to 40 pieces picked from: `a`, `b `, `é`, `日本`, `**`, `*`, `_`, `~~`, `` ` ``, `\`, `&amp;`, `<b>`, `[[note|x]]`, `![[m.png]]`, `[x](y)`, `![i](j)`, `[foo]`, `[^1]`, `\n`, `\n\n`, `\r\n`, tab, four spaces, `- `, `* `, `1. `, `[ ] `, `> `, `# `, `---\n`, three backticks and `\n`, `| a | b |\n|-|-|\n`, `[foo]: /y\n`, `[^1]: n\n`.

```rust
#[test]
fn writes_every_library_note_back_unchanged() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut notes = 0;
    for entry in ["examples/library", "fixtures/markdown"].iter().flat_map(|dir| WalkDir::new(root.join(dir))) {
        let path = entry.unwrap().into_path();
        if path.extension().is_some_and(|extension| extension == "md") {
            let source = fs::read_to_string(&path).unwrap();
            assert_eq!(NoteDocument::read(&source).write(), source, "{}", path.display());
            notes += 1;
        }
    }
    assert!(notes > 40);
}

#[test]
fn writes_unusual_files_back_unchanged() {
    for source in ["", "\n\n", "no newline", "---\ntitle: x\n---", "---\ntitle: x\n---\n\n\n",
        "\u{feff}---\r\ntitle: x\r\n---\r\n\r\nBody\r\n", "a\r\nb\n", "\u{fffc}\n", "* a\n+ b\n", "\ta\n", "a   \n\n\n\n"] {
        assert_eq!(NoteDocument::read(source).write(), source);
    }
}

proptest! {
    #[test]
    fn writes_any_text_back_unchanged(source in markdown_soup()) {
        prop_assert_eq!(NoteDocument::read(&source).write(), source);
    }
}
```

- [ ] **Step 2: Run them.** `cargo test -p castle-core note_document` — expected: does not compile, `write` is missing.
- [ ] **Step 3: Implement `write`:** the set-aside start of the file, then each block's gap and original lines, then whatever followed the last block.
- [ ] **Step 4: Run the tests again,** then `PROPTEST_CASES=20000 cargo test --release -p castle-core writes_any_text`. Expected: all pass. Fix failures in `read`, not by narrowing the generator.

### Task 5: Write edited text

**Files:**
- Create: `crates/castle_core/src/note_document/write/inline.rs`
- Modify: `note_document.rs`, `note_document/text.rs`, `note_document/write.rs`, `note_document/tests.rs`

**Interfaces:**
- Produces:

```rust
impl NoteDocument {
    pub fn block_mut(&mut self, id: BlockId) -> Option<&mut Block>;
    pub fn same_content(&self, other: &Self) -> bool;
}
impl Block {
    pub fn text(&self) -> Option<&Text>;              // paragraphs and headings
    pub fn text_mut(&mut self) -> Option<&mut Text>;  // forgets this block's original lines
}
impl Text {
    pub fn plain(text: impl Into<String>) -> Self;
    /// `range` must lie on character boundaries. Text inserted at the end of a mark joins it,
    /// except for links and hard breaks. Atoms inside `range` are removed.
    pub fn replace(&mut self, range: Range<usize>, with: &str);
}
```

`same_content` compares containers and content. It ignores IDs, bullet and emphasis characters, item numbers after the first, empty paragraphs outside containers, and whether spaces at a mark's edge are inside it. Undo will restore whole cloned blocks, original lines included, so undoing an edit also restores the file's bytes.

- [ ] **Step 1: Write the failing tests.** `Index` is `proptest::sample::Index`. `edit(source, from, to)` replaces the first `from` found in any block's text and returns `write()`.

```rust
#[test]
fn an_edit_leaves_everything_around_it_alone() {
    assert_eq!(edit("Alex and\nSofia *walked*\n\n\n*  other\n", "Sofia", "Jamie"), "Alex and\nJamie *walked*\n\n\n*  other\n");
    assert_eq!(edit("> * [x] do it\n> * next\n", "it", "that"), "> * [x] do that\n> * next\n");
    assert_eq!(edit("a one\r\nb\r\n\r\n- c\r\n", "one", "two"), "a two\r\nb\r\n\r\n- c\r\n");
    assert_eq!(edit("__b__ _i_ x\n", "x", "y"), "__b__ _i_ y\n");
    assert_eq!(edit("a  \nb x\n", "x", "y"), "a  \nb y\n");
    assert_eq!(edit("see [[n#H|l]] x", "x", "y"), "see [[n#H|l]] y");
}

#[test]
fn escapes_only_what_would_turn_into_formatting() {
    for (typed, written) in [
        ("2 * 3 * 4", "2 * 3 * 4"), ("snake_case_name", "snake_case_name"), ("*not italic*", r"\*not italic\*"),
        ("1. not a list", r"1\. not a list"), ("# no", r"\# no"), ("&copy;", r"\&copy;"), ("[[no]]", r"\[[no]]"),
        ("https://e.com", r"https\://e.com"), ("50% & more", "50% & more"),
    ] {
        assert_eq!(edit("x\n", "x", typed), format!("{written}\n"));
    }
    assert_eq!(edit("x\n\n[foo]: /y\n", "x", "[foo]"), "\\[foo]\n\n[foo]: /y\n");
}

#[test]
fn writes_formatting_markdown_cannot_express_directly() {
    assert_eq!(written("bold x", &[(0..5, MarkKind::Bold)]), "**bold** x\n");
    assert_eq!(written("foo!bar", &[(0..4, MarkKind::Bold)]), "**foo!**&#98;ar\n");
    assert_eq!(written("a`b", &[(0..3, MarkKind::Code)]), "``a`b``\n");
}

proptest! {
    #[test]
    fn edited_text_reads_back_the_same(source in markdown_soup(), block in any::<Index>(), at in any::<Index>(), typed in r"[ a-z*_`\[\]!#>~|&<é日.1\-]{0,12}") {
        let mut document = NoteDocument::read(&source);
        let ids = document.blocks().iter().filter(|block| block.text().is_some()).map(Block::id).collect::<Vec<_>>();
        prop_assume!(!ids.is_empty());
        let id = *block.get(&ids);
        let text = document.block_mut(id).unwrap().text_mut().unwrap();
        let offsets = text.text.char_indices().map(|(offset, _)| offset).chain([text.text.len()]).collect::<Vec<_>>();
        let offset = *at.get(&offsets);
        text.replace(offset..offset, &typed);
        let written = document.write();
        prop_assert!(NoteDocument::read(&written).same_content(&document), "{written:?}");
        let mut rest = written.as_str();
        for lines in document.blocks().iter().filter_map(Block::original) {
            let found = rest.find(lines);
            prop_assert!(found.is_some(), "lost {lines:?} from {written:?}");
            rest = &rest[found.unwrap() + lines.len()..];
        }
    }
}
```

`written(text, marks)` edits the paragraph of `"x\n"` to that text and those marks. `Block::original(&self) -> Option<&str>` is `pub(super)`.

- [ ] **Step 2: Run them.** `cargo test -p castle-core note_document` — expected: does not compile.
- [ ] **Step 3: Implement it.**
  - First line: the original text before the content. Later lines: the same with everything except `>` and whitespace turned into spaces, leaving out a checkbox. Lines end the way the file's first line does, and a file without a final newline stays that way.
  - Emphasis uses the characters the block used when read, or `*` and `**`. Edge spaces move outside marks. Overlapping marks are split so they nest. A link whose text is its own address is written bare.
  - Escape in rising steps. After each, read the block back together with the document's link and footnote definitions, and stop at the first result that matches: no escaping; escape characters that opened something unwanted; switch `*` and `_`, and write the character next to a mark as a numeric reference, as `mdast-util-to-markdown` does; escape all ASCII punctuation in literal text.
- [ ] **Step 4: Run the tests again,** then `PROPTEST_CASES=20000 cargo test --release -p castle-core edited_text`. Expected: all pass.

### Task 6: Write changed structure, code and tables

**Files:**
- Modify: `note_document.rs`, `note_document/write.rs`, `note_document/tests.rs`

**Interfaces:**
- Produces:

```rust
impl NoteDocument {
    pub fn insert(&mut self, index: usize, containers: Vec<Container>, content: Content) -> BlockId;
    pub fn remove(&mut self, id: BlockId) -> Option<Block>;
}
impl Block {
    pub fn set_content(&mut self, content: Content);
    pub fn set_containers(&mut self, containers: Vec<Container>);
    pub fn cell_mut(&mut self, row: usize, column: usize) -> Option<&mut Text>; // forgets only that row's line
}
impl TableRow { pub fn new(cells: Vec<Text>) -> Self; }
```

Renumbering lists and merging blocks belong to the editing plan. Items are written with the numbers they hold.

- [ ] **Step 1: Write the failing tests.** `p`, `item` and `code` are small constructors.

```rust
#[test]
fn separates_new_blocks_the_way_their_neighbors_are() {
    let insert = |source: &str, index, containers, content| {
        let mut document = NoteDocument::read(source);
        document.insert(index, containers, content);
        document.write()
    };
    assert_eq!(insert("# H\ntext\n", 1, vec![], p("new")), "# H\n\nnew\n\ntext\n");
    assert_eq!(insert("- a\n- b\n", 1, vec![item('-')], p("new")), "- a\n- new\n- b\n");
    assert_eq!(insert("* a\n\n* b\n", 2, vec![item('*')], p("new")), "* a\n\n* b\n\n* new\n");
    assert_eq!(insert("> a\n", 1, vec![Container::Quote { first: false }], p("new")), "> a\n>\n> new\n");
    assert_eq!(insert("", 0, vec![], p("new")), "new\n");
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
fn rewrites_code_with_a_fence_that_can_hold_it() {
    assert_eq!(set_code("~~~rust x=1\na\n~~~\n", "b"), "~~~rust x=1\nb\n~~~\n");
    assert_eq!(set_code("```\na\n```\n", "```\nb"), "````\n```\nb\n````\n");
    assert_eq!(set_code("- ```\n  a\n  ```\n", "b\n\nc"), "- ```\n  b\n\n  c\n  ```\n");
    assert_eq!(set_code("    a\n", "b"), "```\nb\n```\n");
}

#[test]
fn rewrites_only_the_table_row_that_changed() {
    let mut document = NoteDocument::read("| a | b |\n|:--|--:|\n| 1   | 2 |\n| x | y |\n");
    let id = document.blocks()[0].id();
    *document.block_mut(id).unwrap().cell_mut(2, 1).unwrap() = Text::plain("p|q");
    assert_eq!(document.write(), "| a | b |\n|:--|--:|\n| 1   | 2 |\n| x | p\\|q |\n");
}
```

Also `proptest! fn built_documents_read_back_the_same(document in document())`: 0 to 12 inserted blocks of every `Content` except `Raw`, with up to 3 containers and up to 3 random marks each, must satisfy `NoteDocument::read(&document.write()).same_content(&document)`. The generator only builds structures reading can produce: a container opens with `first: true`, and code marks do not overlap links.

- [ ] **Step 2: Run them.** `cargo test -p castle-core note_document` — expected: does not compile.
- [ ] **Step 3: Implement it.**
  - Reuse a block's original gap when the same block still precedes it and neither has changed type since reading. Otherwise: nothing before an item in a tight list, or between hidden definitions; one blank line elsewhere, carrying the `>` of quotes that continue across it.
  - A new item copies the spacing of the nearest item in its list, and is tight if there is none.
  - Build the text before the content from the containers when they changed or the block is new.
  - A fence keeps its character and grows past the longest run inside. Table cells escape `|`. A changed or new table gets a new delimiter row only when its alignments or column count differ from the original's.
- [ ] **Step 4: Run the tests again,** then `PROPTEST_CASES=20000 cargo test --release -p castle-core note_document`. Expected: all pass.
- [ ] **Step 5: Check opening speed.** Add an `#[ignore]` test that reads a 10,000-line note built from paragraphs, lists and links, and prints the time. Run `cargo test --release -p castle-core reads_a_long_note -- --ignored --nocapture`. Expected: under 300 ms. The parser alone takes about 120 ms and `read` runs it twice, so this always runs off the main thread and never on a keystroke.

### Task 7: Resolve note links from the app

**Files:**
- Modify: `crates/castle_core/src/note_links.rs`, `crates/castle_core/src/obsidian.rs` (visibility only), `crates/castle_core/src/lib.rs`, `crates/castle_runtime/src/lib.rs`

**Interfaces:**
- Consumes: `obsidian::{create_index, parse_target, resolve_note, resolve_asset, select_note}`; `Atom::NoteLink`.
- Produces:

```rust
pub struct NoteLinkIndex(ObsidianIndex);
impl NoteLinkIndex {
    pub fn new(compilation: &CastleCompilation) -> Self;
    pub fn resolve(&self, target: &str, embed: bool, source_file: &str) -> Option<ResolvedNoteLink>;
}
pub enum ResolvedNoteLink {
    Note { route: String, title: String, heading: Option<String> }, // heading is a slug
    Asset { source_file: String },
}
// castle_runtime
impl AppSnapshot {
    pub fn resolve_note_link(&self, target: &str, embed: bool, source_file: &str) -> Option<ResolvedNoteLink>;
}
```

- [ ] **Step 1: Write the failing tests.**
  - `resolves_every_example_link_like_the_compiler` in `castle_core`: compile a temporary copy of `examples/library`. For each source note and each `Atom::NoteLink` in it, the resolved link must appear in that note's compiled `content` as `](route)`, or `](route#heading)` when there is a heading. Assert that more than 40 links were checked.
  - `resolves_links_like_the_reader` in `castle_runtime`: a snapshot of two notes, one titled `Garden Plan` in `notes/plans/garden.md`. `Garden Plan`, `garden` and `notes/plans/garden#First Steps` all resolve to its route, the last with heading `first-steps`. `missing` gives `None`.
- [ ] **Step 2: Run them.** `cargo test -p castle-core resolves_every_example_link` and `cargo test -p castle-runtime resolves_links_like` — expected: do not compile.
- [ ] **Step 3: Implement it.** `resolve` picks among ambiguous notes with `select_note`, and returns `None` for ambiguous assets, as `transform` does. `AppSnapshot` builds the index on first use in a `OnceLock`, like `relationship_views`.
- [ ] **Step 4: Run the tests again,** then the whole check: `cargo xtask test native`, `cargo xtask check-gpui`, and `rustfmt --edition 2024 --check` on the files this plan created or changed. Expected: all pass. If a failure is in the other session's files, report it and leave it alone.
- [ ] **Step 5: Report to Patryk** with the stage 1 result and the test results, and write the Editing plan next.

//! A note as blocks of text and formatting that can be edited.
//!
//! Every block owns whole lines of its file. Lines of blocks nobody edits are
//! kept, so they can be written back byte for byte.

use std::ops::Range;

mod editing;
mod read;
#[cfg(test)]
mod tests;
mod text;
mod write;

pub use editing::{BlockKind, EditorState, Position, Selection, Unit};
pub use text::{ATOM, Atom, Mark, MarkKind, Text};

#[derive(Clone, Debug)]
pub struct NoteDocument {
    blocks: Vec<Block>,
    frame: Frame,
    next_id: u64,
}

/// What a note's file has around its blocks.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Frame {
    /// Embedded fields are always read as a body, even if they start with `---`.
    field: bool,
    /// The byte order mark and frontmatter, as they stand in the file.
    head: String,
    /// Only present when editing a whole note. A repeated heading lives in
    /// the original bytes of `head`, including the gap after it.
    title: Option<NoteTitle>,
    /// Whatever follows the last block's lines.
    tail: String,
    /// How the file's first line ends.
    ending: &'static str,
    /// The file does not end with a line ending.
    ends_open: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct NoteTitle {
    text: String,
    source: crate::TitleSource,
    file: String,
    has_heading: bool,
}

impl NoteDocument {
    pub fn read(source: &str) -> Self {
        read::read(source)
    }

    /// Reads part of a note, so `---` on the first line is a divider.
    pub fn read_fragment(source: &str) -> Self {
        read::read_body(source, source)
    }

    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }
}

impl NoteDocument {
    #[cfg(test)]
    pub(crate) fn block_mut(&mut self, id: BlockId) -> Option<&mut Block> {
        self.blocks.iter_mut().find(|block| block.id == id)
    }

    /// Adds a block before the one at `index`.
    pub fn insert(
        &mut self,
        index: usize,
        containers: Vec<Container>,
        content: Content,
    ) -> BlockId {
        let block = self.new_block(containers, content);
        let id = block.id;
        self.blocks.insert(index, block);
        id
    }

    /// A block that is not in the document yet.
    pub fn new_block(&mut self, containers: Vec<Container>, content: Content) -> Block {
        let id = BlockId(self.next_id);
        self.next_id += 1;
        Block {
            id,
            containers,
            content,
            origin: None,
            style: Style::default(),
        }
    }

    /// Swaps the blocks in `range` for `blocks` and returns what was there.
    /// Unlike `remove`, it leaves the neighbors alone.
    pub fn splice(&mut self, range: Range<usize>, blocks: Vec<Block>) -> Vec<Block> {
        self.blocks.splice(range, blocks).collect()
    }

    pub fn index_of(&self, id: BlockId) -> Option<usize> {
        self.blocks.iter().position(|block| block.id == id)
    }

    /// Which block of the file each block is, counting from zero. A file does
    /// not hold empty paragraphs, so these have the number of the next block.
    pub fn numbers_in_file(&self) -> Vec<(BlockId, usize)> {
        let shown = self.shown().into_iter().map(|shown| shown.block.id);
        let mut shown = shown.peekable();
        let title = self.frame.title.as_ref();
        let mut number = usize::from(title.is_some_and(|title| title.has_heading));
        let blocks = self.blocks.iter();
        blocks
            .map(|block| {
                let here = (block.id, number);
                number += usize::from(shown.next_if_eq(&block.id).is_some());
                here
            })
            .collect()
    }

    /// The block after it begins the containers that this one began and both
    /// were in.
    pub fn remove(&mut self, id: BlockId) -> Option<Block> {
        let index = self.index_of(id)?;
        let removed = self.blocks.remove(index);
        if let Some(next) = self.blocks.get_mut(index) {
            take_over(&mut next.containers, &removed.containers);
        }
        Some(removed)
    }
}

/// Unique within its document, and never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlockId(u64);

impl BlockId {
    /// Counts up from the first block of the document.
    pub fn number(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Debug)]
pub struct Block {
    id: BlockId,
    containers: Vec<Container>,
    content: Content,
    origin: Option<Origin>,
    style: Style,
}

/// Where a block came from in the file it was read from.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Origin {
    /// The block before it, and the lines between the two.
    after: Option<BlockId>,
    gap: String,
    /// Whether it followed the item before it in its list without a blank
    /// line.
    tight: Option<bool>,
    /// What stands before the content, such as `> - [ ] `.
    lead: String,
    /// What its containers put before its later lines.
    indents: Vec<String>,
    containers: Vec<Container>,
    shape: Shape,
    /// A table's second line, and the alignments it gives.
    delimiter: Option<(Vec<Alignment>, String)>,
    /// Its whole lines, until it is edited.
    lines: Option<String>,
}

/// What decides which blocks may follow each other without a blank line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Empty,
    Paragraph,
    Heading,
    Code,
    Table,
    Divider,
    Raw,
    Hidden,
}

/// Choices between ways to write the same thing.
#[derive(Clone, Debug)]
struct Style {
    italic: char,
    bold: char,
    /// Hard breaks end in a backslash instead of two spaces.
    backslash: bool,
    /// Headings are underlined.
    underlined: bool,
    /// `None` when code is indented instead.
    fence: Option<(char, usize)>,
    /// The code reaches the end of the note without a closing fence.
    unclosed: bool,
    links: Vec<LinkStyle>,
}

/// How links and images with this address are written, if not in full.
#[derive(Clone, Debug)]
struct LinkStyle {
    address: String,
    title: Option<String>,
    form: LinkForm,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum LinkForm {
    /// `<address>`
    Angled,
    /// `[text][label]`. Where the text is the label, `ending` is enough.
    Reference { label: String, ending: &'static str },
}

impl Default for Style {
    fn default() -> Self {
        Self {
            italic: '*',
            bold: '*',
            backslash: true,
            underlined: false,
            fence: Some(('`', 3)),
            unclosed: false,
            links: Vec::new(),
        }
    }
}

impl Block {
    pub fn id(&self) -> BlockId {
        self.id
    }

    /// Outermost first.
    pub fn containers(&self) -> &[Container] {
        &self.containers
    }

    pub fn content(&self) -> &Content {
        &self.content
    }

    /// Its texts, also that of code and literal Markdown. Those of a table
    /// come with their row and column.
    pub fn leaves(&self) -> impl Iterator<Item = (Option<(usize, usize)>, &str)> {
        editing::leaves(self)
            .into_iter()
            .map(|cell| (cell, editing::leaf_text(self, cell)))
    }

    /// The text of a paragraph or heading.
    pub fn text(&self) -> Option<&Text> {
        match &self.content {
            Content::Paragraph(text) | Content::Heading { text, .. } => Some(text),
            _ => None,
        }
    }

    /// Display fences have to stay on their own lines when editing or pasting.
    fn is_display_math(&self) -> bool {
        matches!(&self.content, Content::Paragraph(text) if text.text.len() == ATOM.len_utf8()
            && matches!(&text.atoms[..], [Atom::Math { display: true, .. }]))
    }

    fn accepts_prose(&self) -> bool {
        self.text().is_some() && !self.is_display_math()
    }

    pub fn text_mut(&mut self) -> Option<&mut Text> {
        match &mut self.content {
            Content::Paragraph(text) | Content::Heading { text, .. } => {
                if let Some(origin) = &mut self.origin {
                    origin.lines = None;
                }
                Some(text)
            }
            _ => None,
        }
    }

    /// The text of a paragraph or heading, or of a table's cell.
    pub fn text_at(&self, cell: Option<(usize, usize)>) -> Option<&Text> {
        let Some((row, column)) = cell else {
            return self.text();
        };
        let Content::Table(table) = &self.content else {
            return None;
        };
        table.rows.get(row)?.cells.get(column)
    }

    pub fn text_at_mut(&mut self, cell: Option<(usize, usize)>) -> Option<&mut Text> {
        match cell {
            Some((row, column)) => self.cell_mut(row, column),
            None => self.text_mut(),
        }
    }

    pub fn set_content(&mut self, content: Content) {
        self.content = content;
        self.forget_lines();
    }

    /// Ticks or clears the box of an item this block begins. Nothing else in
    /// the file changes.
    pub fn set_checked(&mut self, level: usize, value: bool) -> bool {
        fn has_box(container: &Container) -> bool {
            matches!(
                container,
                Container::Item {
                    checked: Some(_),
                    first: true,
                    ..
                }
            )
        }
        if !self.containers.get(level).is_some_and(has_box) {
            return false;
        }
        let earlier = self.containers[..level]
            .iter()
            .filter(|container| has_box(container))
            .count();
        if let Some(origin) = &mut self.origin
            && origin.containers == self.containers
        {
            let mut boxes = (0..origin.lead.len()).filter(|at| {
                let rest = &origin.lead.as_bytes()[*at..];
                [&b"[ ]"[..], b"[x]", b"[X]"]
                    .iter()
                    .any(|checkbox| rest.starts_with(checkbox))
            });
            if let Some(at) = boxes.nth(earlier) {
                let sign = if value { "x" } else { " " };
                origin.lead.replace_range(at + 1..at + 2, sign);
                if let Some(lines) = &mut origin.lines {
                    lines.replace_range(at + 1..at + 2, sign);
                }
                origin.containers[level].check(value);
            }
        }
        self.containers[level].check(value);
        true
    }

    /// Changes the number of an item this block begins.
    fn set_number(&mut self, level: usize, value: u64) {
        let mut containers = self.containers.clone();
        let Some(Container::Item {
            marker: Marker::Number { value: number, .. },
            ..
        }) = containers.get_mut(level)
        else {
            return;
        };
        let was = std::mem::replace(number, value).to_string();
        let is = value.to_string();
        // One of another length would move everything after it.
        let origin = self.origin.as_mut().filter(|origin| {
            was.len() == is.len()
                && origin.containers == self.containers
                && self.containers[..level].iter().all(|it| !it.is_first())
        });
        let at = origin
            .as_ref()
            .and_then(|origin| origin.lead.find(|c: char| c.is_ascii_digit()))
            .filter(|at| {
                origin
                    .as_ref()
                    .is_some_and(|it| it.lead[*at..].starts_with(&was))
            });
        let (Some(origin), Some(at)) = (origin, at) else {
            return self.set_containers(containers);
        };
        origin.lead.replace_range(at..at + was.len(), &is);
        if let Some(lines) = &mut origin.lines {
            lines.replace_range(at..at + was.len(), &is);
        }
        origin.containers.clone_from(&containers);
        self.containers = containers;
    }

    pub fn set_containers(&mut self, containers: Vec<Container>) {
        self.containers = containers;
        self.forget_lines();
    }

    /// A table's cell. Other rows of the table keep their lines.
    pub fn cell_mut(&mut self, row: usize, column: usize) -> Option<&mut Text> {
        let Content::Table(table) = &mut self.content else {
            return None;
        };
        let row = table.rows.get_mut(row)?;
        let cell = row.cells.get_mut(column)?;
        row.line = None;
        if let Some(origin) = &mut self.origin {
            origin.lines = None;
        }
        Some(cell)
    }

    /// Its lines in the file, unless it was edited.
    fn original(&self) -> Option<&str> {
        self.origin.as_ref()?.lines.as_deref()
    }

    /// Whether both come from the same lines, with the same around them, and
    /// were not edited.
    fn is_as_read(&self, other: &Self) -> bool {
        self.original().is_some()
            && self.origin == other.origin
            && self.containers == other.containers
            && self.content == other.content
    }

    fn forget_lines(&mut self) {
        if let Some(origin) = &mut self.origin {
            origin.lines = None;
        }
    }

    fn shape(&self) -> Shape {
        match &self.content {
            Content::Paragraph(text) if text.is_blank() => Shape::Empty,
            Content::Paragraph(_) => Shape::Paragraph,
            Content::Heading { .. } => Shape::Heading,
            Content::Code { .. } => Shape::Code,
            Content::Table(_) => Shape::Table,
            Content::Divider => Shape::Divider,
            Content::Raw { hidden: false, .. } => Shape::Raw,
            Content::Raw { hidden: true, .. } => Shape::Hidden,
        }
    }
}

/// Begins the containers `before` began, as far as a block is in them.
fn take_over(containers: &mut [Container], before: &[Container]) {
    for (container, before) in containers.iter_mut().zip(before) {
        if container.is_first() {
            break;
        }
        if before.is_first() && container.continues(before) {
            container.clone_from(before);
        }
        container.set_first(before.is_first());
    }
}

/// `first` marks the block that begins the container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Container {
    Quote {
        first: bool,
    },
    /// Neighboring items form one list when their bullets, or the delimiters
    /// after their numbers, match.
    Item {
        marker: Marker,
        /// Counts only for the block that begins the item, as the marker's
        /// number does.
        checked: Option<bool>,
        first: bool,
    },
    Footnote {
        label: String,
        first: bool,
    },
}

impl Container {
    /// Whether the block begins the container.
    pub fn is_first(&self) -> bool {
        match self {
            Self::Quote { first } | Self::Item { first, .. } | Self::Footnote { first, .. } => {
                *first
            }
        }
    }

    /// Whether a block in this container can be in the one `before` was in.
    fn continues(&self, before: &Self) -> bool {
        match (self, before) {
            (Self::Quote { .. }, Self::Quote { .. }) => true,
            (Self::Item { .. }, Self::Item { .. }) => self.continues_list(before),
            (Self::Footnote { label, .. }, Self::Footnote { label: other, .. }) => label == other,
            _ => false,
        }
    }

    /// Whether two neighboring items form one list.
    pub fn continues_list(&self, before: &Self) -> bool {
        let family = |container: &Self| match container {
            Self::Item { marker, .. } => Some(match marker {
                Marker::Bullet(bullet) => *bullet,
                Marker::Number { delimiter, .. } => *delimiter,
            }),
            _ => None,
        };
        family(self).is_some() && family(self) == family(before)
    }

    fn check(&mut self, value: bool) {
        if let Self::Item { checked, .. } = self {
            *checked = Some(value);
        }
    }

    fn set_first(&mut self, value: bool) {
        match self {
            Self::Quote { first } | Self::Item { first, .. } | Self::Footnote { first, .. } => {
                *first = value;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marker {
    Bullet(char),
    Number { value: u64, delimiter: char },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    Paragraph(Text),
    Heading {
        level: u8,
        text: Text,
    },
    Code {
        language: String,
        /// The rest of the line that names the language.
        info: String,
        code: String,
    },
    Table(Table),
    Divider,
    /// Markdown shown as it is written. Link definitions are hidden.
    Raw {
        text: String,
        hidden: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub alignments: Vec<Alignment>,
    /// The first row is the header.
    pub rows: Vec<TableRow>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alignment {
    Default,
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug)]
pub struct TableRow {
    cells: Vec<Text>,
    /// Its line in the file, until it is edited.
    line: Option<String>,
}

impl PartialEq for TableRow {
    fn eq(&self, other: &Self) -> bool {
        self.cells == other.cells
    }
}

impl Eq for TableRow {}

impl TableRow {
    pub fn new(cells: Vec<Text>) -> Self {
        Self { cells, line: None }
    }

    pub fn cells(&self) -> &[Text] {
        &self.cells
    }
}

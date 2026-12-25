//! Blocks to Markdown.

mod inline;

use std::{borrow::Cow, collections::HashSet, ops::Range, sync::LazyLock};

pub(super) use self::inline::source_of;
use self::inline::{Cells, Inline, Place, escape_all};
use super::{
    Alignment, Atom, Block, BlockId, Container, Content, Marker, NoteDocument, Shape, Style, Table,
    Text,
    read::{Parsed, unix},
    take_over,
};
use crate::frontmatter::split_frontmatter;

/// Stands beside a checkbox that has no text of its own.
static EMPTY: LazyLock<Block> = LazyLock::new(|| Block {
    id: BlockId(u64::MAX),
    containers: Vec::new(),
    content: Content::Paragraph(Text::default()),
    origin: None,
    style: Style::default(),
});

/// How much to parse while looking for a spelling, in bytes.
const PATIENCE: usize = 4_000_000;

impl NoteDocument {
    /// Blocks that were not edited keep their bytes.
    pub fn write(&self) -> String {
        self.try_write().unwrap_or_else(|inexact| inexact)
    }

    /// Returns the file as an error if it would not show the same as this
    /// document. It still has all the text.
    ///
    /// After an edit, the result is read back: the parser sometimes sees a
    /// block differently because of something earlier in the file. Then that
    /// block, or one beside it, is spelled out more carefully, as long as that
    /// helps.
    pub fn try_write(&self) -> Result<String, String> {
        let shown = self.shown();
        let mut careful = HashSet::new();
        let mut written = self.compose(&shown, &careful);
        // Reading numbers the blocks from zero.
        let is_edited = self.next_id != self.blocks.len() as u64
            || self
                .blocks
                .iter()
                .enumerate()
                .any(|(index, block)| block.id.0 != index as u64 || block.original().is_none());
        if !is_edited {
            return Ok(written.text);
        }
        let mut misread = written.misread(&shown);
        let mut best = (misread.len(), written.text.clone());
        let mut hopeless = HashSet::new();
        let mut attempts = (PATIENCE / written.text.len().max(1)).clamp(8, 400);
        while let Some(index) = misread
            .iter()
            .copied()
            .find(|index| !hopeless.contains(index))
        {
            let (next, before) = (index + 1, index.wrapping_sub(1));
            let around = |indexes: &[usize]| {
                let blocks = indexes.iter().filter_map(|index| shown.get(*index));
                blocks.map(|block| block.block.id).collect::<Vec<_>>()
            };
            // The parser counts a tab after a marker as less than it is, which
            // matters to everything below it in the item.
            let has_tab = |block: &&Shown| {
                let origin = block.block.origin.as_ref();
                origin.is_some_and(|origin| origin.lead.contains('\t'))
            };
            let earlier = &shown[..index.min(shown.len())];
            let tabs = earlier.iter().filter(has_tab);
            let tabs = tabs.map(|block| block.block.id).collect::<Vec<_>>();
            let helpful = [
                around(&[index]),
                around(&[next]),
                around(&[before]),
                around(&[index, next, before]),
                tabs,
            ]
            .into_iter()
            .find_map(|ids| {
                let more = careful.iter().copied().chain(ids).collect::<HashSet<_>>();
                if more.len() == careful.len() || attempts == 0 {
                    return None;
                }
                attempts -= 1;
                let written = self.compose(&shown, &more);
                let misread = written.misread(&shown);
                let is_better = misread
                    .iter()
                    .find(|index| !hopeless.contains(*index))
                    .is_none_or(|first| *first > index);
                is_better.then_some((more, written, misread))
            });
            let Some(helpful) = helpful else {
                hopeless.insert(index);
                continue;
            };
            (careful, written, misread) = helpful;
            if misread.len() < best.0 {
                best = (misread.len(), written.text.clone());
            }
        }
        match best {
            (0, text) => Ok(text),
            (_, text) => Err(text),
        }
    }

    pub(super) fn compose(&self, shown: &[Shown], careful: &HashSet<BlockId>) -> Composed {
        let inline = Inline::new(shown);
        let mut spans = Vec::with_capacity(shown.len());
        let mut written = self.frame.head.clone();
        let mut indents = Vec::new();
        let mut rewritten = false;
        for (index, block) in shown.iter().enumerate() {
            let is_careful = careful.contains(&block.block.id);
            let in_place = block.in_place(before(shown, index));
            self.end_line(&mut written);
            let start = written.len();
            let gap = self.gap(shown, index, &indents, is_careful);
            written.push_str(&gap);
            let next_in_place = shown
                .get(index + 1)
                .is_none_or(|next| next.in_place(Some(block)));
            // An item that was empty takes in indented lines after a blank one
            // once it has text.
            let aligned = in_place
                && block
                    .block
                    .origin
                    .as_ref()
                    .is_some_and(|origin| origin.gap == gap)
                && before(shown, index).is_none_or(|before| {
                    let origin = before.block.origin.as_ref();
                    origin.is_some_and(|origin| origin.indents == indents)
                        && (gap.is_empty()
                            || before.keeps_shape()
                            || origin.is_some_and(|origin| origin.shape != Shape::Empty))
                });
            let lines = block
                .kept_lines(&indents, aligned)
                .filter(|_| next_in_place || !block.block.style.unclosed)
                .filter(|_| !is_careful);
            rewritten = lines.is_none();
            if let (Some(lines), Some(origin)) = (lines, &block.block.origin) {
                written.push_str(lines);
                spans.push(start..written.len());
                indents = self::indents(&origin.lead, &block.containers, &indents);
                continue;
            }
            let mut lead = block.lead(&indents, aligned, is_careful);
            indents = self::indents(&lead, &block.containers, &indents);
            if lead.ends_with('\n') {
                // Indented code left its indentation out of the lead.
                lead.push_str(&indents.concat());
            }
            let mut content =
                block.content(&inline, &indents.concat(), !gap.is_empty(), is_careful);
            if content.is_empty() && block.first() == block.containers.len() {
                // Nothing else would hold its place.
                "&#x20;".clone_into(&mut content);
            }
            let mut lines = if content.is_empty() {
                bare_lead(&lead)
            } else if lead.is_empty() || lead.ends_with([' ', '\t']) {
                lead + &content
            } else {
                lead + " " + &content
            };
            lines.push('\n');
            written.push_str(&lines.replace('\n', self.frame.ending));
            spans.push(start..written.len());
        }
        if rewritten && self.frame.ends_open && self.frame.tail.is_empty() {
            written.truncate(written.len() - self.frame.ending.len());
        }
        // Marks of a quote that is gone would open another one.
        let quotes = |block: &Shown| {
            let quotes = |container: &&Container| matches!(container, Container::Quote { .. });
            block.containers.iter().filter(quotes).count()
        };
        let open = shown.last().map_or(0, quotes);
        if self
            .frame
            .tail
            .lines()
            .any(|line| line.matches('>').count() > open)
        {
            written.push_str(&self.frame.tail.replace(['>', ' ', '\t'], ""));
        } else {
            written.push_str(&self.frame.tail);
        }
        // A first divider would open frontmatter if there are dashes later on.
        let head = self.frame.head.trim_start_matches('\u{feff}').len();
        if !self.frame.field
            && head == 0
            && split_frontmatter(&written[self.frame.head.len()..]).is_some()
        {
            written.replace_range(self.frame.head.len()..self.frame.head.len() + 3, "***");
        }
        Composed {
            text: written,
            spans,
            body_start: (self.frame.field
                || self
                    .frame
                    .title
                    .as_ref()
                    .is_some_and(|title| title.has_heading))
            .then_some(self.frame.head.len()),
        }
    }

    /// Whether `written`, read from a file, shows what this document does.
    /// Markdown can spell one document in several ways: bullets, emphasis
    /// characters and item numbers after a list's first are ignored, and so is
    /// what writing cannot keep. Web addresses may have become links.
    pub fn same_content(&self, written: &Self) -> bool {
        let (ours, theirs) = (self.shown(), written.shown());
        ours.len() == theirs.len()
            && theirs
                .iter()
                .enumerate()
                .all(|(index, theirs)| shows(&ours, index, theirs))
    }

    /// The blocks a file can hold. Empty paragraphs are left out, unless they
    /// are all there is of an item or quote. A checkbox always has a paragraph
    /// beside it.
    pub(super) fn shown(&self) -> Vec<Shown<'_>> {
        let notes = self
            .blocks
            .iter()
            .flat_map(|block| &block.containers)
            .filter_map(|container| match container {
                Container::Footnote { label, .. } => Some(footnote_key(label)),
                _ => None,
            })
            .collect::<HashSet<_>>();
        let mut shown: Vec<Shown> = Vec::with_capacity(self.blocks.len());
        let mut left_out: Option<Vec<Container>> = None;
        for (index, block) in self.blocks.iter().enumerate() {
            let mut containers = Cow::Borrowed(block.containers.as_slice());
            if let Some(before) = left_out.take() {
                take_over(containers.to_mut(), &before);
            }
            let before = shown.last().map_or(&[][..], |before| &before.containers);
            let continued = containers
                .iter()
                .zip(before)
                .take_while(|(container, before)| {
                    !container.is_first() && container.continues(before)
                })
                .count();
            if containers[continued..]
                .iter()
                .any(|container| !container.is_first())
            {
                for container in &mut containers.to_mut()[continued..] {
                    container.set_first(true);
                }
            }
            let shape = block.shape();
            // A file can hold spaces that are spelled out.
            let is_spelled_out = block.origin.as_ref().is_some_and(|origin| {
                let lines = origin.lines.as_deref().unwrap_or_default();
                lines.trim_end().len() > origin.lead.len()
            });
            if shape == Shape::Empty && !is_spelled_out {
                if continued == containers.len() {
                    continue;
                }
                let has_box = matches!(
                    containers.last(),
                    Some(Container::Item {
                        checked: Some(_),
                        ..
                    })
                );
                let goes_on = self.blocks.get(index + 1).is_some_and(|next| {
                    next.containers.len() >= containers.len()
                        && next
                            .containers
                            .iter()
                            .zip(containers.iter())
                            .all(|(next, this)| !next.is_first() && next.continues(this))
                });
                if goes_on && !has_box {
                    left_out = Some(containers.into_owned());
                    continue;
                }
            }
            for level in continued..containers.len() {
                let is_alone = level + 1 < containers.len()
                    || !matches!(shape, Shape::Paragraph | Shape::Empty);
                let has_box = matches!(
                    containers[level],
                    Container::Item {
                        checked: Some(_),
                        first: true,
                        ..
                    }
                );
                if has_box && is_alone {
                    shown.push(Shown {
                        block: &EMPTY,
                        containers: Cow::Owned(containers[..=level].to_vec()),
                        content: Cow::Borrowed(&EMPTY.content),
                    });
                    for container in &mut containers.to_mut()[..=level] {
                        container.set_first(false);
                    }
                }
            }
            shown.push(Shown {
                block,
                containers,
                content: with_footnotes(&block.content, &notes),
            });
        }
        shown
    }

    fn end_line(&self, written: &mut String) {
        let line = written.trim_end_matches('\u{feff}');
        if !line.is_empty() && !line.ends_with(['\r', '\n']) {
            written.push_str(self.frame.ending);
        }
    }

    /// The lines between a block and the one before it.
    fn gap<'a>(
        &self,
        shown: &[Shown<'a>],
        index: usize,
        indents: &[String],
        is_careful: bool,
    ) -> Cow<'a, str> {
        let block = &shown[index];
        let Some(before) = before(shown, index) else {
            return Cow::Borrowed("");
        };
        if block.in_place(Some(before))
            && let Some(origin) = &block.block.origin
            && (!origin.gap.is_empty()
                || (!is_careful && block.keeps_shape() && before.keeps_shape()))
        {
            return Cow::Borrowed(&origin.gap);
        }
        if !is_careful && block.is_tight(shown, index, before) {
            return Cow::Borrowed("");
        }
        let line = indents[..block.first().min(indents.len())].concat();
        Cow::Owned(line.trim_end().to_owned() + self.frame.ending)
    }
}

/// A block as it goes into the file.
pub(super) struct Shown<'a> {
    pub(super) block: &'a Block,
    containers: Cow<'a, [Container]>,
    content: Cow<'a, Content>,
}

/// A file, and the lines of each block with the gap before it.
pub(super) struct Composed {
    pub text: String,
    spans: Vec<Range<usize>>,
    body_start: Option<usize>,
}

impl Composed {
    /// The blocks that the file would show differently.
    fn misread(&self, shown: &[Shown]) -> Vec<usize> {
        let read = match self.body_start {
            Some(start) => super::read::read_body(&self.text, &self.text[start..]),
            None => NoteDocument::read(&self.text),
        };
        let mut at = read.frame.head.len();
        let starts = read
            .blocks
            .iter()
            .filter_map(|block| block.origin.as_ref())
            .map(|origin| {
                let start = at + origin.gap.len();
                at = start + origin.lines.as_ref().map_or(0, String::len);
                start
            })
            .collect::<Vec<_>>();
        let start = |block: &Shown| starts.get(block.block.id.0 as usize).copied();
        let read = read.shown();
        let mut rest = &read[..];
        let mut misread = Vec::new();
        for (index, span) in self.spans.iter().enumerate() {
            let count = rest
                .iter()
                .take_while(|block| start(block) < Some(span.end))
                .count();
            let (here, later) = rest.split_at(count);
            rest = later;
            let is_same = match here {
                [block] => shows(shown, index, block),
                _ => false,
            };
            if !is_same && !shown[index].is_loose_source() {
                misread.push(index);
            }
        }
        if !rest.is_empty() {
            misread.push(shown.len());
        }
        misread
    }
}

/// Footnotes that nothing defines are only text to Markdown.
fn with_footnotes<'a>(content: &'a Content, notes: &HashSet<String>) -> Cow<'a, Content> {
    let undefined = |atom: &Atom| match atom {
        Atom::Footnote { label } if !notes.contains(&footnote_key(label)) => {
            Some(format!("[^{label}]"))
        }
        _ => None,
    };
    let needs_change = |text: &Text| text.atoms.iter().any(|atom| undefined(atom).is_some());
    let mut content = Cow::Borrowed(content);
    match content.as_ref() {
        Content::Paragraph(text) | Content::Heading { text, .. } if needs_change(text) => {
            if let Content::Paragraph(text) | Content::Heading { text, .. } = content.to_mut() {
                text.write_out(undefined);
            }
        }
        Content::Table(table)
            if table
                .rows
                .iter()
                .any(|row| row.cells.iter().any(needs_change)) =>
        {
            if let Content::Table(table) = content.to_mut() {
                for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
                    cell.write_out(undefined);
                }
            }
        }
        _ => {}
    }
    content
}

/// Labels match whatever their case and spacing.
pub(super) fn footnote_key(label: &str) -> String {
    let words = label.split_whitespace().collect::<Vec<_>>();
    words.join(" ").to_lowercase()
}

fn before<'a, 'b>(shown: &'a [Shown<'b>], index: usize) -> Option<&'a Shown<'b>> {
    shown.get(index.checked_sub(1)?)
}

impl Shown<'_> {
    /// How many containers continue from the block before.
    fn first(&self) -> usize {
        first(&self.containers)
    }

    /// Markdown shown as it is written, whose edited source reads as something
    /// else on its own. That is what was asked for.
    fn is_loose_source(&self) -> bool {
        let Content::Raw {
            text,
            hidden: false,
        } = self.content.as_ref()
        else {
            return false;
        };
        self.block.original().is_none()
            && !matches!(
                &NoteDocument::read_fragment(text).blocks[..],
                [block] if block.content == *self.content
            )
    }

    /// A checkbox without text.
    fn is_lone_box(&self) -> bool {
        self.block.shape() == Shape::Empty
            && matches!(
                self.containers.last(),
                Some(Container::Item {
                    checked: Some(_),
                    first: true,
                    ..
                })
            )
    }

    fn keeps_containers(&self) -> bool {
        let origin = self.block.origin.as_ref();
        origin.is_some_and(|origin| origin.containers == *self.containers)
    }

    fn keeps_shape(&self) -> bool {
        let origin = self.block.origin.as_ref();
        origin.is_some_and(|origin| origin.shape == self.block.shape())
    }

    /// Whether it still follows the block it followed in the file.
    fn in_place(&self, before: Option<&Shown>) -> bool {
        let after = self.block.origin.as_ref().map(|origin| origin.after);
        after == Some(before.map(|before| before.block.id))
            && self.keeps_containers()
            && before.is_none_or(Shown::keeps_containers)
    }

    /// The lead it had, if that still puts it in its containers. The first
    /// line after some blocks can leave out the lead, which works only there.
    fn kept_lead(&self, indents: &[String], aligned: bool, bare: bool) -> Option<&str> {
        let origin = self.block.origin.as_ref()?;
        if !self.keeps_containers() {
            return None;
        }
        let mut cursor = Cursor::new(&origin.lead);
        for level in 0..self.first() {
            let (was, is) = (origin.indents.get(level)?, indents.get(level)?);
            if was.len() != is.len() {
                return None;
            }
            if !cursor.pass(&self.containers[level], is) && !bare {
                return None;
            }
        }
        if aligned {
            return Some(&origin.lead);
        }
        // Spaces in front could put it into the item before it, or make it
        // indented code.
        let mut is_indented = cursor.is_at_space();
        if self.block.shape() != Shape::Code || self.block.style.fence.is_some() {
            for container in &self.containers[self.first()..] {
                cursor.open(container);
            }
            is_indented |= cursor.is_at_space();
        }
        (!is_indented).then_some(&origin.lead)
    }

    fn kept_lines(&self, indents: &[String], aligned: bool) -> Option<&str> {
        let lines = self.block.original()?;
        self.kept_lead(indents, aligned, aligned)?;
        let indented_code = self.block.shape() == Shape::Code
            && self.block.style.fence.is_none()
            && self.first() == self.containers.len();
        (aligned || !indented_code).then_some(lines)
    }

    fn lead(&self, indents: &[String], aligned: bool, is_careful: bool) -> String {
        let was_indented_code = self.block.style.fence.is_none();
        if let Some(lead) = self.kept_lead(indents, aligned, false)
            && !was_indented_code
            // The parser counts a tab after a marker as less than it is, and
            // spaces before a fence change what is inside it.
            && !(is_careful
                && (lead.contains(['\r', '\n', '\t']) || self.block.shape() == Shape::Code))
        {
            return unix(lead);
        }
        let mut lead = String::new();
        for (level, container) in self.containers.iter().enumerate() {
            match container {
                container if !container.is_first() => lead.push_str(&indents[level]),
                Container::Quote { .. } => lead.push_str("> "),
                Container::Item {
                    marker, checked, ..
                } => {
                    match marker {
                        Marker::Bullet(bullet) => lead.push(*bullet),
                        Marker::Number { value, delimiter } => {
                            lead.push_str(&format!("{value}{delimiter}"));
                        }
                    }
                    lead.push_str(match checked {
                        Some(true) => " [x] ",
                        Some(false) => " [ ] ",
                        None => " ",
                    });
                }
                Container::Footnote { label, .. } => lead.push_str(&format!("[^{label}]: ")),
            }
        }
        lead
    }

    fn content(
        &self,
        inline: &Inline,
        indent: &str,
        after_blank: bool,
        is_careful: bool,
    ) -> String {
        let style = &self.block.style;
        match self.content.as_ref() {
            Content::Paragraph(text) => {
                let item = self.containers.last().filter(|last| last.is_first());
                inline.write(text, style, &Place::Paragraph(item), indent, is_careful)
            }
            Content::Heading { level, text } => {
                inline.heading(*level, text, style, indent, is_careful)
            }
            Content::Code {
                language,
                info,
                code,
            } => indent_lines(&self.code(language, info, code), indent),
            Content::Table(table) => self.table(table, inline, indent, is_careful),
            Content::Divider => {
                let opens_item = self.containers[self.first()..]
                    .iter()
                    .any(|container| matches!(container, Container::Item { .. }));
                if opens_item {
                    // `- ---` would be one divider without an item.
                    "___"
                } else if after_blank {
                    "---"
                } else {
                    // Dashes would open frontmatter or underline a heading.
                    "***"
                }
                .to_owned()
            }
            Content::Raw { text, .. } => indent_lines(text, indent),
        }
    }

    fn code(&self, language: &str, info: &str, code: &str) -> String {
        let mut named = format!("{language} {info}").trim().to_owned();
        let (mut fence, length) = self.block.style.fence.unwrap_or(('`', 3));
        if named.contains('`') {
            fence = '~';
        }
        let probe = format!("~~~{named}\n~~~\n");
        let reads_back = Parsed::parse(&probe)
            .and_then(|parsed| parsed.pieces())
            .is_some_and(|pieces| {
                matches!(&pieces[..], [piece] if matches!(
                    &piece.content,
                    Content::Code { language: l, info: i, code } if l == language && i == info && code.is_empty()
                ))
            });
        if !reads_back {
            named = escape_all(&named);
        }
        let longest = code
            .split('\n')
            .map(|line| {
                let line = line.trim_start();
                line.len() - line.trim_start_matches(fence).len()
            })
            .max()
            .unwrap_or_default();
        let fence = fence.to_string().repeat(length.max(longest + 1));
        if code.is_empty() {
            format!("{fence}{named}\n{fence}")
        } else {
            format!("{fence}{named}\n{code}\n{fence}")
        }
    }

    fn table(&self, table: &Table, inline: &Inline, indent: &str, is_careful: bool) -> String {
        let columns = table
            .rows
            .first()
            .map_or(1, |header| header.cells.len())
            .max(table.alignments.len())
            .max(1);
        let empty = Text::default();
        let mut lines = table
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                if let Some(line) = &row.line
                    && !is_careful
                    && (index > 0 || row.cells.len() == columns)
                {
                    return line.clone();
                }
                let cells = (0..row.cells.len().max(columns))
                    .map(|column| {
                        let text = row.cells.get(column).unwrap_or(&empty);
                        inline.write(text, &self.block.style, &Place::Cell, "", is_careful)
                    })
                    .collect::<Vec<_>>();
                format!("| {} |", cells.join(" | "))
            })
            .collect::<Vec<_>>();
        if lines.is_empty() {
            lines.push(format!("|{}", "  |".repeat(columns)));
        }
        let kept = self
            .block
            .origin
            .as_ref()
            .and_then(|origin| origin.delimiter.as_ref())
            .filter(|(alignments, _)| {
                *alignments == table.alignments && alignments.len() == columns
            });
        let delimiter = kept.map_or_else(
            || {
                let cells = (0..columns)
                    .map(|column| match table.alignments.get(column) {
                        Some(Alignment::Left) => ":--",
                        Some(Alignment::Center) => ":-:",
                        Some(Alignment::Right) => "--:",
                        Some(Alignment::Default) | None => "---",
                    })
                    .collect::<Vec<_>>();
                format!("| {} |", cells.join(" | "))
            },
            |(_, line)| line.clone(),
        );
        lines.insert(1, delimiter);
        indent_lines(&lines.join("\n"), indent)
    }

    /// Whether it can follow `before` without a blank line.
    fn is_tight(&self, shown: &[Shown], index: usize, before: &Shown) -> bool {
        let level = self.first();
        if level == self.containers.len()
            && before.containers.len() == level
            && before.is_lone_box()
        {
            return matches!(self.block.shape(), Shape::Heading | Shape::Code);
        }
        if self.block.shape() == Shape::Hidden && before.block.shape() == Shape::Hidden {
            return level == self.containers.len() && level == before.containers.len();
        }
        if !matches!(self.containers.get(level), Some(Container::Item { .. })) {
            return false;
        }
        if follows_in_list(&self.containers, &before.containers) {
            return !matches!(before.block.shape(), Shape::Raw | Shape::Table)
                && self.list_is_tight(shown, index, level);
        }
        let nested = level > 0
            && before.containers.len() == level
            && matches!(self.containers[level - 1], Container::Item { .. });
        nested
            && match before.block.shape() {
                Shape::Heading => true,
                Shape::Paragraph | Shape::Empty => self.can_interrupt(),
                _ => false,
            }
    }

    /// Whether an item can directly follow a line of text. Empty ones cannot,
    /// nor those with a number other than one.
    fn can_interrupt(&self) -> bool {
        self.block.shape() != Shape::Empty
            && !self.containers[self.first()..].iter().any(|container| {
                matches!(
                    container,
                    Container::Item {
                        marker: Marker::Number { value, .. },
                        ..
                    } if *value != 1
                )
            })
    }

    /// A new item is spaced as the nearest one in its list.
    fn list_is_tight(&self, shown: &[Shown], index: usize, level: usize) -> bool {
        let spacing = |block: &Shown| {
            (block.first() == level && block.keeps_containers())
                .then(|| block.block.origin.as_ref()?.tight)
                .flatten()
        };
        let in_list = |block: &&Shown| {
            block
                .containers
                .get(level)
                .is_some_and(|container| container.continues_list(&self.containers[level]))
        };
        let earlier = shown[..index].iter().rev().take_while(in_list);
        let later = shown[index + 1..].iter().take_while(in_list);
        spacing(self)
            .or_else(|| earlier.filter_map(spacing).next())
            .or_else(|| later.filter_map(spacing).next())
            .unwrap_or(true)
    }
}

/// The first container that a block begins.
fn first(containers: &[Container]) -> usize {
    containers
        .iter()
        .position(Container::is_first)
        .unwrap_or(containers.len())
}

/// Whether a block begins an item of a list that the block before is in.
pub(super) fn follows_in_list(containers: &[Container], before: &[Container]) -> bool {
    let level = first(containers);
    containers
        .get(level)
        .zip(before.get(level))
        .is_some_and(|(container, before)| container.continues_list(before))
}

/// The line of an empty block.
fn bare_lead(lead: &str) -> String {
    let lead = lead.trim_end();
    let is_divider = lead.chars().last().is_some_and(|bullet| {
        let others = |c: char| c != bullet && c != ' ' && c != '\t';
        let bullets = lead.rsplit(others).next().unwrap_or_default();
        matches!(bullet, '-' | '*') && bullets.matches(bullet).count() > 2
    });
    if is_divider {
        return lead[..lead.len() - 1].to_owned() + "+";
    }
    lead.to_owned()
}

fn indent_lines(text: &str, indent: &str) -> String {
    let mut lines = text.split('\n');
    let mut indented = lines.next().unwrap_or_default().to_owned();
    for line in lines {
        indented.push('\n');
        if line.is_empty() {
            indented.push_str(indent.trim_end());
        } else {
            indented.push_str(indent);
            indented.push_str(line);
        }
    }
    indented
}

/// What each container puts before a block's later lines, given what stands
/// before its first and the same for the block before it.
pub(super) fn indents(lead: &str, containers: &[Container], open: &[String]) -> Vec<String> {
    let mut cursor = Cursor::new(lead);
    let mut found = Vec::with_capacity(containers.len());
    for (level, container) in containers.iter().enumerate() {
        cursor.skip_empty_lines(containers, &found);
        let indent = if container.is_first() {
            cursor.open(container)
        } else {
            let indent = open.get(level).cloned().unwrap_or_else(|| "  ".to_owned());
            cursor.pass(container, &indent);
            indent
        };
        found.push(indent);
    }
    found
}

/// Reads the markers in front of a block.
#[derive(Clone)]
struct Cursor<'a> {
    rest: &'a str,
    column: usize,
    /// Columns left of a tab that belongs to two containers.
    pending: usize,
}

impl<'a> Cursor<'a> {
    fn new(lead: &'a str) -> Self {
        Self {
            rest: lead,
            column: 0,
            pending: 0,
        }
    }

    fn is_at_space(&self) -> bool {
        self.pending > 0 || self.rest.starts_with([' ', '\t'])
    }

    fn skip(&mut self, text: usize) {
        self.column += text;
        self.rest = &self.rest[text..];
    }

    /// Returns how many columns of space it passed.
    fn skip_space(&mut self, most: usize) -> usize {
        let start = self.column;
        while self.column - start < most && self.is_at_space() {
            if self.pending == 0 {
                self.pending = match self.rest.as_bytes()[0] {
                    b'\t' => 4 - self.column % 4,
                    _ => 1,
                };
                self.rest = &self.rest[1..];
            }
            self.pending -= 1;
            self.column += 1;
        }
        self.column - start
    }

    /// Goes past a container that continues, if it is there.
    fn pass(&mut self, container: &Container, indent: &str) -> bool {
        if matches!(container, Container::Quote { .. }) {
            self.open_quote()
        } else {
            self.skip_space(indent.len()) >= indent.len()
        }
    }

    fn open_quote(&mut self) -> bool {
        self.skip_space(usize::MAX);
        let found = self.rest.starts_with('>');
        if found {
            self.skip(1);
            self.skip_space(1);
        }
        found
    }

    fn open(&mut self, container: &Container) -> String {
        match container {
            Container::Quote { .. } => {
                self.open_quote();
                "> ".to_owned()
            }
            Container::Footnote { .. } => {
                let end = self.rest.find("]:").map_or(self.rest.len(), |end| end + 2);
                self.skip(end);
                self.skip_space(usize::MAX);
                " ".repeat(4)
            }
            Container::Item { .. } => {
                let before = self.skip_space(usize::MAX);
                let digits = self.rest.len()
                    - self
                        .rest
                        .trim_start_matches(|c: char| c.is_ascii_digit())
                        .len();
                let marker = (digits + 1).min(self.rest.len());
                self.skip(marker);
                let mut content = self.clone();
                let after = content.skip_space(usize::MAX);
                // Five or more are one, and then indented code.
                let after = if (1..=4).contains(&after) && !content.rest.starts_with(['\r', '\n']) {
                    after
                } else {
                    1
                };
                self.skip_space(after);
                " ".repeat(before + marker + after)
            }
        }
    }

    /// An item may begin on the line after its marker.
    fn skip_empty_lines(&mut self, containers: &[Container], indents: &[String]) {
        while let Some(line) = self
            .rest
            .trim_start_matches([' ', '\t'])
            .strip_prefix("\r\n")
            .or_else(|| {
                self.rest
                    .trim_start_matches([' ', '\t'])
                    .strip_prefix(['\r', '\n'])
            })
        {
            self.rest = line;
            self.column = 0;
            self.pending = 0;
            for (container, indent) in containers.iter().zip(indents) {
                self.pass(container, indent);
            }
        }
    }
}

/// Whether `theirs`, read from a file, shows the block at `index` of `ours`.
fn shows(ours: &[Shown], index: usize, theirs: &Shown) -> bool {
    let one = &ours[index];
    same_containers(one, theirs, before(ours, index)) && same_content(&one.content, &theirs.content)
}

fn same_containers(ours: &Shown, theirs: &Shown, before: Option<&Shown>) -> bool {
    let continues =
        before.is_some_and(|before| follows_in_list(&ours.containers, &before.containers));
    let level = ours.first();
    ours.containers.len() == theirs.containers.len()
        && ours
            .containers
            .iter()
            .zip(theirs.containers.iter())
            .enumerate()
            .all(|(index, (ours, theirs))| match (ours, theirs) {
                (
                    Container::Item {
                        marker,
                        checked,
                        first,
                    },
                    Container::Item {
                        marker: other,
                        checked: other_checked,
                        first: other_first,
                    },
                ) => {
                    let numbered = !first || (continues && index == level);
                    let same_marker = match (marker, other) {
                        (Marker::Bullet(_), Marker::Bullet(_)) => true,
                        (
                            Marker::Number { value, delimiter },
                            Marker::Number {
                                value: other,
                                delimiter: other_delimiter,
                            },
                        ) => delimiter == other_delimiter && (numbered || value == other),
                        _ => false,
                    };
                    same_marker && (!first || checked == other_checked) && first == other_first
                }
                _ => ours == theirs,
            })
}

fn same_content(ours: &Content, theirs: &Content) -> bool {
    match (ours, theirs) {
        (Content::Paragraph(ours), Content::Paragraph(theirs)) => {
            Cells::new(ours, false).shown_by(&Cells::new(theirs, false))
        }
        (
            Content::Heading { level, text },
            Content::Heading {
                level: other,
                text: theirs,
            },
        ) => {
            // Only the first two levels can span lines.
            let single = *level > 2;
            level == other && Cells::new(text, single).shown_by(&Cells::new(theirs, single))
        }
        (Content::Table(ours), Content::Table(theirs)) => {
            let empty = Text::default();
            ours.alignments == theirs.alignments
                && ours.rows.len() == theirs.rows.len()
                && ours.rows.iter().zip(&theirs.rows).all(|(ours, theirs)| {
                    (0..ours.cells.len().max(theirs.cells.len())).all(|column| {
                        let ours = ours.cells.get(column).unwrap_or(&empty);
                        let theirs = theirs.cells.get(column).unwrap_or(&empty);
                        Cells::new(ours, true).shown_by(&Cells::new(theirs, true))
                    })
                })
        }
        _ => ours == theirs,
    }
}

//! Blocks to Markdown.

mod inline;

use std::{borrow::Cow, collections::HashSet};

use self::inline::{Cells, Inline, Place, escape_all};
use super::{
    Alignment, Block, BlockId, Container, Content, Marker, NoteDocument, Shape, Table, Text,
    read::{Parsed, unix},
    take_over,
};

impl NoteDocument {
    /// Blocks that were not edited keep their bytes. After an edit, the result
    /// is read back: the parser sometimes sees a block differently because of
    /// something earlier in the file, and then that block is spelled out more
    /// carefully.
    pub fn write(&self) -> String {
        let mut careful = HashSet::new();
        let mut written = self.compose(&careful);
        // Reading numbers the blocks from zero without leaving any out.
        let is_edited = self.next_id != self.blocks.len() as u64
            || self.blocks.iter().any(|block| block.original().is_none());
        if !is_edited {
            return written;
        }
        let shown = self.shown();
        while let Some(index) = first_difference(&shown, &Self::read(&written).shown()) {
            let around = [Some(index), Some(index + 1), index.checked_sub(1)];
            let Some(next) = around
                .into_iter()
                .flatten()
                .filter_map(|index| Some(shown.get(index)?.block.id))
                .find(|id| !careful.contains(id))
            else {
                break;
            };
            careful.insert(next);
            written = self.compose(&careful);
        }
        written
    }

    pub(super) fn compose(&self, careful: &HashSet<BlockId>) -> String {
        let shown = self.shown();
        let inline = Inline::new(&shown);
        let mut written = self.head.clone();
        let mut indents = Vec::new();
        let mut rewritten = false;
        for (index, block) in shown.iter().enumerate() {
            let is_careful = careful.contains(&block.block.id);
            let in_place = block.in_place(before(&shown, index));
            self.end_line(&mut written);
            let gap = self.gap(&shown, index, &indents, is_careful);
            written.push_str(&gap);
            let next_in_place = shown
                .get(index + 1)
                .is_none_or(|next| next.in_place(Some(block)));
            // An item that was empty takes in indented lines after a blank one
            // once it has text.
            let aligned = in_place
                && before(&shown, index).is_none_or(|before| {
                    before.keeps_shape() || before.block.origin_shape() != Some(Shape::Empty)
                });
            let lines = block
                .kept_lines(&indents, aligned)
                .filter(|_| next_in_place || !block.block.style.unclosed)
                .filter(|_| !is_careful);
            rewritten = lines.is_none();
            if let (Some(lines), Some(origin)) = (lines, &block.block.origin) {
                written.push_str(lines);
                indents = self::indents(&origin.lead, &block.containers, &indents);
                continue;
            }
            let lead = block.lead(&indents, aligned);
            indents = self::indents(&lead, &block.containers, &indents);
            let content = block.content(&inline, &indents.concat(), !gap.is_empty(), is_careful);
            let mut lines = if content.is_empty() {
                bare_lead(&lead)
            } else if lead.is_empty() || lead.ends_with([' ', '\t']) {
                lead + &content
            } else {
                lead + " " + &content
            };
            lines.push('\n');
            written.push_str(&lines.replace('\n', self.ending));
        }
        if rewritten && self.ends_open && self.tail.is_empty() {
            written.truncate(written.len() - self.ending.len());
        }
        written.push_str(&self.tail);
        written
    }

    /// Whether both show the same thing. Markdown can spell one document in
    /// several ways: bullets, emphasis characters and item numbers after a
    /// list's first are ignored, and so is what writing cannot keep.
    pub fn same_content(&self, other: &Self) -> bool {
        let (ours, theirs) = (self.shown(), other.shown());
        first_difference(&ours, &theirs).is_none()
    }

    /// The blocks a file can hold. Empty paragraphs are left out, unless they
    /// are all there is of an item or quote.
    fn shown(&self) -> Vec<Shown<'_>> {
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
            if block.shape() == Shape::Empty {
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
            shown.push(Shown { block, containers });
        }
        shown
    }

    fn end_line(&self, written: &mut String) {
        if !matches!(written.as_str(), "" | "\u{feff}") && !written.ends_with(['\r', '\n']) {
            written.push_str(self.ending);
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
        Cow::Owned(line.trim_end().to_owned() + self.ending)
    }
}

/// A block as it goes into the file.
struct Shown<'a> {
    block: &'a Block,
    containers: Cow<'a, [Container]>,
}

fn before<'a, 'b>(shown: &'a [Shown<'b>], index: usize) -> Option<&'a Shown<'b>> {
    shown.get(index.checked_sub(1)?)
}

impl Shown<'_> {
    /// How many containers continue from the block before.
    fn first(&self) -> usize {
        first(&self.containers)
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
        // Spaces in front could put it into the item before it.
        (aligned || !cursor.rest.starts_with([' ', '\t'])).then_some(&origin.lead)
    }

    fn kept_lines(&self, indents: &[String], aligned: bool) -> Option<&str> {
        let lines = self.block.original()?;
        self.kept_lead(indents, aligned, aligned)?;
        let indented_code = self.block.shape() == Shape::Code
            && self.block.style.fence.is_none()
            && self.first() == self.containers.len();
        (aligned || !indented_code).then_some(lines)
    }

    fn lead(&self, indents: &[String], aligned: bool) -> String {
        let shape = self.block.shape();
        let was_indented_code = self.block.style.fence.is_none();
        // A checkbox needs a paragraph beside it.
        let box_alone = !matches!(shape, Shape::Paragraph | Shape::Empty)
            && matches!(
                self.containers.last(),
                Some(Container::Item {
                    checked: Some(_),
                    first: true,
                    ..
                })
            );
        if let Some(lead) = self.kept_lead(indents, aligned, false)
            && !was_indented_code
            && !box_alone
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
        if box_alone {
            let indent = self::indents(&lead, &self.containers, indents).concat();
            lead = format!("{}\n{indent}", lead.trim_end());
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
        match &self.block.content {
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
    let bullets = lead.rsplit(['>', '\n']).next().unwrap_or_default();
    for bullet in ['-', '*'] {
        let is_divider = bullets.chars().all(|c| c == bullet || c.is_whitespace())
            && bullets.matches(bullet).count() > 2;
        if is_divider {
            return lead[..lead.len() - 1].to_owned() + "+";
        }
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
}

impl<'a> Cursor<'a> {
    fn new(lead: &'a str) -> Self {
        Self {
            rest: lead,
            column: 0,
        }
    }

    fn skip(&mut self, text: usize) {
        self.column += text;
        self.rest = &self.rest[text..];
    }

    /// Returns how many columns of space it passed.
    fn skip_space(&mut self, most: usize) -> usize {
        let start = self.column;
        while self.column - start < most {
            match self.rest.as_bytes().first() {
                Some(b' ') => self.column += 1,
                Some(b'\t') => self.column += 4 - self.column % 4,
                _ => break,
            }
            self.rest = &self.rest[1..];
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
            for (container, indent) in containers.iter().zip(indents) {
                self.pass(container, indent);
            }
        }
    }
}

/// Where two notes stop showing the same.
fn first_difference(ours: &[Shown], theirs: &[Shown]) -> Option<usize> {
    let same = ours
        .iter()
        .zip(theirs)
        .enumerate()
        .take_while(|(index, (one, other))| {
            same_containers(one, other, before(ours, *index))
                && same_content(&one.block.content, &other.block.content)
        })
        .count();
    (same < ours.len().max(theirs.len())).then_some(same)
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
                    same_marker && checked == other_checked && first == other_first
                }
                _ => ours == theirs,
            })
}

fn same_content(ours: &Content, theirs: &Content) -> bool {
    match (ours, theirs) {
        (Content::Paragraph(ours), Content::Paragraph(theirs)) => {
            Cells::new(ours, false) == Cells::new(theirs, false)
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
            level == other && Cells::new(text, single) == Cells::new(theirs, single)
        }
        (Content::Table(ours), Content::Table(theirs)) => {
            let empty = Text::default();
            ours.alignments == theirs.alignments
                && ours.rows.len() == theirs.rows.len()
                && ours.rows.iter().zip(&theirs.rows).all(|(ours, theirs)| {
                    (0..ours.cells.len().max(theirs.cells.len())).all(|column| {
                        let ours = ours.cells.get(column).unwrap_or(&empty);
                        let theirs = theirs.cells.get(column).unwrap_or(&empty);
                        Cells::new(ours, true) == Cells::new(theirs, true)
                    })
                })
        }
        _ => ours == theirs,
    }
}

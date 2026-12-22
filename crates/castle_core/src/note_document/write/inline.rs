//! Text and its formatting to Markdown.
//!
//! What is written is read back. Characters that turned into formatting are
//! escaped, one construct at a time, until the text comes back unchanged.

use std::{collections::HashSet, ops::Range, sync::LazyLock};

use markdown::mdast::Node;
use regex::Regex;

use super::Shown;
use crate::note_document::{
    ATOM, Atom, Container, Content, MarkKind, Marker, Style, Text,
    read::{Parsed, span},
};

static ENTITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^&(#[0-9]{1,7}|#[xX][0-9a-fA-F]{1,6}|[A-Za-z0-9]+);").unwrap());

/// Where text is written, which decides what it could turn into.
pub(super) enum Place<'a> {
    /// The item is given when the paragraph begins it.
    Paragraph(Option<&'a Container>),
    Heading(u8),
    Underlined(u8),
    Cell,
}

impl Place<'_> {
    fn is_single_line(&self) -> bool {
        matches!(self, Self::Heading(_) | Self::Cell)
    }
}

pub(super) struct Inline {
    /// The note's link and footnote definitions, which decide what text in
    /// brackets means.
    definitions: String,
    /// How many blocks they read as.
    known: usize,
}

impl Inline {
    pub(super) fn new(shown: &[Shown]) -> Self {
        let mut definitions = String::new();
        // Only text that is written again is read back.
        if shown.iter().any(|block| block.block.original().is_none()) {
            for block in shown {
                for container in &block.containers[block.first()..] {
                    if let Container::Footnote { label, .. } = container {
                        definitions.push_str(&format!("[^{label}]: x\n\n"));
                    }
                }
                if let Content::Raw { text, hidden: true } = &block.block.content {
                    definitions.push_str(&format!("{text}\n\n"));
                }
            }
        }
        let known = Parsed::parse(&definitions)
            .and_then(|parsed| parsed.pieces())
            .map_or(0, |pieces| pieces.len());
        Self { definitions, known }
    }

    pub(super) fn heading(
        &self,
        level: u8,
        text: &Text,
        style: &Style,
        indent: &str,
        is_careful: bool,
    ) -> String {
        let cells = Cells::new(text, false);
        let has_lines = cells.cells.iter().any(|cell| cell.character == '\n');
        if level <= 2 && !cells.cells.is_empty() && (style.underlined || has_lines) {
            let place = Place::Underlined(level);
            if let Some(plan) = self.plan(&cells, style, &place, is_careful) {
                let written = cells.emit(&plan, style, &place, "", indent).text;
                let line = if level == 1 { "=" } else { "-" };
                let width = text.text.lines().map(|line| line.chars().count()).max();
                let line = line.repeat(width.unwrap_or_default().max(3));
                return format!("{written}\n{indent}{line}");
            }
        }
        let marker = "#".repeat(level.into());
        let written = self.write(text, style, &Place::Heading(level), indent, is_careful);
        format!("{marker} {written}").trim_end().to_owned()
    }

    /// Later lines start with `indent`. A careful spelling escapes whatever
    /// could begin another block, even where it should not.
    pub(super) fn write(
        &self,
        text: &Text,
        style: &Style,
        place: &Place,
        indent: &str,
        is_careful: bool,
    ) -> String {
        let cells = Cells::new(text, place.is_single_line());
        if cells.cells.is_empty() {
            return String::new();
        }
        let plan = self.plan(&cells, style, place, is_careful);
        let plan = plan.unwrap_or_else(|| {
            let mut plan = Plan::new(style);
            plan.strict = true;
            plan.coded = cells.symbols().collect();
            plan
        });
        cells.emit(&plan, style, place, "", indent).text
    }

    /// The simplest way to write the text that reads back the same.
    fn plan(&self, cells: &Cells, style: &Style, place: &Place, is_careful: bool) -> Option<Plan> {
        plans(cells, style)
            .skip(usize::from(is_careful))
            .find_map(|mut plan| {
                if is_careful {
                    plan.escaped.extend(cells.line_openers());
                }
                self.settle(cells, plan, style, place)
            })
    }

    fn settle(&self, cells: &Cells, mut plan: Plan, style: &Style, place: &Place) -> Option<Plan> {
        let lead = place.lead();
        let indent = " ".repeat(match place {
            Place::Paragraph(Some(Container::Item { marker, .. })) => marker_len(marker) + 1,
            _ => 0,
        });
        let fixed = plan.coded.clone();
        // Each round escapes at least one more character.
        for _ in 0..=cells.cells.len() {
            plan.coded.clone_from(&fixed);
            let mut written = cells.emit(&plan, style, place, &lead, &indent);
            while plan.split_words {
                // Writing one letter by its number can block the next mark.
                let blocked = written.blocked_edges();
                if blocked.is_empty() {
                    break;
                }
                plan.coded.extend(blocked);
                written = cells.emit(&plan, style, place, &lead, &indent);
            }
            let source = format!(
                "{}{}\n\n{}",
                written.text,
                place.suffix(&indent),
                self.definitions
            );
            let parsed = Parsed::parse(&source)?;
            if self.reads_as(&parsed, cells, place) {
                return Some(plan);
            }
            let found = Unwanted {
                source: &source,
                literal: &written.literal,
                plan: &plan,
                place,
            }
            .find(&parsed, lead.len());
            if found.is_empty() {
                return None;
            }
            plan.escaped.extend(found);
        }
        None
    }

    fn reads_as(&self, parsed: &Parsed, cells: &Cells, place: &Place) -> bool {
        let Some(pieces) = parsed.pieces() else {
            return false;
        };
        let Some(piece) = pieces.first().filter(|_| pieces.len() == self.known + 1) else {
            return false;
        };
        let item = match (place, &piece.containers[..]) {
            (Place::Paragraph(Some(Container::Item { checked, .. })), containers) => {
                matches!(containers, [Container::Item { checked: read, .. }] if read == checked)
            }
            (_, containers) => containers.is_empty(),
        };
        let text = match (place, &piece.content) {
            (Place::Paragraph(_), Content::Paragraph(text)) => text,
            (
                Place::Heading(level) | Place::Underlined(level),
                Content::Heading { level: read, text },
            ) if level == read => text,
            (Place::Cell, Content::Table(table)) => match &table.rows[..] {
                [row] if row.cells.len() == 1 => &row.cells[0],
                _ => return false,
            },
            _ => return false,
        };
        item && Cells::new(text, place.is_single_line()) == *cells
    }
}

impl Place<'_> {
    /// Enough of what stands before the text to read it back.
    fn lead(&self) -> String {
        match self {
            Self::Paragraph(Some(Container::Item {
                marker, checked, ..
            })) => {
                let marker = match marker {
                    Marker::Bullet(bullet) => bullet.to_string(),
                    Marker::Number { value, delimiter } => format!("{value}{delimiter}"),
                };
                let checked = match checked {
                    Some(true) => "[x] ",
                    Some(false) => "[ ] ",
                    None => "",
                };
                format!("{marker} {checked}")
            }
            Self::Heading(level) => "#".repeat((*level).into()) + " ",
            Self::Cell => "| ".to_owned(),
            Self::Paragraph(_) | Self::Underlined(_) => String::new(),
        }
    }

    fn suffix(&self, indent: &str) -> String {
        match self {
            Self::Underlined(1) => format!("\n{indent}==="),
            Self::Underlined(_) => format!("\n{indent}---"),
            Self::Cell => " |\n| --- |".to_owned(),
            Self::Paragraph(_) | Self::Heading(_) => String::new(),
        }
    }
}

fn marker_len(marker: &Marker) -> usize {
    match marker {
        Marker::Bullet(_) => 1,
        Marker::Number { value, .. } => value.to_string().len() + 1,
    }
}

/// Decisions on how to spell a text.
#[derive(Clone)]
struct Plan {
    italic: char,
    bold: char,
    /// Links that show their own address are written without brackets.
    bare: bool,
    /// Escape everything in addresses, titles and descriptions of images.
    strict: bool,
    /// Write letters that touch a mark as `&#97;` where Markdown would
    /// otherwise not see the mark.
    split_words: bool,
    /// Characters to write after a backslash, or by their number.
    escaped: HashSet<usize>,
    coded: HashSet<usize>,
}

impl Plan {
    fn new(style: &Style) -> Self {
        Self {
            italic: style.italic,
            bold: style.bold,
            bare: true,
            strict: false,
            split_words: false,
            escaped: HashSet::new(),
            coded: HashSet::new(),
        }
    }
}

/// Ways to write a text, simplest first.
fn plans<'a>(cells: &'a Cells, style: &'a Style) -> impl Iterator<Item = Plan> + 'a {
    let has = |mark: u8| cells.cells.iter().any(|cell| cell.marks & mark != 0);
    let (italic, bold, strike) = (has(ITALIC), has(BOLD), has(STRIKE));
    let flips = [(false, false), (true, false), (false, true), (true, true)]
        .into_iter()
        .filter(move |(i, b)| (italic || !i) && (bold || !b));
    let splits = [false, true]
        .into_iter()
        .filter(move |split| italic || bold || strike || !split);
    let other = |character: char| if character == '*' { '_' } else { '*' };
    let spelled = move |base: Plan, split: bool, (i, b): (bool, bool)| Plan {
        italic: if i { other(style.italic) } else { style.italic },
        bold: if b { other(style.bold) } else { style.bold },
        split_words: split,
        ..base
    };
    let careful = Plan {
        escaped: cells.risky().collect(),
        ..Plan::new(style)
    };
    let strict = Plan {
        bare: false,
        strict: true,
        ..careful.clone()
    };
    let escaped = Plan {
        escaped: cells.symbols().collect(),
        ..strict.clone()
    };
    let coded = Plan {
        escaped: HashSet::new(),
        coded: cells.symbols().collect(),
        ..strict.clone()
    };
    std::iter::once(Plan::new(style)).chain([careful, strict, escaped, coded].into_iter().flat_map(
        move |base| {
            let flips = flips.clone();
            splits.clone().flat_map(move |split| {
                let base = base.clone();
                flips
                    .clone()
                    .map(move |flip| spelled(base.clone(), split, flip))
            })
        },
    ))
}

const BOLD: u8 = 1;
const ITALIC: u8 = 2;
const STRIKE: u8 = 4;
const CODE: u8 = 8;
const HARD_BREAK: u8 = 16;

/// A character with its formatting. `link` points into [`Cells::links`].
#[derive(Clone, Copy, PartialEq, Eq)]
struct Cell {
    character: char,
    marks: u8,
    link: Option<usize>,
}

impl Cell {
    fn is_blank(&self) -> bool {
        matches!(self.character, ' ' | '\t') && self.marks & CODE == 0
    }

    /// Space that formatting must not start or end with.
    fn is_soft(&self) -> bool {
        self.character.is_whitespace() && self.marks & CODE == 0
    }

    fn style(&self) -> (u8, Option<usize>) {
        (self.marks & !HARD_BREAK, self.link)
    }
}

/// A text reduced to what a file can hold: no spaces at the edges of lines,
/// and no formatting on spaces at its own edges.
pub(super) struct Cells<'a> {
    cells: Vec<Cell>,
    links: Vec<(&'a str, Option<&'a str>)>,
    atoms: &'a [Atom],
}

impl PartialEq for Cells<'_> {
    fn eq(&self, other: &Self) -> bool {
        let link = |cells: &Self, cell: &Cell| cell.link.map(|link| cells.links[link]);
        self.atoms == other.atoms
            && self.cells.len() == other.cells.len()
            && self.cells.iter().zip(&other.cells).all(|(ours, theirs)| {
                // Where marks overlap, a space between their parts may lose
                // formatting that nobody would see on it.
                let seen = if ours.is_soft() { HARD_BREAK } else { u8::MAX };
                ours.character == theirs.character
                    && ours.marks & seen == theirs.marks & seen
                    && link(self, ours) == link(other, theirs)
            })
    }
}

impl<'a> Cells<'a> {
    pub(super) fn new(text: &'a Text, single_line: bool) -> Self {
        let offsets = text
            .text
            .char_indices()
            .map(|(at, _)| at)
            .collect::<Vec<_>>();
        let mut cells = text
            .text
            .chars()
            .map(|character| Cell {
                character: match character {
                    '\r' => ' ',
                    '\n' if single_line => ' ',
                    character => character,
                },
                marks: 0,
                link: None,
            })
            .collect::<Vec<_>>();
        let mut links: Vec<(&str, Option<&str>)> = Vec::new();
        for mark in &text.marks {
            let start = offsets.partition_point(|at| *at < mark.range.start);
            let end = offsets.partition_point(|at| *at < mark.range.end);
            let bit = match &mark.kind {
                MarkKind::Link { address, title } => {
                    let link = (address.as_str(), title.as_deref());
                    let known = links.iter().position(|known| *known == link);
                    let index = known.unwrap_or_else(|| {
                        links.push(link);
                        links.len() - 1
                    });
                    for cell in &mut cells[start..end] {
                        cell.link.get_or_insert(index);
                    }
                    continue;
                }
                MarkKind::Bold => BOLD,
                MarkKind::Italic => ITALIC,
                MarkKind::Strike => STRIKE,
                MarkKind::Code => CODE,
                MarkKind::HardBreak => HARD_BREAK,
            };
            for cell in &mut cells[start..end] {
                let fits = match bit {
                    CODE => !matches!(cell.character, '\n' | ATOM),
                    HARD_BREAK => cell.character == '\n',
                    _ => true,
                };
                if fits {
                    cell.marks |= bit;
                }
            }
        }
        let mut cells = Self {
            cells: trim(cells),
            links,
            atoms: &text.atoms,
        };
        cells.tidy();
        cells
    }

    fn tidy(&mut self) {
        let cells = &mut self.cells;
        for index in 0..cells.len() {
            // Only hard breaks can leave a line empty.
            let line_end = |at: Option<usize>| {
                at.and_then(|at| cells.get(at))
                    .is_some_and(|cell| cell.character == '\n')
            };
            if line_end(Some(index))
                && (line_end(index.checked_sub(1)) || line_end(Some(index + 1)))
            {
                cells[index].marks |= HARD_BREAK;
            }
        }
        let mut start = 0;
        while start < cells.len() {
            if !cells[start].is_soft() {
                start += 1;
                continue;
            }
            let end = cells[start..]
                .iter()
                .position(|cell| !cell.is_soft())
                .map_or(cells.len(), |length| start + length);
            let around = start
                .checked_sub(1)
                .and_then(|before| Some((cells[before], *cells.get(end)?)));
            let (mut marks, mut link) = around.map_or((0, None), |(before, after)| {
                let link = before.link.filter(|_| before.link == after.link);
                (before.marks & after.marks & !(CODE | HARD_BREAK), link)
            });
            for cell in &cells[start..end] {
                marks &= cell.marks;
                link = link.filter(|_| link == cell.link);
            }
            for cell in &mut cells[start..end] {
                cell.marks = cell.marks & HARD_BREAK | marks;
                cell.link = link;
            }
            start = end;
        }
    }

    /// Literal characters that could mean something in Markdown.
    fn symbols(&self) -> impl Iterator<Item = usize> {
        self.cells.iter().enumerate().filter_map(|(index, cell)| {
            (cell.character.is_ascii_punctuation() && cell.marks & CODE == 0).then_some(index)
        })
    }

    /// Characters that change their meaning without leaving a trace of where.
    fn risky(&self) -> impl Iterator<Item = usize> {
        self.symbols().filter(|index| {
            let index = *index;
            let cell = &self.cells[index];
            let next = self.cells.get(index + 1);
            let at_edge = next.is_none_or(|next| next.style() != cell.style())
                || index
                    .checked_sub(1)
                    .is_none_or(|before| self.cells[before].style() != cell.style());
            let before_link =
                next.is_some_and(|next| next.character == ATOM || next.link != cell.link);
            match cell.character {
                '\\' => {
                    at_edge
                        || next.is_none_or(|next| {
                            next.character.is_ascii_punctuation()
                                || matches!(next.character, '\n' | ATOM)
                        })
                }
                '&' => {
                    let end = self.cells.len().min(index + 40);
                    let rest = self.cells[index..end]
                        .iter()
                        .map(|cell| cell.character)
                        .collect::<String>();
                    ENTITY.is_match(&rest)
                }
                '`' => true,
                '*' | '_' | '~' => at_edge,
                '!' | '[' => before_link || (cell.character == '[' && cell.link.is_some()),
                ']' => cell.link.is_some(),
                '#' => index + 1 == self.cells.len(),
                _ => false,
            }
        })
    }

    /// Characters at the start of a line that could begin a block.
    fn line_openers(&self) -> impl Iterator<Item = usize> {
        (0..self.cells.len()).filter_map(|start| {
            let starts_line = start == 0 || self.cells[start - 1].character == '\n';
            let digits = self.cells[start..]
                .iter()
                .take_while(|cell| cell.character.is_ascii_digit())
                .count();
            let opener = start + digits;
            let cell = self.cells.get(opener).filter(|_| starts_line)?;
            let openers = if digits > 0 { ".)" } else { "-+*#>|=`~:<[_" };
            (openers.contains(cell.character) && cell.marks & CODE == 0).then_some(opener)
        })
    }

    fn emit(&self, plan: &Plan, style: &Style, place: &Place, lead: &str, indent: &str) -> Written {
        let mut writer = Writer {
            cells: self,
            plan,
            style,
            in_cell: matches!(place, Place::Cell),
            indent,
            written: Written {
                text: lead.to_owned(),
                ..Written::default()
            },
            open: Vec::new(),
            atoms: self.atoms.iter(),
        };
        writer.write();
        writer.written
    }

    /// The end of the run of cells around `index` that `has` accepts, and its
    /// start.
    fn run(&self, index: usize, has: impl Fn(&Cell) -> bool) -> Range<usize> {
        let start = self.cells[..index]
            .iter()
            .rposition(|cell| !has(cell))
            .map_or(0, |before| before + 1);
        let end = self.cells[index..]
            .iter()
            .position(|cell| !has(cell))
            .map_or(self.cells.len(), |length| index + length);
        start..end
    }

    /// The link that starts at `index`, if its text is its own address.
    fn bare_link(&self, index: usize) -> Option<Range<usize>> {
        let link = self.cells[index].link?;
        let run = self.run(index, |cell| cell.link == Some(link));
        let cells = &self.cells[run.clone()];
        let (address, title) = self.links[link];
        let uniform = cells
            .iter()
            .all(|cell| cell.marks == cells[0].marks && cell.marks & CODE == 0);
        let text = cells.iter().map(|cell| cell.character).collect::<String>();
        let shows_address = address == text
            || address.strip_prefix("http://") == Some(&text)
            || address.strip_prefix("mailto:") == Some(&text);
        (title.is_none() && uniform && shows_address).then_some(run)
    }
}

fn trim(cells: Vec<Cell>) -> Vec<Cell> {
    let mut kept: Vec<Cell> = Vec::with_capacity(cells.len());
    for cell in cells {
        let starts_line = kept.last().is_none_or(|last| last.character == '\n');
        if starts_line && cell.is_blank() {
            continue;
        }
        if cell.character == '\n' {
            while kept.last().is_some_and(Cell::is_blank) {
                kept.pop();
            }
            if kept.is_empty() {
                continue;
            }
        }
        kept.push(cell);
    }
    while kept
        .last()
        .is_some_and(|last| last.is_blank() || last.character == '\n')
    {
        kept.pop();
    }
    kept
}

#[derive(Default)]
struct Written {
    text: String,
    /// Where characters of the text itself stand, and which ones.
    literal: Vec<(usize, usize)>,
    /// Emphasis and strikethrough delimiters, and whether they open.
    delimiters: Vec<(Range<usize>, bool)>,
}

impl Written {
    /// Letters that keep a delimiter beside them from working.
    fn blocked_edges(&self) -> Vec<usize> {
        let literal = |at: usize| {
            let found = self.literal.binary_search_by_key(&at, |(at, _)| *at).ok()?;
            Some(self.literal[found].1)
        };
        let is_letter =
            |character: char| !character.is_whitespace() && !character.is_ascii_punctuation();
        self.delimiters
            .iter()
            .filter_map(|(range, opens)| {
                let delimiter = self.text[range.start..].chars().next()?;
                let start = self.text[..range.start]
                    .trim_end_matches(delimiter)
                    .chars()
                    .next_back()
                    .map(|before| {
                        let end = self.text[..range.start].trim_end_matches(delimiter).len();
                        (end - before.len_utf8(), before)
                    });
                let rest = self.text[range.end..].trim_start_matches(delimiter);
                let end = rest
                    .chars()
                    .next()
                    .map(|after| (self.text.len() - rest.len(), after));
                let (outside, inside) = if *opens { (start, end) } else { (end, start) };
                let (at, outside) = outside?;
                let blocked = is_letter(outside)
                    && (delimiter == '_'
                        || inside.is_none_or(|(_, inside)| !inside.is_alphanumeric()));
                blocked.then(|| literal(at)).flatten()
            })
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    Link(usize),
    Mark(u8),
}

struct Writer<'a> {
    cells: &'a Cells<'a>,
    plan: &'a Plan,
    style: &'a Style,
    in_cell: bool,
    indent: &'a str,
    written: Written,
    open: Vec<Open>,
    atoms: std::slice::Iter<'a, Atom>,
}

impl Writer<'_> {
    fn write(&mut self) {
        let cells = &self.cells.cells;
        let mut index = 0;
        while let Some(cell) = cells.get(index) {
            let bare = self
                .plan
                .bare
                .then(|| self.cells.bare_link(index))
                .flatten();
            let changes = |before: &Cell| {
                before.style() != cell.style() || before.is_soft() != cell.is_soft()
            };
            if index == 0 || changes(&cells[index - 1]) {
                self.switch(self.wanted(index, bare.is_some()));
            }
            if let Some(link) = bare {
                for cell in &cells[link.clone()] {
                    self.push(cell.character);
                }
                index = link.end;
            } else if cell.marks & CODE != 0 {
                let end = cells[index..]
                    .iter()
                    .position(|next| next.style() != cell.style())
                    .map_or(cells.len(), |length| index + length);
                self.code(&cells[index..end]);
                index = end;
            } else {
                self.character(index, cell);
                index += 1;
            }
        }
        self.switch(Vec::new());
    }

    /// The marks around a cell, outermost first. Links stay whole, and longer
    /// marks go around shorter ones.
    fn wanted(&self, index: usize, bare: bool) -> Vec<Open> {
        let cells = &self.cells.cells;
        let cell = &cells[index];
        if cell.is_soft() {
            // Delimiters do not work beside a space, so none go there.
            let run = self.cells.run(index, Cell::is_soft);
            if run.start == 0 || run.end == cells.len() {
                return Vec::new();
            }
            return self
                .wanted(run.start - 1, false)
                .into_iter()
                .zip(self.wanted(run.end, false))
                .take_while(|(before, after)| {
                    before == after
                        && match before {
                            Open::Link(link) => cell.link == Some(*link),
                            Open::Mark(mark) => cell.marks & mark != 0,
                        }
                })
                .map(|(before, _)| before)
                .collect();
        }
        let mut marks = [BOLD, ITALIC, STRIKE]
            .into_iter()
            .filter(|mark| cell.marks & mark != 0)
            .map(|mark| {
                let run = self.cells.run(index, |cell| cell.marks & mark != 0);
                (std::cmp::Reverse(run.end), run.start, mark)
            })
            .collect::<Vec<_>>();
        marks.sort_unstable();
        cell.link
            .filter(|_| !bare)
            .map(Open::Link)
            .into_iter()
            .chain(marks.into_iter().map(|(_, _, mark)| Open::Mark(mark)))
            .collect()
    }

    fn switch(&mut self, wanted: Vec<Open>) {
        let kept = self
            .open
            .iter()
            .zip(&wanted)
            .take_while(|(open, wanted)| open == wanted)
            .count();
        while self.open.len() > kept {
            match self.open.pop() {
                Some(Open::Link(link)) => {
                    let (address, title) = self.cells.links[link];
                    self.target(address, title);
                }
                Some(Open::Mark(mark)) => self.delimiter(mark, false),
                None => {}
            }
        }
        for open in &wanted[kept..] {
            match open {
                Open::Link(_) => self.written.text.push('['),
                Open::Mark(mark) => self.delimiter(*mark, true),
            }
            self.open.push(*open);
        }
    }

    fn delimiter(&mut self, mark: u8, opens: bool) {
        let start = self.written.text.len();
        match mark {
            BOLD => self.written.text.extend([self.plan.bold; 2]),
            ITALIC => self.written.text.push(self.plan.italic),
            _ => self.written.text.push_str("~~"),
        }
        let end = self.written.text.len();
        self.written.delimiters.push((start..end, opens));
    }

    /// Closes a link or image that opened with a bracket.
    fn target(&mut self, address: &str, title: Option<&str>) {
        self.written.text.push_str("](");
        let plain = !address.is_empty()
            && !address
                .contains(|c: char| c.is_whitespace() || c.is_control() || "()<>".contains(c));
        if !plain {
            self.written.text.push('<');
        }
        self.escaped(address, "<>\\");
        if !plain {
            self.written.text.push('>');
        }
        if let Some(title) = title {
            self.written.text.push_str(" \"");
            self.escaped(title, "\"\\");
            self.written.text.push('"');
        }
        self.written.text.push(')');
    }

    fn escaped(&mut self, value: &str, special: &str) {
        for character in value.chars() {
            if character == '\n' {
                self.written.text.push_str("&#10;");
                continue;
            }
            let escape = character.is_ascii_punctuation()
                && (self.plan.strict || special.contains(character));
            if escape && !(self.in_cell && character == '|') {
                self.written.text.push('\\');
            }
            self.push(character);
        }
    }

    /// In a table a bar always needs a backslash, even in code.
    fn push(&mut self, character: char) {
        if self.in_cell && character == '|' {
            self.written.text.push('\\');
        }
        self.written.text.push(character);
    }

    fn code(&mut self, cells: &[Cell]) {
        let code = cells.iter().map(|cell| cell.character).collect::<String>();
        let longest = code
            .split(|character| character != '`')
            .map(str::len)
            .max()
            .unwrap_or_default();
        let fence = "`".repeat(longest + 1);
        let spaced = code.starts_with(' ') && code.ends_with(' ') && !code.trim().is_empty();
        let pad = spaced || code.starts_with('`') || code.ends_with('`');
        let pad = if pad { " " } else { "" };
        self.written.text.push_str(&fence);
        self.written.text.push_str(pad);
        for character in code.chars() {
            self.push(character);
        }
        self.written.text.push_str(pad);
        self.written.text.push_str(&fence);
    }

    fn character(&mut self, index: usize, cell: &Cell) {
        match cell.character {
            ATOM => {
                if let Some(atom) = self.atoms.next() {
                    self.atom(atom);
                }
            }
            '\n' => {
                if cell.marks & HARD_BREAK != 0 {
                    let line = self.written.text.rsplit('\n').next().unwrap_or_default();
                    let is_empty = line.trim_start_matches([' ', '>']).is_empty();
                    self.written
                        .text
                        .push_str(if self.style.backslash || is_empty {
                            "\\"
                        } else {
                            "  "
                        });
                }
                self.written.text.push('\n');
                self.written.text.push_str(self.indent);
            }
            character if self.plan.coded.contains(&index) => {
                self.written
                    .text
                    .push_str(&format!("&#{};", u32::from(character)));
            }
            character => {
                let bar = self.in_cell && character == '|';
                // A quoted line that ends in a bar keeps the parser from
                // seeing the next table.
                let last_bar = character == '|' && index + 1 == self.cells.cells.len();
                if (self.plan.escaped.contains(&index) || last_bar) && !bar {
                    self.written.text.push('\\');
                }
                let at = self.written.text.len() + usize::from(bar);
                self.push(character);
                self.written.literal.push((at, index));
            }
        }
    }

    fn atom(&mut self, atom: &Atom) {
        match atom {
            Atom::Image {
                alt,
                address,
                title,
            } => {
                self.written.text.push_str("![");
                for (index, line) in alt.split('\n').enumerate() {
                    if index > 0 && self.in_cell {
                        self.written.text.push(' ');
                    } else if index > 0 {
                        self.written.text.push('\n');
                        self.written.text.push_str(self.indent);
                    }
                    self.escaped(line, "");
                }
                self.target(address, title.as_deref());
            }
            Atom::NoteLink {
                target,
                label,
                embed,
            } => {
                self.written
                    .text
                    .push_str(if *embed { "![[" } else { "[[" });
                self.written.text.push_str(target);
                if let Some(label) = label {
                    self.push('|');
                    self.written.text.push_str(label);
                }
                self.written.text.push_str("]]");
            }
            Atom::Footnote { label } => {
                self.written.text.push_str(&format!("[^{label}]"));
            }
        }
    }
}

/// Finds text that reads as something it is not.
struct Unwanted<'a> {
    source: &'a str,
    literal: &'a [(usize, usize)],
    plan: &'a Plan,
    place: &'a Place<'a>,
}

impl Unwanted<'_> {
    /// The characters to escape so that the first such thing stays text.
    fn find(&self, parsed: &Parsed, start: usize) -> Vec<usize> {
        if let Some(found) = parsed.note_links().find_map(|at| self.literal(at)) {
            return vec![found];
        }
        let text = &self.source[start..];
        if matches!(
            self.place,
            Place::Paragraph(Some(Container::Item { checked: None, .. }))
        ) && ["[ ]", "[x]", "[X]"]
            .iter()
            .any(|checkbox| text.starts_with(checkbox))
            && text[3..].starts_with(char::is_whitespace)
            && let Some(found) = self.literal(start)
        {
            return vec![found];
        }
        let mut stack = vec![(parsed.nodes.iter(), true)];
        while let Some((nodes, is_flow)) = stack.last_mut() {
            let Some(node) = nodes.next() else {
                stack.pop();
                continue;
            };
            let found = self.at(node, *is_flow);
            if !found.is_empty() {
                return found;
            }
            if let Some(children) = node.children() {
                let is_flow = matches!(
                    node,
                    Node::Blockquote(_)
                        | Node::List(_)
                        | Node::ListItem(_)
                        | Node::FootnoteDefinition(_)
                );
                stack.push((children.iter(), is_flow));
            }
        }
        Vec::new()
    }

    /// The character at an offset, if it is text that can still be escaped.
    fn literal(&self, at: usize) -> Option<usize> {
        let found = self.literal.binary_search_by_key(&at, |(at, _)| *at).ok()?;
        let index = self.literal[found].1;
        (!self.plan.escaped.contains(&index)).then_some(index)
    }

    fn at(&self, node: &Node, is_flow: bool) -> Vec<usize> {
        let Some(span) = span(node) else {
            return Vec::new();
        };
        let source = &self.source[span.clone()];
        let run = |of: char| source.len() - source.trim_start_matches(of).len();
        let ends = |length: usize| {
            (span.start..span.start + length)
                .chain(span.end.saturating_sub(length)..span.end)
                .collect::<Vec<_>>()
        };
        // The first character of the line after `lines` others.
        let line = |lines: usize| {
            let start = source
                .match_indices('\n')
                .nth(lines.checked_sub(1)?)
                .map(|(at, _)| at + 1)?;
            let rest = &source[start..];
            Some(span.start + start + rest.len() - rest.trim_start_matches([' ', '\t']).len())
        };
        let offsets = match node {
            Node::ListItem(_) => {
                let digits = source.len()
                    - source
                        .trim_start_matches(|c: char| c.is_ascii_digit())
                        .len();
                vec![span.start + digits]
            }
            Node::Heading(_) if source.starts_with('#') => vec![span.start],
            Node::Heading(_) if matches!(self.place, Place::Underlined(_)) => Vec::new(),
            Node::Heading(_) => line(source.matches('\n').count()).into_iter().collect(),
            Node::Table(_) if matches!(self.place, Place::Cell) => Vec::new(),
            Node::Table(_) => line(1).into_iter().collect(),
            Node::Html(_) if !is_flow => Vec::new(),
            Node::Blockquote(_)
            | Node::ThematicBreak(_)
            | Node::Code(_)
            | Node::Html(_)
            | Node::Definition(_)
            | Node::FootnoteDefinition(_)
            | Node::LinkReference(_)
            | Node::FootnoteReference(_)
            | Node::Break(_) => vec![span.start],
            Node::Emphasis(_) => ends(1),
            Node::Strong(_) => ends(2),
            Node::Delete(_) => ends(run('~').min(2)),
            Node::InlineCode(_) => ends(run('`')),
            Node::Image(_) | Node::ImageReference(_) => {
                let bracket = span.start + 1;
                vec![if self.literal(bracket).is_some() {
                    bracket
                } else {
                    span.start
                }]
            }
            Node::Link(_) if source.starts_with(['[', '<']) => vec![span.start],
            Node::Link(_) => {
                let at = if source
                    .get(..4)
                    .is_some_and(|start| start.eq_ignore_ascii_case("www."))
                {
                    Some(3)
                } else {
                    source.find("://").or_else(|| source.find(['@', ':']))
                };
                at.map(|at| span.start + at).into_iter().collect()
            }
            _ => Vec::new(),
        };
        offsets
            .into_iter()
            .filter_map(|at| self.literal(at))
            .collect()
    }
}

/// Escapes everything that could mean something.
pub(super) fn escape_all(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        if character.is_ascii_punctuation() {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

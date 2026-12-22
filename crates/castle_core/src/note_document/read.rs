//! Markdown to blocks.

use std::{collections::HashMap, ops::Range, panic::catch_unwind};

use markdown::{
    ParseOptions,
    mdast::{self, AlignKind, Node},
    to_mdast,
};

use super::{
    ATOM, Alignment, Atom, Block, BlockId, Container, Content, Mark, MarkKind, Marker,
    NoteDocument, Origin, Style, Table, TableRow, Text, write,
};
use crate::{
    frontmatter::split_frontmatter,
    note_links::{NoteLinkSpan, note_link_spans},
    obsidian::parse_target,
};

/// Anything nested deeper is shown as it is written.
const MAX_DEPTH: usize = 64;
/// The parser itself runs out of stack on lines that nest far deeper.
const MAX_LINE_DEPTH: usize = 200;

pub(super) fn read(source: &str) -> NoteDocument {
    let marked = source.strip_prefix('\u{feff}').unwrap_or(source);
    read_body(
        source,
        split_frontmatter(marked).map_or(marked, |(_, body)| body),
    )
}

/// `body` is the end of `source`.
pub(super) fn read_body(source: &str, body: &str) -> NoteDocument {
    let pieces = Parsed::parse(body)
        .and_then(|parsed| parsed.pieces())
        .unwrap_or_else(|| whole(body));

    // Blank lines before the first block stay with what comes before it.
    let mut end = pieces.first().map_or(0, |piece| piece.lines.start);
    let mut document = NoteDocument {
        head: source[..source.len() - body.len() + end].to_owned(),
        blocks: Vec::with_capacity(pieces.len()),
        tail: String::new(),
        ending: match source.find(['\r', '\n']) {
            Some(at) if source[at..].starts_with("\r\n") => "\r\n",
            Some(at) if source[at..].starts_with('\r') => "\r",
            _ => "\n",
        },
        ends_open: !source.is_empty() && !source.ends_with(['\r', '\n']),
        next_id: 0,
    };
    let mut indents = Vec::new();
    for piece in pieces {
        let id = BlockId(document.next_id);
        document.next_id += 1;
        let lead = &body[piece.lines.start..piece.content_start];
        let gap = &body[end..piece.lines.start];
        indents = write::indents(lead, &piece.containers, &indents);
        let delimiter = match &piece.content {
            Content::Table(table) => body[piece.content_start..].lines().nth(1).map(|line| {
                let line = line.trim_start_matches([' ', '\t', '>']).trim_end();
                (table.alignments.clone(), line.to_owned())
            }),
            _ => None,
        };
        let before = document.blocks.last();
        let mut block = Block {
            id,
            containers: piece.containers,
            content: piece.content,
            origin: None,
            style: piece.style,
        };
        block.origin = Some(Origin {
            after: before.map(Block::id),
            gap: gap.to_owned(),
            tight: before
                .is_some_and(|before| write::follows_in_list(&block.containers, &before.containers))
                .then_some(gap.is_empty()),
            lead: lead.to_owned(),
            indents: indents.clone(),
            containers: block.containers.clone(),
            shape: block.shape(),
            delimiter,
            lines: Some(body[piece.lines.clone()].to_owned()),
        });
        document.blocks.push(block);
        end = piece.lines.end;
    }
    document.tail = body[end..].to_owned();
    document
}

/// One block and the whole lines it owns.
pub(super) struct Piece {
    pub containers: Vec<Container>,
    pub content: Content,
    style: Style,
    lines: Range<usize>,
    content_start: usize,
}

/// Something about a block that editing cannot represent.
struct Unsupported;

fn whole(body: &str) -> Vec<Piece> {
    raw_lines(body, 0..body.len()).into_iter().collect()
}

/// The lines around `span` as one block, unless they are blank.
fn raw_lines(body: &str, span: Range<usize>) -> Option<Piece> {
    let lines = line_start(body, span.start)..line_end(body, span.end);
    let text = &body[lines.clone()];
    (!text.trim().is_empty()).then(|| Piece {
        containers: Vec::new(),
        content: Content::Raw {
            text: unix(text.trim_end_matches(['\r', '\n'])),
            hidden: false,
        },
        style: Style::default(),
        content_start: lines.start,
        lines,
    })
}

/// Markdown as the parser sees it, with note links hidden from it.
pub(super) struct Parsed<'a> {
    body: &'a str,
    links: Links<'a>,
    pub nodes: Vec<Node>,
}

impl<'a> Parsed<'a> {
    pub fn parse(body: &'a str) -> Option<Self> {
        if body.lines().any(|line| nesting(line) > MAX_LINE_DEPTH) {
            return None;
        }
        let links = Links::find(body);
        let masked = links.mask(body);
        // The parser panics on some files, such as an unclosed code fence in a
        // list followed by a list of the other kind.
        let parsed = catch_unwind(|| to_mdast(&masked, &ParseOptions::gfm()));
        let Ok(Ok(Node::Root(root))) = parsed else {
            return None;
        };
        Some(Self {
            body,
            links,
            nodes: root.children,
        })
    }

    /// `None` when blocks do not split into whole lines.
    pub fn pieces(&self) -> Option<Vec<Piece>> {
        let reader = Reader {
            body: self.body,
            links: &self.links,
            definitions: definitions(&self.nodes),
        };
        let mut pieces: Vec<Piece> = Vec::new();
        for node in &self.nodes {
            let mut walk = Walk {
                reader: &reader,
                containers: Vec::new(),
                opened: None,
                pieces: Vec::new(),
            };
            let mut found = match walk.block(node) {
                Ok(()) => walk.pieces,
                Err(Unsupported) => raw_lines(self.body, span(node)?).into_iter().collect(),
            };
            let free = pieces.last().map_or(0, |piece| piece.lines.end);
            if found.first().is_some_and(|piece| piece.lines.start < free) {
                return None;
            }
            pieces.append(&mut found);
        }
        Some(pieces)
    }

    /// Where the brackets of note links open.
    pub fn note_links(&self) -> impl Iterator<Item = usize> {
        self.links
            .found
            .iter()
            .map(|(link, _)| link.span.start + usize::from(link.embed))
    }
}

/// How many containers the start of a line opens, at most.
fn nesting(line: &str) -> usize {
    line.chars()
        .take_while(|character| " \t>-+*.)".contains(*character) || character.is_ascii_digit())
        .filter(|character| ">-+*.)".contains(*character))
        .count()
}

fn definitions(nodes: &[Node]) -> HashMap<String, mdast::Definition> {
    let mut found = HashMap::new();
    let mut stack = vec![nodes.iter()];
    while let Some(nodes) = stack.last_mut() {
        let Some(node) = nodes.next() else {
            stack.pop();
            continue;
        };
        if let Node::Definition(definition) = node {
            found
                .entry(definition.identifier.clone())
                .or_insert_with(|| definition.clone());
        }
        if let Some(children) = node.children() {
            stack.push(children.iter());
        }
    }
    found
}

struct Reader<'a> {
    body: &'a str,
    links: &'a Links<'a>,
    definitions: HashMap<String, mdast::Definition>,
}

struct Walk<'a> {
    reader: &'a Reader<'a>,
    containers: Vec<Container>,
    /// Where the outermost container without a block yet starts.
    opened: Option<usize>,
    pieces: Vec<Piece>,
}

impl Walk<'_> {
    fn block(&mut self, node: &Node) -> Result<(), Unsupported> {
        let body = self.reader.body;
        let node_span = span(node).ok_or(Unsupported)?;
        let mut style = Style::default();
        let content = match node {
            Node::Blockquote(quote) => {
                let container = Container::Quote { first: true };
                return self.container(container, node_span.start, &quote.children);
            }
            Node::FootnoteDefinition(note) => {
                let label = note.label.as_deref().unwrap_or(&note.identifier);
                let container = Container::Footnote {
                    label: self.reader.links.restore(label, node_span.start)?,
                    first: true,
                };
                return self.container(container, node_span.start, &note.children);
            }
            Node::List(list) => {
                for item in &list.children {
                    self.item(item)?;
                }
                return Ok(());
            }
            Node::Paragraph(paragraph) => {
                Content::Paragraph(self.reader.text(&paragraph.children, &mut style)?)
            }
            Node::Heading(heading) => {
                let source = body[node_span.start..].trim_start_matches(['\t', ' ']);
                style.underlined = !source.starts_with('#');
                Content::Heading {
                    level: heading.depth,
                    text: self.reader.text(&heading.children, &mut style)?,
                }
            }
            Node::Code(code) => {
                fence_style(&body[node_span.clone()], &mut style);
                let links = &self.reader.links;
                let part = |value: &Option<String>| {
                    links.restore(value.as_deref().unwrap_or_default(), node_span.start)
                };
                Content::Code {
                    language: part(&code.lang)?,
                    info: part(&code.meta)?,
                    code: unix(&links.restore(&code.value, node_span.start)?),
                }
            }
            Node::Table(table) => Content::Table(self.reader.table(table, &mut style)?),
            Node::ThematicBreak(_) => Content::Divider,
            Node::Html(html) => Content::Raw {
                text: unix(&self.reader.links.restore(&html.value, node_span.start)?),
                hidden: false,
            },
            Node::Definition(_) => Content::Raw {
                text: unix(&body[node_span.clone()]),
                hidden: true,
            },
            _ => return Err(Unsupported),
        };
        if body[node_span.clone()].contains(ATOM) {
            return Err(Unsupported);
        }
        let mut start = node_span.start;
        if matches!(content, Content::Paragraph(_) | Content::Heading { .. }) {
            let source = &body[node_span.clone()];
            start += source.len() - source.trim_start_matches(['\t', ' ']).len();
        }
        self.push(content, style, start, node_span)
    }

    fn container(
        &mut self,
        container: Container,
        start: usize,
        children: &[Node],
    ) -> Result<(), Unsupported> {
        if self.containers.len() == MAX_DEPTH {
            return Err(Unsupported);
        }
        self.containers.push(container);
        self.opened.get_or_insert(start);
        if children.is_empty() {
            self.empty(start)?;
        }
        for child in children {
            self.block(child)?;
        }
        self.containers.pop();
        Ok(())
    }

    /// An item or quote with nothing in it.
    fn empty(&mut self, start: usize) -> Result<(), Unsupported> {
        let body = self.reader.body;
        let line = &body[start..line_end(body, start + 1)];
        let end = start + line.trim_end().len();
        let content = Content::Paragraph(Text::default());
        self.push(content, Style::default(), end, start..end)
    }

    fn item(&mut self, node: &Node) -> Result<(), Unsupported> {
        let Node::ListItem(item) = node else {
            return Err(Unsupported);
        };
        let start = span(node).ok_or(Unsupported)?.start;
        let mut children = item.children.as_slice();
        let mut checked = item.checked;
        if checked.is_some() && !matches!(children.first(), Some(Node::Paragraph(_))) {
            // The box stands after a link definition.
            return Err(Unsupported);
        }
        // Markdown reads a checkbox with nothing after it as text.
        let box_only = children.first().and_then(|child| match child {
            Node::Paragraph(_) => match self.reader.body[span(child)?].trim_end() {
                "[ ]" => Some(false),
                "[x]" | "[X]" => Some(true),
                _ => None,
            },
            _ => None,
        });
        if checked.is_none() && box_only.is_some() {
            checked = box_only;
            children = &children[1..];
        }
        let container = Container::Item {
            marker: marker(&self.reader.body[start..]).ok_or(Unsupported)?,
            checked,
            first: true,
        };
        if box_only.is_none() || children.is_empty() {
            return self.container(container, start, children);
        }
        self.containers.push(container);
        self.opened.get_or_insert(start);
        self.empty(start)?;
        for child in children {
            self.block(child)?;
        }
        self.containers.pop();
        Ok(())
    }

    fn push(
        &mut self,
        content: Content,
        style: Style,
        content_start: usize,
        span: Range<usize>,
    ) -> Result<(), Unsupported> {
        let body = self.reader.body;
        let start = self.opened.take().unwrap_or(span.start);
        let lines = line_start(body, start)..line_end(body, span.end);
        if self
            .pieces
            .last()
            .is_some_and(|piece| lines.start < piece.lines.end)
        {
            return Err(Unsupported);
        }
        self.pieces.push(Piece {
            containers: self.containers.clone(),
            content,
            style,
            lines,
            content_start,
        });
        for container in &mut self.containers {
            container.set_first(false);
        }
        Ok(())
    }
}

fn fence_style(source: &str, style: &mut Style) {
    let fence = source.chars().next().filter(|fence| "`~".contains(*fence));
    style.fence = fence.map(|fence| {
        let length = |line: &str| line.chars().take_while(|c| *c == fence).count();
        let last = source.lines().skip(1).last().unwrap_or_default();
        let last = last.trim_start_matches([' ', '\t', '>']).trim_end();
        style.unclosed = length(last) < length(source) || length(last) != last.len();
        (fence, length(source))
    });
}

fn marker(source: &str) -> Option<Marker> {
    let first = source.chars().next()?;
    if "-+*".contains(first) {
        return Some(Marker::Bullet(first));
    }
    let digits = source.len()
        - source
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .len();
    Some(Marker::Number {
        value: source[..digits].parse().ok()?,
        delimiter: source[digits..].chars().next()?,
    })
}

impl Reader<'_> {
    fn table(&self, table: &mdast::Table, style: &mut Style) -> Result<Table, Unsupported> {
        let alignments = table
            .align
            .iter()
            .map(|alignment| match alignment {
                AlignKind::None => Alignment::Default,
                AlignKind::Left => Alignment::Left,
                AlignKind::Center => Alignment::Center,
                AlignKind::Right => Alignment::Right,
            })
            .collect::<Vec<_>>();
        let rows = table
            .children
            .iter()
            .map(|row| {
                let mut cells = row
                    .children()
                    .into_iter()
                    .flatten()
                    .map(|cell| self.text(cell.children().map_or(&[], Vec::as_slice), style))
                    .collect::<Result<Vec<_>, _>>()?;
                cells.resize(cells.len().max(alignments.len()), Text::default());
                let line = &self.body[span(row).ok_or(Unsupported)?];
                Ok(TableRow {
                    cells,
                    line: Some(line.trim_end().to_owned()),
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(Table { alignments, rows })
    }

    fn text(&self, nodes: &[Node], style: &mut Style) -> Result<Text, Unsupported> {
        let mut text = Text::default();
        self.inline(nodes, 0, &mut text, style)?;
        // The parser leaves part of the indentation when it is a tab.
        let indent = text.text.len() - text.text.trim_start_matches(['\t', ' ']).len();
        if !text.marks.iter().any(|mark| mark.range.start < indent) {
            text.replace(0..indent, "");
        }
        text.normalize();
        Ok(text)
    }

    fn inline(
        &self,
        nodes: &[Node],
        depth: usize,
        text: &mut Text,
        style: &mut Style,
    ) -> Result<(), Unsupported> {
        if depth == MAX_DEPTH {
            return Err(Unsupported);
        }
        for node in nodes {
            let at = span(node).ok_or(Unsupported)?;
            let start = text.text.len();
            let kind = match node {
                Node::Text(value) => {
                    self.links.append(&value.value, at.start, text)?;
                    continue;
                }
                Node::Html(html) => {
                    let value = self.links.restore(&html.value, at.start)?;
                    text.text.push_str(&unix(&value));
                    continue;
                }
                Node::InlineCode(code) => {
                    let value = self.links.restore(&code.value, at.start)?;
                    text.text.push_str(&unix(&value).replace('\n', " "));
                    MarkKind::Code
                }
                Node::Break(_) => {
                    style.backslash = self.body[at.start..].starts_with('\\');
                    text.text.push('\n');
                    MarkKind::HardBreak
                }
                Node::Emphasis(emphasis) => {
                    self.inline(&emphasis.children, depth + 1, text, style)?;
                    style.italic = self.delimiter(at.start);
                    MarkKind::Italic
                }
                Node::Strong(strong) => {
                    self.inline(&strong.children, depth + 1, text, style)?;
                    style.bold = self.delimiter(at.start);
                    MarkKind::Bold
                }
                Node::Delete(delete) => {
                    self.inline(&delete.children, depth + 1, text, style)?;
                    MarkKind::Strike
                }
                Node::Link(link) => {
                    self.inline(&link.children, depth + 1, text, style)?;
                    let end = link.children.last().and_then(span);
                    self.link(&link.url, &link.title, end.map_or(at.start, |end| end.end))?
                }
                Node::LinkReference(link) => {
                    self.inline(&link.children, depth + 1, text, style)?;
                    let definition = self.definition(&link.identifier)?;
                    let from = definition.position.as_ref().ok_or(Unsupported)?;
                    self.link(&definition.url, &definition.title, from.start.offset)?
                }
                Node::Image(image) => {
                    let alt = self.links.restore(&image.alt, at.start)?;
                    text.push_atom(self.image(alt, &image.url, &image.title, at.start)?);
                    continue;
                }
                Node::ImageReference(image) => {
                    let alt = self.links.restore(&image.alt, at.start)?;
                    let definition = self.definition(&image.identifier)?;
                    let from = definition.position.as_ref().ok_or(Unsupported)?;
                    text.push_atom(self.image(
                        alt,
                        &definition.url,
                        &definition.title,
                        from.start.offset,
                    )?);
                    continue;
                }
                Node::FootnoteReference(note) => {
                    let label = note.label.as_deref().unwrap_or(&note.identifier);
                    text.push_atom(Atom::Footnote {
                        label: self.links.restore(label, at.start)?,
                    });
                    continue;
                }
                _ => return Err(Unsupported),
            };
            let shows = matches!(kind, MarkKind::Code | MarkKind::HardBreak)
                || !text.text[start..].trim().is_empty()
                || text
                    .marks
                    .iter()
                    .any(|mark| mark.kind == MarkKind::Code && mark.range.start >= start);
            if !shows {
                // Show `[](address)` as it is written.
                let source = &self.body[at];
                if source.contains(['\r', '\n']) {
                    return Err(Unsupported);
                }
                text.text.truncate(start);
                text.text.push_str(source);
                continue;
            }
            text.marks.push(Mark {
                range: start..text.text.len(),
                kind,
            });
        }
        Ok(())
    }

    fn delimiter(&self, at: usize) -> char {
        if self.body[at..].starts_with('_') {
            '_'
        } else {
            '*'
        }
    }

    fn definition(&self, identifier: &str) -> Result<&mdast::Definition, Unsupported> {
        self.definitions.get(identifier).ok_or(Unsupported)
    }

    fn link(
        &self,
        address: &str,
        title: &Option<String>,
        from: usize,
    ) -> Result<MarkKind, Unsupported> {
        Ok(MarkKind::Link {
            address: self.links.restore(address, from)?,
            title: self.title(title, from)?,
        })
    }

    fn image(
        &self,
        alt: String,
        address: &str,
        title: &Option<String>,
        from: usize,
    ) -> Result<Atom, Unsupported> {
        Ok(Atom::Image {
            alt: unix(&alt),
            address: self.links.restore(address, from)?,
            title: self.title(title, from)?,
        })
    }

    fn title(&self, title: &Option<String>, from: usize) -> Result<Option<String>, Unsupported> {
        title
            .as_deref()
            .map(|title| Ok(unix(&self.links.restore(title, from)?)))
            .transpose()
    }
}

impl Text {
    fn push_atom(&mut self, atom: Atom) {
        self.text.push(ATOM);
        self.atoms.push(atom);
    }
}

/// `[[links]]` hidden from the Markdown parser, which would take them apart.
///
/// Each is replaced by a stand-in of the same length, so positions still fit
/// the source. Those the parser finds inside code are put back as text.
struct Links<'a> {
    source: &'a str,
    found: Vec<(NoteLinkSpan<'a>, String)>,
    /// A character the source does not use. It starts every stand-in, and is
    /// punctuation, as the brackets of a link are.
    sign: char,
}

impl<'a> Links<'a> {
    fn find(source: &'a str) -> Self {
        let sign = ('\u{2e00}'..='\u{2e2e}').find(|sign| !source.contains(*sign));
        let found = sign
            .into_iter()
            .flat_map(|sign| {
                note_link_spans(source)
                    .filter(|link| {
                        let link = parse_target(link.contents);
                        !link.target.is_empty() || !link.heading.is_empty()
                    })
                    .map(move |link| {
                        // Characters of two and three bytes add up to any
                        // length a link can have, which is at least five.
                        let short = (3 - link.span.len() % 3) % 3;
                        let long = (link.span.len() - short * 2) / 3;
                        let mut stand_in = sign.to_string().repeat(long);
                        stand_in.extend(std::iter::repeat_n('§', short));
                        (link, stand_in)
                    })
            })
            .collect();
        Self {
            source,
            found,
            sign: sign.unwrap_or_default(),
        }
    }

    fn mask(&self, source: &str) -> String {
        let mut masked = source.to_owned();
        for (link, stand_in) in &self.found {
            masked.replace_range(link.span.clone(), stand_in);
        }
        masked
    }

    /// Splits `value`, which starts at `from` in the source, at its links.
    fn split<'v>(
        &self,
        value: &'v str,
        from: usize,
        mut each: impl FnMut(&'v str, Option<&NoteLinkSpan>),
    ) -> Result<(), Unsupported> {
        if value.contains(ATOM) {
            return Err(Unsupported);
        }
        let mut rest = value;
        let first = self
            .found
            .partition_point(|(link, _)| link.span.start < from);
        let mut links = self.found[first..].iter();
        while let Some(at) = rest.find(self.sign).filter(|_| !self.found.is_empty()) {
            let (link, stand_in) = links
                .find(|(_, stand_in)| rest[at..].starts_with(stand_in.as_str()))
                .ok_or(Unsupported)?;
            each(&rest[..at], Some(link));
            rest = &rest[at + stand_in.len()..];
        }
        each(rest, None);
        Ok(())
    }

    fn restore(&self, value: &str, from: usize) -> Result<String, Unsupported> {
        let mut restored = String::with_capacity(value.len());
        self.split(value, from, |before, link| {
            restored.push_str(before);
            restored.push_str(link.map_or("", |link| &self.source[link.span.clone()]));
        })?;
        Ok(restored)
    }

    fn append(&self, value: &str, from: usize, text: &mut Text) -> Result<(), Unsupported> {
        self.split(value, from, |before, link| {
            text.text.push_str(&unix(before));
            let Some(link) = link else {
                return;
            };
            let parsed = parse_target(link.contents);
            let heading = if parsed.heading.is_empty() {
                String::new()
            } else {
                format!("#{}", parsed.heading)
            };
            text.push_atom(Atom::NoteLink {
                target: parsed.target + &heading,
                label: (!parsed.alias.is_empty()).then_some(parsed.alias),
                embed: link.embed,
            });
        })
    }
}

pub(super) fn span(node: &Node) -> Option<Range<usize>> {
    let position = node.position()?;
    Some(position.start.offset..position.end.offset)
}

fn line_start(source: &str, at: usize) -> usize {
    source[..at].rfind(['\r', '\n']).map_or(0, |end| end + 1)
}

/// Past the line ending of the line that holds the character before `at`.
fn line_end(source: &str, at: usize) -> usize {
    if at > 0 && source.as_bytes()[at - 1] == b'\n' {
        return at;
    }
    let Some(end) = source[at..].find(['\r', '\n']) else {
        return source.len();
    };
    let end = at + end;
    end + if source[end..].starts_with("\r\n") {
        2
    } else {
        1
    }
}

pub(super) fn unix(value: &str) -> String {
    if value.contains('\r') {
        value.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        value.to_owned()
    }
}

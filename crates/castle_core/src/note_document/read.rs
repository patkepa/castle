//! Markdown to blocks.

use std::{cell::Cell, collections::HashMap, ops::Range, sync::LazyLock};

use markdown::{
    ParseOptions,
    mdast::{self, AlignKind, Node},
    to_mdast,
};
use regex::Regex;

use super::{
    ATOM, Alignment, Atom, Block, BlockId, Container, Content, Frame, LinkForm, LinkStyle, Mark,
    MarkKind, Marker, NoteDocument, Origin, Style, Table, TableRow, Text, text::Spelling, write,
};
use crate::{
    frontmatter::split_frontmatter,
    note_links::{NoteLinkSpan, note_link_spans},
    wiki_links::parse_target,
};

pub(super) static ENTITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^&(#[0-9]{1,7}|#[xX][0-9a-fA-F]{1,6}|[A-Za-z0-9]+);").unwrap());

/// Anything nested deeper is shown as it is written.
pub(super) const MAX_DEPTH: usize = 64;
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
    // The parser would leave out a byte order mark without saying so.
    let body = body.trim_start_matches('\u{feff}');
    let pieces = Parsed::parse(body)
        .and_then(|parsed| parsed.pieces())
        .unwrap_or_else(|| whole(body));

    // Blank lines before the first block stay with what comes before it.
    let mut end = pieces.first().map_or(0, |piece| piece.lines.start);
    let mut document = NoteDocument {
        blocks: Vec::with_capacity(pieces.len()),
        frame: Frame {
            field: false,
            title: None,
            head: source[..source.len() - body.len() + end].to_owned(),
            tail: String::new(),
            ending: match source.find(['\r', '\n']) {
                Some(at) if source[at..].starts_with("\r\n") => "\r\n",
                Some(at) if source[at..].starts_with('\r') => "\r",
                _ => "\n",
            },
            ends_open: !source.is_empty() && !source.ends_with(['\r', '\n']),
        },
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
    document.frame.tail = body[end..].to_owned();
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
        let Node::Root(root) = crate::parse_markdown_ast(&links.masked)? else {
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
            in_table: Cell::new(false),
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
    let mut count = 0;
    let mut rest = line.trim_start_matches([' ', '\t']);
    loop {
        let after_number = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        let after = if let Some(after) = rest.strip_prefix('>') {
            after
        } else {
            let marker: &[char] = if after_number.len() == rest.len() {
                &['-', '+', '*']
            } else {
                &['.', ')']
            };
            match after_number.strip_prefix(marker) {
                Some(after) if after.is_empty() || after.starts_with([' ', '\t']) => after,
                _ => return count,
            }
        };
        count += 1;
        rest = after.trim_start_matches([' ', '\t']);
    }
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
    in_table: Cell<bool>,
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
                    label: self.reader.restore(label, node_span.start)?,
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
            Node::Math(math) => {
                let mut text = Text::default();
                text.push_atom(Atom::Math {
                    latex: unix(&self.reader.restore(&math.value, node_span.start)?),
                    display: true,
                });
                Content::Paragraph(text)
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
                let reader = self.reader;
                let part = |value: &Option<String>| {
                    reader.restore(value.as_deref().unwrap_or_default(), node_span.start)
                };
                Content::Code {
                    language: part(&code.lang)?,
                    info: part(&code.meta)?,
                    code: unix(&reader.restore(&code.value, node_span.start)?),
                }
            }
            Node::Table(table) => Content::Table(self.reader.table(table, &mut style)?),
            Node::ThematicBreak(_) => Content::Divider,
            Node::Html(html) => Content::Raw {
                text: unix(&self.reader.restore(&html.value, node_span.start)?),
                hidden: false,
            },
            Node::Definition(_) => Content::Raw {
                text: unix(body[node_span.clone()].trim_start_matches(['\t', ' '])),
                hidden: true,
            },
            _ => return Err(Unsupported),
        };
        if body[node_span.clone()].contains(ATOM) {
            return Err(Unsupported);
        }
        let mut start = node_span.start;
        if matches!(
            content,
            Content::Paragraph(_) | Content::Heading { .. } | Content::Raw { hidden: true, .. }
        ) {
            let source = &body[node_span.clone()];
            start += source.len() - source.trim_start_matches(['\t', ' ']).len();
            if self.begins_after_box(node, start) {
                let rest = &body[start + 3..];
                let text = rest.trim_start_matches([' ', '\t', '\r', '\n', '>']);
                start += 3 + rest.len() - text.len();
            }
        }
        self.push(content, style, start, node_span)
    }

    /// Whether the text begins on the line after its checkbox. Only then does
    /// the parser count the box as part of the paragraph.
    fn begins_after_box(&self, node: &Node, start: usize) -> bool {
        let is_checked = matches!(
            self.containers.last(),
            Some(Container::Item {
                checked: Some(_),
                ..
            })
        );
        let child = node.children().and_then(|children| span(children.first()?));
        let source = &self.reader.body[start..];
        self.opened.is_some()
            && is_checked
            && child.is_some_and(|child| child.start >= start + 3)
            && ["[ ]", "[x]", "[X]"]
                .iter()
                .any(|checkbox| source.starts_with(checkbox))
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
        let marker = body[start..].chars().next().map_or(0, char::len_utf8);
        let line = &body[start..line_end(body, start + marker)];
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
        let box_only = children.first().filter(|_| checked.is_none());
        let box_only = box_only.and_then(|child| {
            let span = span(child).filter(|_| matches!(child, Node::Paragraph(_)))?;
            let value = match self.reader.body[span.clone()].trim_end() {
                "[ ]" => false,
                "[x]" | "[X]" => true,
                _ => return None,
            };
            Some((value, span.start + 3))
        });
        if let Some((value, _)) = box_only {
            checked = Some(value);
            children = &children[1..];
        }
        let container = Container::Item {
            marker: marker(self.reader.body[start..].trim_start_matches([' ', '\t']))
                .ok_or(Unsupported)?,
            checked,
            first: true,
        };
        let Some((_, end)) = box_only else {
            return self.container(container, start, children);
        };
        if self.containers.len() == MAX_DEPTH {
            return Err(Unsupported);
        }
        self.containers.push(container);
        self.opened.get_or_insert(start);
        let nothing = Content::Paragraph(Text::default());
        self.push(nothing, Style::default(), end, start..end)?;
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
        self.in_table.set(true);
        let rows: Result<_, _> = table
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
            .collect();
        self.in_table.set(false);
        Ok(Table {
            alignments,
            rows: rows?,
        })
    }

    /// Puts note links back into a value that is not shown as text.
    fn restore(&self, value: &str, from: usize) -> Result<String, Unsupported> {
        self.links.restore(value, from, self.in_table.get())
    }

    fn text(&self, nodes: &[Node], style: &mut Style) -> Result<Text, Unsupported> {
        let mut text = Text::default();
        self.inline(nodes, 0, &mut text, style)?;
        // The parser leaves part of the indentation when it is a tab, and the
        // line break after a checkbox.
        let indent = text.text.len() - text.text.trim_start_matches(['\t', ' ', '\n']).len();
        let is_marked = |mark: &Mark| mark.kind != MarkKind::HardBreak && mark.range.start < indent;
        if !text.marks.iter().any(is_marked) {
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
                    self.links.append(&value.value, at, text)?;
                    continue;
                }
                Node::Html(html) => {
                    let value = self.restore(&html.value, at.start)?;
                    text.text.push_str(&unix(&value));
                    continue;
                }
                Node::InlineMath(math) => {
                    text.push_atom(Atom::Math {
                        latex: unix(&self.restore(&math.value, at.start)?),
                        display: self.body[at].starts_with("$$"),
                    });
                    continue;
                }
                Node::InlineCode(code) => {
                    let value = self.restore(&code.value, at.start)?;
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
                    self.link_text(&link.children, depth + 1, text, style)?;
                    // Without brackets, the text is the address.
                    let has_text = self.body[at.start..].starts_with('[');
                    let end = link.children.last().filter(|_| has_text).and_then(span);
                    let from = end.map_or(at.start, |end| end.end);
                    let kind = self.link(&link.url, &link.title, from)?;
                    if self.body[at.start..].starts_with('<') {
                        style.write_link(&kind, LinkForm::Angled);
                    }
                    kind
                }
                Node::LinkReference(link) => {
                    self.link_text(&link.children, depth + 1, text, style)?;
                    let definition = self.definition(&link.identifier)?;
                    let from = definition.position.as_ref().ok_or(Unsupported)?;
                    let kind = self.link(&definition.url, &definition.title, from.start.offset)?;
                    if let Some(form) = reference(&self.body[at.clone()], link.reference_kind) {
                        style.write_link(&kind, form);
                    }
                    kind
                }
                Node::Image(image) => {
                    let alt = self.restore(&image.alt, at.start)?;
                    text.push_atom(self.image(alt, &image.url, &image.title, at.start)?);
                    continue;
                }
                Node::ImageReference(image) => {
                    let alt = self.restore(&image.alt, at.start)?;
                    let definition = self.definition(&image.identifier)?;
                    let from = definition.position.as_ref().ok_or(Unsupported)?;
                    let from = from.start.offset;
                    if let Some(form) = reference(&self.body[at], image.reference_kind) {
                        let link = self.link(&definition.url, &definition.title, from)?;
                        style.write_link(&link, form);
                    }
                    let image = self.image(alt, &definition.url, &definition.title, from)?;
                    text.push_atom(image);
                    continue;
                }
                Node::FootnoteReference(note) => {
                    let label = note.label.as_deref().unwrap_or(&note.identifier);
                    text.push_atom(Atom::Footnote {
                        label: self.restore(label, at.start)?,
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
                text.spellings
                    .0
                    .retain(|spelling| spelling.range.end <= start);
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

    /// The parser also finds web addresses inside the text of a link, which
    /// leads only where the link does.
    fn link_text(
        &self,
        nodes: &[Node],
        depth: usize,
        text: &mut Text,
        style: &mut Style,
    ) -> Result<(), Unsupported> {
        let before = text.marks.len();
        self.inline(nodes, depth, text, style)?;
        let inside = text.marks.split_off(before);
        text.marks.extend(
            inside
                .into_iter()
                .filter(|mark| !matches!(mark.kind, MarkKind::Link { .. })),
        );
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
            address: self.restore(address, from)?,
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
            address: self.restore(address, from)?,
            title: self.title(title, from)?,
        })
    }

    fn title(&self, title: &Option<String>, from: usize) -> Result<Option<String>, Unsupported> {
        title
            .as_deref()
            .map(|title| Ok(unix(&self.restore(title, from)?)))
            .transpose()
    }
}

impl Style {
    fn write_link(&mut self, link: &MarkKind, form: LinkForm) {
        if let MarkKind::Link { address, title } = link {
            self.links.push(LinkStyle {
                address: address.clone(),
                title: title.clone(),
                form,
            });
        }
    }
}

/// How `[text][label]`, `[label][]` or `[label]` was written.
fn reference(source: &str, kind: mdast::ReferenceKind) -> Option<LinkForm> {
    let (label, ending) = match kind {
        mdast::ReferenceKind::Full => (source.strip_suffix(']')?.rsplit_once("][")?.1, ""),
        mdast::ReferenceKind::Collapsed => (source.strip_suffix("][]")?, "][]"),
        mdast::ReferenceKind::Shortcut => (source.strip_suffix(']')?, "]"),
    };
    let label = if ending.is_empty() {
        label
    } else {
        label.trim_start_matches('!').strip_prefix('[')?
    };
    (!label.contains(['\r', '\n'])).then(|| LinkForm::Reference {
        label: label.to_owned(),
        ending,
    })
}

/// The characters of `value`, a parsed text, that `source` spells differently.
fn spellings(value: &str, source: &str) -> Vec<Spelling> {
    let mut found = Vec::new();
    let mut rest = source;
    let mut at = 0;
    while let Some(character) = value[at..].chars().next() {
        let end = at + character.len_utf8();
        let is_escaped = character.is_ascii_punctuation()
            && rest
                .strip_prefix('\\')
                .is_some_and(|rest| rest.starts_with(character));
        let spelled = if is_escaped {
            2
        } else if rest.starts_with('&') {
            ENTITY
                .find(rest)
                .filter(|entity| decode(entity.as_str()) == Some(character))
                .map_or(0, |entity| entity.len())
        } else {
            0
        };
        if spelled > 0 {
            if character != '\n' {
                found.push(Spelling {
                    range: at..end,
                    source: rest[..spelled].to_owned(),
                });
            }
            rest = &rest[spelled..];
        } else if character == '\n' {
            let line = rest.trim_start_matches([' ', '\t']);
            let Some(next) = line
                .strip_prefix("\r\n")
                .or_else(|| line.strip_prefix(['\r', '\n']))
            else {
                break;
            };
            // Text cannot start with a `>` that is not spelled out.
            rest = next.trim_start_matches([' ', '\t', '>']);
        } else if let Some(next) = rest.strip_prefix(character) {
            rest = next;
        } else {
            break;
        }
        at = end;
    }
    found
}

/// The character an entity such as `&amp;` stands for.
fn decode(entity: &str) -> Option<char> {
    let Ok(Node::Root(root)) = to_mdast(&format!("a{entity}b"), &ParseOptions::gfm()) else {
        return None;
    };
    let Node::Text(text) = root.children.first()?.children()?.first()? else {
        return None;
    };
    let mut decoded = text.value.strip_prefix('a')?.strip_suffix('b')?.chars();
    decoded.next().filter(|_| decoded.next().is_none())
}

impl Text {
    pub(super) fn push_atom(&mut self, atom: Atom) {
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
    masked: String,
    found: Vec<(NoteLinkSpan<'a>, String)>,
    /// A character the source does not use. It starts every stand-in, and is
    /// punctuation, as the brackets of a link are.
    sign: char,
}

impl<'a> Links<'a> {
    fn find(source: &'a str) -> Self {
        let sign = ('\u{2e00}'..='\u{2e2e}').find(|sign| !source.contains(*sign));
        let found: Vec<(NoteLinkSpan, String)> = sign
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
        let mut masked = source.to_owned();
        for (link, stand_in) in &found {
            masked.replace_range(link.span.clone(), stand_in);
        }
        Self {
            source,
            masked,
            found,
            sign: sign.unwrap_or_default(),
        }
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

    fn restore(&self, value: &str, from: usize, in_table: bool) -> Result<String, Unsupported> {
        let mut restored = String::with_capacity(value.len());
        self.split(value, from, |before, link| {
            restored.push_str(before);
            let link = link.map_or("", |link| &self.source[link.span.clone()]);
            if in_table {
                // Bars between cells need the backslash, and it is not shown.
                restored.push_str(&link.replace("\\|", "|"));
            } else {
                restored.push_str(link);
            }
        })?;
        Ok(restored)
    }

    /// Adds a parsed text, which stands at `span` in the source.
    fn append(&self, value: &str, span: Range<usize>, text: &mut Text) -> Result<(), Unsupported> {
        let value = unix(value);
        // The parser starts a text after the backslash of its first character.
        let masked = self.masked.as_bytes();
        let is_escaped = span.start > 0
            && masked[span.start - 1] == b'\\'
            && masked.get(span.start).is_some_and(u8::is_ascii_punctuation);
        let source = &self.masked[span.start - usize::from(is_escaped)..span.end];
        let mut spellings = spellings(&value, source).into_iter().peekable();
        let mut at = 0;
        self.split(&value, span.start, |before, link| {
            let start = text.text.len();
            text.text.push_str(before);
            let is_here = |spelling: &Spelling| spelling.range.start < at + before.len();
            while let Some(mut spelling) = spellings.next_if(is_here) {
                let range = spelling.range;
                spelling.range = range.start - at + start..range.end - at + start;
                text.spellings.0.push(spelling);
            }
            let Some(link) = link else {
                return;
            };
            at += before.len() + link.span.len();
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

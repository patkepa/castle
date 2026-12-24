use std::collections::HashMap;

use ::markdown::{
    mdast::{AlignKind, Node, Table},
    unist::Position,
};
use castle_runtime::{github_slug, parse_markdown_ast};

use super::{Block, Footnote, Inline, LinkPosition, ListItem, TableAlignment};

mod wiki_links;
use wiki_links::WikiLinks;

pub(super) fn parse(source: &str) -> Vec<Block> {
    let Some(Node::Root(parsed)) = parse_markdown_ast(source) else {
        return vec![Block::Paragraph(vec![Inline::Text(source.to_owned())])];
    };
    let wiki_links = WikiLinks::find(source, &parsed.children);
    let nodes = if let Some(masked) = wiki_links.mask(source) {
        match parse_markdown_ast(&masked) {
            Some(Node::Root(root)) => root.children,
            _ => parsed.children,
        }
    } else {
        parsed.children
    };
    Converter::new(source, wiki_links).convert(&nodes)
}

struct Converter<'a> {
    source: &'a str,
    wiki_links: WikiLinks<'a>,
    links: HashMap<&'a str, &'a str>,
    definitions: HashMap<&'a str, &'a [Node]>,
    footnote_numbers: HashMap<&'a str, usize>,
    footnote_order: Vec<(&'a str, usize)>,
}

impl<'a> Converter<'a> {
    fn new(source: &'a str, wiki_links: WikiLinks<'a>) -> Self {
        Self {
            source,
            wiki_links,
            links: HashMap::new(),
            definitions: HashMap::new(),
            footnote_numbers: HashMap::new(),
            footnote_order: Vec::new(),
        }
    }

    fn convert(mut self, nodes: &'a [Node]) -> Vec<Block> {
        self.collect_definitions(nodes);
        let mut blocks = self.blocks(nodes, super::MAX_CONTAINER_DEPTH);
        let mut footnote_blocks = Vec::new();
        while let Some(&(id, _)) = self.footnote_order.get(footnote_blocks.len()) {
            let body = self.definitions[id];
            footnote_blocks.push(self.blocks(body, super::MAX_CONTAINER_DEPTH));
        }
        if !footnote_blocks.is_empty() {
            blocks.push(Block::Footnotes(
                footnote_blocks
                    .into_iter()
                    .enumerate()
                    .map(|(index, blocks)| Footnote {
                        number: index + 1,
                        references: self.footnote_order[index].1,
                        blocks,
                    })
                    .collect(),
            ));
        }
        blocks
    }

    fn collect_definitions(&mut self, nodes: &'a [Node]) {
        let mut remaining = vec![nodes.iter()];
        while let Some(iterator) = remaining.last_mut() {
            let Some(node) = iterator.next() else {
                remaining.pop();
                continue;
            };
            match node {
                Node::Definition(definition) => {
                    self.links
                        .entry(&definition.identifier)
                        .or_insert(&definition.url);
                }
                Node::FootnoteDefinition(definition) => {
                    self.definitions
                        .entry(&definition.identifier)
                        .or_insert(&definition.children);
                }
                _ => {}
            }
            if let Some(children) = node.children() {
                remaining.push(children.iter());
            }
        }
    }

    fn blocks(&mut self, nodes: &'a [Node], depth: usize) -> Vec<Block> {
        nodes
            .iter()
            .filter_map(|node| self.block(node, depth))
            .collect()
    }

    fn block(&mut self, node: &'a Node, depth: usize) -> Option<Block> {
        if depth == 0 {
            return self
                .raw_node(node)
                .map(|value| Block::Paragraph(text_parts(value)));
        }
        Some(match node {
            Node::Paragraph(paragraph) => {
                let parts = self.inlines(&paragraph.children);
                match parts.as_slice() {
                    [Inline::Image { alt, source }] => Block::Image {
                        alt: alt.clone(),
                        source: source.clone(),
                    },
                    _ => Block::Paragraph(parts),
                }
            }
            Node::Heading(heading) => {
                let parts = self.inlines(&heading.children);
                let text = plain_text(&parts);
                Block::Heading {
                    line: heading
                        .position
                        .as_ref()
                        .map_or(1, |position| position.start.line),
                    level: heading.depth.into(),
                    id: github_slug(&text),
                    text,
                    parts,
                }
            }
            Node::Blockquote(quote) => Block::Quote(self.blocks(&quote.children, depth - 1)),
            Node::List(list) => Block::List {
                start: list.start.map(|start| start as usize),
                items: list
                    .children
                    .iter()
                    .filter_map(|child| {
                        let Node::ListItem(item) = child else {
                            return None;
                        };
                        Some(ListItem {
                            checked: item.checked,
                            blocks: self.blocks(&item.children, depth - 1),
                        })
                    })
                    .collect(),
            },
            Node::Code(code) => Block::Code {
                language: code.lang.clone().unwrap_or_default(),
                code: code.value.clone(),
            },
            Node::Math(math) => Block::Paragraph(vec![Inline::Math {
                latex: math.value.clone(),
                display: true,
            }]),
            Node::Table(table) => self.table(table),
            Node::Html(html) => Block::Paragraph(text_parts(&html.value)),
            Node::ThematicBreak(_) => Block::Rule,
            Node::Definition(_) | Node::FootnoteDefinition(_) => return None,
            _ => Block::Paragraph(text_parts(self.raw_node(node)?)),
        })
    }

    fn table(&mut self, table: &'a Table) -> Block {
        let alignments = table
            .align
            .iter()
            .map(|alignment| match alignment {
                AlignKind::None => TableAlignment::Default,
                AlignKind::Left => TableAlignment::Left,
                AlignKind::Center => TableAlignment::Center,
                AlignKind::Right => TableAlignment::Right,
            })
            .collect::<Vec<_>>();
        let mut rows = table.children.iter().filter_map(|row| {
            let Node::TableRow(row) = row else {
                return None;
            };
            let mut cells = row
                .children
                .iter()
                .take(alignments.len())
                .filter_map(|cell| {
                    let Node::TableCell(cell) = cell else {
                        return None;
                    };
                    Some(self.inlines(&cell.children))
                })
                .collect::<Vec<_>>();
            cells.resize_with(alignments.len(), Vec::new);
            Some(cells)
        });
        let headers = rows.next().unwrap_or_default();
        let rows = rows.collect();
        Block::Table {
            alignments,
            headers,
            rows,
        }
    }

    fn inlines(&mut self, nodes: &'a [Node]) -> Vec<Inline> {
        let mut parts = Vec::new();
        for node in nodes {
            match node {
                Node::Text(text) => self.wiki_links.append_text(text, &mut parts),
                Node::Html(html) => parts.push(Inline::Text(html.value.clone())),
                Node::Strong(strong) => parts.push(Inline::Strong(self.inlines(&strong.children))),
                Node::Emphasis(emphasis) => {
                    parts.push(Inline::Emphasis(self.inlines(&emphasis.children)))
                }
                Node::Delete(strike) => parts.push(Inline::Strike(self.inlines(&strike.children))),
                Node::InlineMath(math) => parts.push(Inline::Math {
                    latex: math.value.clone(),
                    display: self.raw_node(node).is_some_and(|raw| raw.starts_with("$$")),
                }),
                Node::InlineCode(code) => parts.push(Inline::Code(
                    code.value.replace("\r\n", " ").replace(['\r', '\n'], " "),
                )),
                Node::Break(_) => parts.push(Inline::Break),
                Node::Link(link) => {
                    let label = self.inlines(&link.children);
                    parts.push(self.link(label, &link.url, link.position.as_ref()));
                }
                Node::LinkReference(link) => {
                    if let Some(&target) = self.links.get(link.identifier.as_str()) {
                        let label = self.inlines(&link.children);
                        parts.push(self.link(label, target, link.position.as_ref()));
                    }
                }
                Node::Image(image) => parts.push(Inline::Image {
                    alt: image.alt.clone(),
                    source: image.url.clone(),
                }),
                Node::ImageReference(image) => {
                    if let Some(&target) = self.links.get(image.identifier.as_str()) {
                        parts.push(Inline::Image {
                            alt: image.alt.clone(),
                            source: target.to_owned(),
                        });
                    }
                }
                Node::FootnoteReference(reference) => {
                    if let Some((&id, _)) = self
                        .definitions
                        .get_key_value(reference.identifier.as_str())
                    {
                        let index = *self.footnote_numbers.entry(id).or_insert_with(|| {
                            let index = self.footnote_order.len();
                            self.footnote_order.push((id, 0));
                            index
                        });
                        let count = &mut self.footnote_order[index].1;
                        *count += 1;
                        parts.push(Inline::FootnoteReference {
                            number: index + 1,
                            occurrence: *count,
                        });
                    } else if let Some(raw) = self.raw_node(node) {
                        parts.extend(text_parts(raw));
                    }
                }
                _ => {
                    if let Some(raw) = self.raw_node(node) {
                        parts.extend(text_parts(raw));
                    }
                }
            }
        }
        parts
    }

    fn link(&self, label: Vec<Inline>, target: &str, position: Option<&Position>) -> Inline {
        if let Some(note_id) = super::internal_note_id(target) {
            return Inline::InternalLink {
                label: plain_text(&label),
                note_id,
                heading: target
                    .split_once('#')
                    .map(|(_, heading)| heading.to_owned()),
            };
        }
        Inline::Link {
            label,
            target: target.to_owned(),
            position: position.and_then(|position| {
                let preceding = self.source.get(..position.start.offset)?;
                let line = preceding.rsplit(['\n', '\r']).next()?;
                Some(LinkPosition {
                    line: position.start.line,
                    column: line.encode_utf16().count() + 1,
                })
            }),
        }
    }

    fn raw_node(&self, node: &Node) -> Option<&'a str> {
        let position = node.position()?;
        self.source.get(position.start.offset..position.end.offset)
    }
}

fn text_parts(value: &str) -> Vec<Inline> {
    let mut parts = Vec::new();
    append_text(value, &mut parts);
    parts
}

fn append_text(value: &str, parts: &mut Vec<Inline>) {
    for (index, line) in value.split('\n').enumerate() {
        if index > 0 {
            parts.push(Inline::Break);
        }
        if !line.is_empty() {
            parts.push(Inline::Text(line.to_owned()));
        }
    }
}

fn plain_text(parts: &[Inline]) -> String {
    let mut text = String::new();
    for part in parts {
        match part {
            Inline::Text(value) | Inline::Code(value) => text.push_str(value),
            Inline::Math { latex, .. } => text.push_str(latex),
            Inline::Break => text.push(' '),
            Inline::Image { alt, .. } => text.push_str(alt),
            Inline::Link { label, .. }
            | Inline::Strong(label)
            | Inline::Emphasis(label)
            | Inline::Strike(label) => {
                text.push_str(&plain_text(label));
            }
            Inline::InternalLink { label, .. } => text.push_str(label),
            Inline::FootnoteReference { .. } => {}
        }
    }
    text
}

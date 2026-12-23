use std::{collections::HashSet, ops::Range};

use ::markdown::mdast::{Node, Text};
use castle_runtime::github_slug;

use super::{Inline, append_text};

#[derive(Default)]
pub(super) struct WikiLinks<'a> {
    links: Vec<WikiLink<'a>>,
}

struct WikiLink<'a> {
    span: Range<usize>,
    marker: String,
    target: &'a str,
    label: &'a str,
}

impl<'a> WikiLinks<'a> {
    pub(super) fn find(source: &'a str, nodes: &[Node]) -> Self {
        if !source.contains("[[") {
            return Self::default();
        }
        let mut spans = Vec::new();
        let mut used = HashSet::new();
        let mut stack = vec![nodes.iter()];
        while let Some(iterator) = stack.last_mut() {
            let Some(node) = iterator.next() else {
                stack.pop();
                continue;
            };
            if let Node::Text(text) = node {
                used.extend(text.value.chars().filter(|character| is_marker(*character)));
                if let Some(position) = &text.position {
                    spans.push(position.start.offset..position.end.offset);
                }
            }
            if !matches!(node, Node::Link(_) | Node::LinkReference(_))
                && let Some(children) = node.children()
            {
                stack.push(children.iter());
            }
        }
        let Some(marker) = ('\u{e000}'..='\u{f8ff}').find(|character| !used.contains(character))
        else {
            return Self::default();
        };
        let mut links = Vec::<WikiLink>::new();
        for span in spans {
            let Some(text) = source.get(span.clone()) else {
                continue;
            };
            for (relative, _) in text.match_indices("[[") {
                let start = span.start + relative;
                if links.last().is_some_and(|link| start < link.span.end) || escaped(source, start)
                {
                    continue;
                }
                let rest = &source[start + 2..];
                let Some(end) = rest.find("]]") else { continue };
                let contents = &rest[..end];
                if contents.contains(['\n', '\r']) {
                    continue;
                }
                let (target, label) = contents.split_once('|').unwrap_or((contents, contents));
                let len = end + 4;
                let mut placeholder = marker.to_string().repeat(len / marker.len_utf8());
                placeholder.extend(std::iter::repeat_n('.', len % marker.len_utf8()));
                links.push(WikiLink {
                    span: start..start + len,
                    marker: placeholder,
                    target: target.trim(),
                    label: label.trim(),
                });
            }
        }
        Self { links }
    }

    pub(super) fn mask(&self, source: &str) -> Option<String> {
        if self.links.is_empty() {
            return None;
        }
        // Keep byte offsets stable for the source headings and backlink locations.
        let mut masked = source.to_owned();
        for link in &self.links {
            masked.replace_range(link.span.clone(), &link.marker);
        }
        Some(masked)
    }

    pub(super) fn append_text(&self, text: &Text, parts: &mut Vec<Inline>) {
        let mut rest = text.value.as_str();
        if let Some(position) = &text.position {
            let first = self
                .links
                .partition_point(|link| link.span.start < position.start.offset);
            for link in self.links[first..]
                .iter()
                .take_while(|link| link.span.end <= position.end.offset)
            {
                let Some((before, after)) = rest.split_once(&link.marker) else {
                    continue;
                };
                append_text(before, parts);
                let (note_id, heading) = link
                    .target
                    .split_once('#')
                    .map_or((link.target, None), |(id, heading)| {
                        (id, Some(github_slug(heading)))
                    });
                parts.push(Inline::InternalLink {
                    label: link.label.to_owned(),
                    note_id: note_id.trim().to_owned(),
                    heading,
                });
                rest = after;
            }
        }
        append_text(rest, parts);
    }
}

fn is_marker(character: char) -> bool {
    ('\u{e000}'..='\u{f8ff}').contains(&character)
}

fn escaped(source: &str, index: usize) -> bool {
    !source.as_bytes()[..index]
        .iter()
        .rev()
        .take_while(|byte| **byte == b'\\')
        .count()
        .is_multiple_of(2)
}

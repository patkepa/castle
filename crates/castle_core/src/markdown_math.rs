//! Dollar-delimited LaTeX in Castle's GitHub Markdown dialect.

use std::{ops::Range, panic::catch_unwind};

use markdown::{ParseOptions, mdast::Node, to_mdast};

use crate::note_links::is_escaped;

fn parse(source: &str, math: bool) -> Option<Node> {
    // markdown-rs can panic on malformed lists with unclosed fences.
    catch_unwind(|| {
        let mut options = ParseOptions::gfm();
        options.constructs.math_flow = math;
        options.constructs.math_text = math;
        to_mdast(source, &options)
    })
    .ok()?
    .ok()
}

/// Recognize delimiters only in ordinary Markdown text. In particular, a
/// price must not consume the opening dollar of the next equation, and an
/// unfinished display fence must not capture the rest of the document.
pub fn parse_markdown_ast(source: &str) -> Option<Node> {
    let plain = parse(source, false)?;
    if !source.contains('$') {
        return Some(plain);
    }
    let mut markers = Vec::new();
    let mut stack = vec![&plain];
    while let Some(node) = stack.pop() {
        if let Node::Text(text) = node
            && text.value.contains('$')
        {
            let pos = text.position.as_ref()?;
            let mut dollars = source
                .get(pos.start.offset..pos.end.offset)?
                .match_indices('$')
                .peekable();
            while let Some((at, _)) = dollars.next() {
                if is_escaped(source, pos.start.offset + at) {
                    continue;
                }
                let mut end = at + 1;
                while dollars.next_if(|(next, _)| *next == end).is_some() {
                    end += 1;
                }
                markers.push(pos.start.offset + at..pos.start.offset + end);
            }
        } else if let Some(children) = node.children() {
            stack.extend(children.iter().rev());
        }
    }

    // Only the matched pairs are passed to markdown-rs as delimiters. A
    // one-byte stand-in keeps all editor and backlink byte offsets intact.
    let mut literal = Vec::new();
    let mut matched = false;
    let mut markers = markers.into_iter().peekable();
    while let Some(open) = markers.next() {
        if let Some(close) = markers.next_if(|close| pair(source, &open, close)) {
            matched = true;
            // Inside math, markdown-rs treats even a backslash-escaped
            // dollar as a closing fence. Preserve the TeX escape verbatim.
            literal.extend(
                source[open.end..close.start]
                    .match_indices('$')
                    .map(|(i, _)| open.end + i),
            );
        } else {
            literal.extend(open);
        }
    }
    if !matched {
        return Some(plain);
    }
    if literal.is_empty() {
        return parse(source, true);
    }
    const MASK: char = '\x1f';
    if source.contains(MASK) {
        return Some(plain);
    }
    let mut masked = source.as_bytes().to_owned();
    for offset in literal {
        masked[offset] = MASK as u8;
    }
    let mut root = parse(std::str::from_utf8(&masked).ok()?, true)?;
    let mut stack = vec![&mut root];
    while let Some(node) = stack.pop() {
        let value = match node {
            Node::Text(text) => &mut text.value,
            Node::InlineMath(math) => &mut math.value,
            Node::Math(math) => &mut math.value,
            _ => {
                if let Some(children) = node.children_mut() {
                    stack.extend(children);
                }
                continue;
            }
        };
        if value.contains(MASK) {
            *value = value.replace(MASK, "$");
        }
    }
    Some(root)
}

fn pair(source: &str, open: &Range<usize>, close: &Range<usize>) -> bool {
    if open.len() != close.len() || open.end >= close.start {
        return false;
    }
    let body = &source[open.end..close.start];
    match open.len() {
        1 => {
            !body.starts_with(char::is_whitespace)
                && !body.ends_with(char::is_whitespace)
                && !body.contains(['\n', '\r'])
                && !body
                    .strip_suffix(['-', '–', '—', '/'])
                    .is_some_and(|amount| {
                        !amount.is_empty()
                            && amount
                                .chars()
                                .all(|c| c.is_ascii_digit() || matches!(c, ',' | '.'))
                    })
        }
        2 if body.contains(['\n', '\r']) => {
            // A fence after prose cannot open a block. Its closing fence
            // would instead start an unclosed block in markdown-rs.
            let prefix = source[..open.start]
                .rsplit(['\n', '\r'])
                .next()
                .unwrap_or_default();
            let first = body.split(['\n', '\r']).next().unwrap_or_default();
            let last = body.rsplit(['\n', '\r']).next().unwrap_or_default();
            prefix
                .trim_start_matches([' ', '\t', '>'])
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .trim_start_matches(['.', ')', '-', '*', '+'])
                .trim()
                .is_empty()
                && !body.trim().is_empty()
                && first.trim().is_empty()
                && last.trim_matches([' ', '>', '\t']).is_empty()
                && source[close.end..]
                    .split(['\n', '\r'])
                    .next()
                    .is_some_and(|s| s.trim().is_empty())
        }
        2 => !body.trim().is_empty(),
        _ => false,
    }
}

/// Ordered, non-overlapping byte ranges in the original Markdown. Wiki
/// expansion also leaves the contents of existing links and images alone.
pub(crate) fn literal_ranges(source: &str, include_links: bool) -> Vec<Range<usize>> {
    if !source.contains(['$', '`', '\t'])
        && !source.contains("~~~")
        && !source.contains("    ")
        && !(include_links && source.contains("]("))
    {
        return Vec::new();
    }
    let Some(root) = parse_markdown_ast(source) else {
        // If the parser rejects a document, don't rewrite its examples.
        return std::iter::once(0..source.len()).collect();
    };
    let mut ranges = Vec::new();
    let mut stack = vec![&root];
    while let Some(node) = stack.pop() {
        let literal = matches!(
            node,
            Node::Code(_) | Node::InlineCode(_) | Node::Math(_) | Node::InlineMath(_)
        );
        if (literal || include_links && matches!(node, Node::Link(_) | Node::Image(_)))
            && let Some(pos) = node.position()
        {
            ranges.push(pos.start.offset..pos.end.offset);
        } else if let Some(children) = node.children() {
            stack.extend(children.iter().rev());
        }
    }
    ranges
}

pub(crate) fn contains_offset(ranges: &[Range<usize>], offset: usize) -> bool {
    ranges
        .get(ranges.partition_point(|range| range.end <= offset))
        .is_some_and(|range| range.contains(&offset))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_paired_math_in_prose_produces_ranges() {
        let source =
            "Cost $5, $10, $15, $20–$30. See $x$2, `$code$` and $y^2$.\\$5\n\n$$\n\\sum_i x_i\n$$";
        let spans = literal_ranges(source, false)
            .into_iter()
            .map(|span| &source[span])
            .collect::<Vec<_>>();
        assert_eq!(spans, ["$x$", "`$code$`", "$y^2$", "$$\n\\sum_i x_i\n$$"]);
    }

    #[test]
    fn a_fence_after_prose_does_not_hide_the_following_heading() {
        let source = "price $$\ntext\n$$\n\n## Next\n\n$y$";
        let root = parse_markdown_ast(source).unwrap();
        assert!(
            root.children()
                .unwrap()
                .iter()
                .any(|node| matches!(node, Node::Heading(_)))
        );
        let ranges = literal_ranges(source, false);
        assert_eq!(ranges.len(), 1);
        assert_eq!(&source[ranges[0].clone()], "$y$");
    }

    #[test]
    fn an_escaped_dollar_in_math_is_part_of_the_tex_source() {
        let root = parse_markdown_ast(r"See $\text{\$10}$ and $a\$$").unwrap();
        let [Node::Paragraph(p)] = root.children().unwrap().as_slice() else {
            panic!()
        };
        assert!(matches!(&p.children[1], Node::InlineMath(m) if m.value == r"\text{\$10}"));
        assert!(matches!(&p.children[3], Node::InlineMath(m) if m.value == r"a\$"));
    }
}

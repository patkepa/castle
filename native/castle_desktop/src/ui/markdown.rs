use std::sync::LazyLock;

use castle_runtime::github_slug;
use regex::Regex;

const MAX_CONTAINER_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Block {
    Heading {
        line: usize,
        level: usize,
        text: String,
        id: String,
        parts: Vec<Inline>,
    },
    Paragraph(Vec<Inline>),
    List {
        start: Option<usize>,
        items: Vec<ListItem>,
    },
    Quote(Vec<Block>),
    Code {
        language: String,
        code: String,
    },
    Table {
        headers: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
    },
    Image {
        alt: String,
        source: String,
    },
    Rule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ListItem {
    pub(super) checked: Option<bool>,
    pub(super) blocks: Vec<Block>,
}

pub(super) fn list_marker_label(
    start: Option<usize>,
    index: usize,
    checked: Option<bool>,
) -> String {
    let number = start.map(|start| format!("{}.", start.saturating_add(index)));
    match (number, checked) {
        (Some(number), Some(checked)) => format!("{number} {}", if checked { "☑" } else { "☐" }),
        (Some(number), None) => number,
        (None, Some(true)) => "☑".into(),
        (None, Some(false)) => "☐".into(),
        (None, None) => "•".into(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Inline {
    Text(String),
    Strong(String),
    Emphasis(String),
    Strike(String),
    Code(String),
    Break,
    Link {
        label: String,
        target: String,
        position: Option<LinkPosition>,
    },
    InternalLink {
        label: String,
        note_id: String,
        heading: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LinkPosition {
    line: usize,
    column: usize,
}

impl LinkPosition {
    pub(super) fn from_anchor(anchor: &str) -> Option<Self> {
        let (line, column) = anchor.strip_prefix("link-occurrence-")?.split_once('-')?;
        Some(Self {
            line: line.parse().ok()?,
            column: column.parse().ok()?,
        })
    }
}

#[derive(Clone, Copy)]
struct Line<'a> {
    number: usize,
    original: &'a str,
    text: &'a str,
}

impl<'a> Line<'a> {
    fn with_text(self, text: &'a str) -> Self {
        Self { text, ..self }
    }

    fn link_position(self, offset: usize) -> Option<LinkPosition> {
        let start = self
            .text
            .as_ptr()
            .addr()
            .checked_sub(self.original.as_ptr().addr())?;
        Some(LinkPosition {
            line: self.number,
            column: self.original.get(..start + offset)?.encode_utf16().count() + 1,
        })
    }
}

pub(super) fn parse(markdown: &str) -> Vec<Block> {
    let lines = markdown
        .lines()
        .enumerate()
        .map(|(index, text)| Line {
            number: index + 1,
            original: text,
            text,
        })
        .collect::<Vec<_>>();
    parse_lines(&lines, MAX_CONTAINER_DEPTH)
}

fn parse_lines(lines: &[Line<'_>], depth: usize) -> Vec<Block> {
    if depth == 0 {
        return vec![Block::Paragraph(paragraph_parts(lines.iter().copied()))];
    }
    let mut blocks = Vec::new();
    let mut index = 0;
    while let Some(line) = lines.get(index).copied() {
        let text = line.text.trim_end();
        if text.trim().is_empty() {
            index += 1;
            continue;
        }
        let block = if let Some((fence, count, info)) = fence_marker(text) {
            index += 1;
            let indent = leading_spaces(text);
            let mut rows = Vec::new();
            while let Some(next) = lines.get(index) {
                index += 1;
                if fence_marker(next.text).is_some_and(|(marker, length, info)| {
                    marker == fence && length >= count && info.is_empty()
                }) {
                    break;
                }
                let remove = leading_spaces(next.text).min(indent);
                rows.push(&next.text[remove..]);
            }
            Block::Code {
                language: info.split_whitespace().next().unwrap_or("").to_owned(),
                code: rows.join("\n"),
            }
        } else if indented_code(text).is_some() {
            let mut rows = Vec::new();
            while let Some(next) = lines.get(index) {
                if next.text.trim().is_empty() {
                    rows.push("");
                } else if let Some(code) = indented_code(next.text) {
                    rows.push(code);
                } else {
                    break;
                }
                index += 1;
            }
            while rows.last() == Some(&"") {
                rows.pop();
            }
            Block::Code {
                language: String::new(),
                code: rows.join("\n"),
            }
        } else if let Some((level, title)) = heading(text) {
            index += 1;
            let title_line = line.with_text(title);
            let parts = parse_inline_at(title, |offset| title_line.link_position(offset));
            heading_block(line.number, level, title.to_owned(), parts)
        } else if table_start(lines, index) {
            let headers = parse_table_row(line);
            index += 2;
            let mut rows = Vec::new();
            while let Some(next) = lines.get(index).filter(|line| line.text.contains('|')) {
                rows.push(parse_table_row(*next));
                index += 1;
            }
            Block::Table { headers, rows }
        } else if let Some((alt, source)) = image(text.trim()) {
            index += 1;
            Block::Image { alt, source }
        } else if is_rule(text) {
            index += 1;
            Block::Rule
        } else if let Some(marker) = list_marker(text) {
            parse_list(lines, &mut index, marker, depth - 1)
        } else if quote_text(text).is_some() {
            let mut quoted = Vec::new();
            while let Some(next) = lines.get(index).copied() {
                let Some(content) = quote_text(next.text) else {
                    break;
                };
                quoted.push(next.with_text(content));
                index += 1;
            }
            Block::Quote(parse_lines(&quoted, depth - 1))
        } else {
            let mut paragraph = vec![line.with_text(text.trim())];
            index += 1;
            let mut level = None;
            while let Some(next) = lines.get(index) {
                if let Some(underline) = setext_level(next.text) {
                    level = Some(underline);
                    index += 1;
                    break;
                }
                if next.text.trim().is_empty() || starts_block(lines, index) {
                    break;
                }
                paragraph.push(next.with_text(next.text.trim()));
                index += 1;
            }
            if let Some(level) = level {
                let title = paragraph
                    .iter()
                    .map(|line| line.text)
                    .collect::<Vec<_>>()
                    .join(" ");
                let parts = paragraph_parts(paragraph.into_iter());
                heading_block(line.number, level, title, parts)
            } else {
                Block::Paragraph(paragraph_parts(paragraph.into_iter()))
            }
        };
        blocks.push(block);
    }
    blocks
}

fn paragraph_parts<'a>(lines: impl Iterator<Item = Line<'a>>) -> Vec<Inline> {
    let mut text = String::new();
    let mut starts = Vec::new();
    for line in lines {
        if !starts.is_empty() {
            text.push('\n');
        }
        starts.push((text.len(), line));
        text.push_str(line.text);
    }
    parse_inline_at(&text, |offset| {
        let index = starts.partition_point(|(start, _)| *start <= offset);
        let (start, line) = starts[index.checked_sub(1)?];
        line.link_position(offset - start)
    })
}

fn heading_block(line: usize, level: usize, text: String, parts: Vec<Inline>) -> Block {
    Block::Heading {
        line,
        level,
        id: github_slug(&text),
        text,
        parts,
    }
}

fn leading_spaces(text: &str) -> usize {
    text.bytes().take_while(|byte| *byte == b' ').count()
}

fn trimmed_block(text: &str) -> Option<&str> {
    let indent = leading_spaces(text);
    (indent < 4).then(|| &text[indent..])
}

fn fence_marker(text: &str) -> Option<(u8, usize, &str)> {
    let text = trimmed_block(text)?;
    let marker = *text.as_bytes().first()?;
    if !matches!(marker, b'`' | b'~') {
        return None;
    }
    let count = text.bytes().take_while(|byte| *byte == marker).count();
    let info = text[count..].trim();
    (count >= 3 && (marker != b'`' || !info.contains('`'))).then_some((marker, count, info))
}

fn indented_code(text: &str) -> Option<&str> {
    text.strip_prefix("    ")
        .or_else(|| text.strip_prefix('\t'))
}

#[derive(Clone, Copy)]
struct ListMarker<'a> {
    delimiter: u8,
    start: Option<usize>,
    indent: usize,
    content_indent: usize,
    text: &'a str,
}

fn list_marker(text: &str) -> Option<ListMarker<'_>> {
    let indent = leading_spaces(text);
    let text = trimmed_block(text)?;
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 9 {
        return None;
    }
    let delimiter = *text.as_bytes().get(digits)?;
    let start = if digits == 0 && matches!(delimiter, b'-' | b'+' | b'*') {
        None
    } else if digits > 0 && matches!(delimiter, b'.' | b')') {
        Some(text[..digits].parse().ok()?)
    } else {
        return None;
    };
    let tail = &text[digits + 1..];
    let whitespace = leading_spaces(tail);
    if whitespace == 0 && !tail.is_empty() {
        return None;
    }
    let padding = (1..=4)
        .contains(&whitespace)
        .then_some(whitespace)
        .unwrap_or(1);
    Some(ListMarker {
        delimiter,
        start,
        indent,
        content_indent: indent + digits + 1 + padding,
        text: tail.get(padding..).unwrap_or_default(),
    })
}

fn parse_list(lines: &[Line<'_>], index: &mut usize, first: ListMarker<'_>, depth: usize) -> Block {
    let mut items = Vec::new();
    while let Some(line) = lines.get(*index).copied() {
        let Some(marker) = list_marker(line.text)
            .filter(|marker| marker.indent == first.indent && marker.delimiter == first.delimiter)
        else {
            break;
        };
        let (checked, text) = task_marker(marker.text);
        let mut item = vec![line.with_text(text)];
        let mut separated = false;
        *index += 1;
        while let Some(next) = lines.get(*index).copied() {
            if next.text.trim().is_empty() {
                separated = true;
                item.push(next.with_text(""));
            } else if leading_spaces(next.text) >= marker.content_indent {
                separated = false;
                item.push(next.with_text(&next.text[marker.content_indent..]));
            } else if !separated && list_marker(next.text).is_none() && !starts_block(lines, *index)
            {
                item.push(next);
            } else {
                break;
            }
            *index += 1;
        }
        items.push(ListItem {
            checked,
            blocks: parse_lines(&item, depth),
        });
    }
    Block::List {
        start: first.start,
        items,
    }
}

fn task_marker(text: &str) -> (Option<bool>, &str) {
    for (marker, checked) in [("[ ]", false), ("[x]", true), ("[X]", true)] {
        if let Some(tail) = text.strip_prefix(marker)
            && (tail.is_empty() || tail.starts_with([' ', '\t']))
        {
            return (Some(checked), tail.trim_start());
        }
    }
    (None, text)
}

fn quote_text(text: &str) -> Option<&str> {
    let text = trimmed_block(text)?.strip_prefix('>')?;
    Some(text.strip_prefix([' ', '\t']).unwrap_or(text))
}

fn setext_level(text: &str) -> Option<usize> {
    let text = trimmed_block(text)?.trim_end();
    let marker = *text.as_bytes().first()?;
    if !matches!(marker, b'=' | b'-') || !text.bytes().all(|byte| byte == marker) {
        return None;
    }
    Some(if marker == b'=' { 1 } else { 2 })
}

fn table_start(lines: &[Line<'_>], index: usize) -> bool {
    lines[index].text.contains('|')
        && lines
            .get(index + 1)
            .is_some_and(|line| is_table_separator(line.text))
}

fn parse_table_row(line: Line<'_>) -> Vec<Vec<Inline>> {
    table_cells(line.text)
        .into_iter()
        .map(|cell| parse_inline_at(cell, |offset| line.with_text(cell).link_position(offset)))
        .collect()
}

#[cfg(test)]
fn parse_inline(text: &str) -> Vec<Inline> {
    parse_inline_at(text, |_| None)
}

fn parse_inline_at(text: &str, position: impl Fn(usize) -> Option<LinkPosition>) -> Vec<Inline> {
    let mut result = Vec::new();
    let mut remaining = text;
    let mut autolinks = bare_autolinks(text).peekable();
    while !remaining.is_empty() {
        let offset = text.len() - remaining.len();
        while autolinks
            .peek()
            .is_some_and(|(start, _, _)| *start < offset)
        {
            autolinks.next();
        }
        if let Some((_, end, prefix)) = autolinks.next_if(|(start, _, _)| *start == offset) {
            result.push(link(&text[offset..end], prefix));
            remaining = &text[end..];
            continue;
        }
        if let Some(rest) = remaining
            .strip_prefix('\n')
            .or_else(|| remaining.strip_prefix("\\\n"))
        {
            result.push(Inline::Break);
            remaining = rest;
            continue;
        }
        if let Some(rest) = remaining.strip_prefix('\\')
            && let Some(character) = rest.chars().next().filter(char::is_ascii_punctuation)
        {
            result.push(Inline::Text(character.to_string()));
            remaining = &rest[character.len_utf8()..];
            continue;
        }
        if let Some(rest) = remaining.strip_prefix("[[")
            && let Some(end) = rest.find("]]")
        {
            let raw = &rest[..end];
            let (target, label) = raw.split_once('|').unwrap_or((raw, raw));
            result.push(Inline::InternalLink {
                label: label.trim().to_owned(),
                note_id: target.split('#').next().unwrap_or(target).trim().to_owned(),
                heading: target
                    .split_once('#')
                    .map(|(_, heading)| github_slug(heading)),
            });
            remaining = &rest[end + 2..];
            continue;
        }
        let underscore_can_open = text[..offset]
            .chars()
            .next_back()
            .is_none_or(|character| !character.is_alphanumeric());
        if let Some((inner, suffix)) = delimited(remaining, "**").or_else(|| {
            if underscore_can_open {
                delimited(remaining, "__")
            } else {
                None
            }
        }) {
            result.push(Inline::Strong(inner.to_owned()));
            remaining = suffix;
            continue;
        }
        if let Some((inner, suffix)) = delimited(remaining, "~~") {
            result.push(Inline::Strike(inner.to_owned()));
            remaining = suffix;
            continue;
        }
        if remaining.starts_with('`') {
            let run = remaining.bytes().take_while(|byte| *byte == b'`').count();
            if let Some((code, rest)) = code_span(remaining, run) {
                result.push(Inline::Code(code));
                remaining = rest;
            } else {
                result.push(Inline::Text(remaining[..run].to_owned()));
                remaining = &remaining[run..];
            }
            continue;
        }
        if let Some((autolink, rest)) = angle_autolink(remaining) {
            result.push(autolink);
            remaining = rest;
            continue;
        }
        if let Some((label, target, rest)) = inline_link(remaining) {
            result.push(if let Some(note_id) = internal_note_id(&target) {
                Inline::InternalLink {
                    label,
                    note_id,
                    heading: target
                        .split_once('#')
                        .map(|(_, heading)| heading.to_owned()),
                }
            } else {
                Inline::Link {
                    label,
                    target,
                    position: position(offset),
                }
            });
            remaining = rest;
            continue;
        }
        if let Some((inner, suffix)) = delimited(remaining, "*").or_else(|| {
            if underscore_can_open {
                delimited(remaining, "_")
            } else {
                None
            }
        }) {
            result.push(Inline::Emphasis(inner.to_owned()));
            remaining = suffix;
            continue;
        }

        let advance = remaining.chars().next().unwrap().len_utf8();
        let next_syntax = remaining[advance..]
            .find(['`', '[', '*', '_', '~', '\\', '\n', '<'])
            .map_or(remaining.len(), |offset| offset + advance);
        let next = autolinks.peek().map_or(next_syntax, |(start, _, _)| {
            (*start - offset).min(next_syntax)
        });
        result.push(Inline::Text(remaining[..next].to_owned()));
        remaining = &remaining[next..];
    }
    result
}

fn code_span(text: &str, run: usize) -> Option<(String, &str)> {
    let body = &text[run..];
    let mut offset = 0;
    while let Some(next) = body[offset..].find('`') {
        let start = offset + next;
        let length = body[start..]
            .bytes()
            .take_while(|byte| *byte == b'`')
            .count();
        offset = start + length;
        if length == run {
            let mut value = body[..start].replace('\n', " ");
            if value.starts_with(' ')
                && value.ends_with(' ')
                && value.bytes().any(|byte| byte != b' ')
            {
                value.pop();
                value.remove(0);
            }
            return Some((value, &body[offset..]));
        }
    }
    None
}

fn link(label: &str, prefix: &str) -> Inline {
    Inline::Link {
        label: label.to_owned(),
        target: format!("{prefix}{label}"),
        position: None,
    }
}

fn angle_autolink(text: &str) -> Option<(Inline, &str)> {
    static ANGLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^<(?:(?<uri>[A-Za-z][A-Za-z0-9+.-]{1,31}:[^\s<>\x00-\x20]*)|(?<mail>[A-Za-z0-9.!#$%&'*+/=?^_\x60{|}~-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*))>").unwrap()
    });
    let matched = ANGLE.captures(text)?;
    let inline = if let Some(uri) = matched.name("uri") {
        link(uri.as_str(), "")
    } else {
        link(matched.name("mail")?.as_str(), "mailto:")
    };
    Some((inline, &text[matched.get(0)?.end()..]))
}

fn bare_autolinks(text: &str) -> impl Iterator<Item = (usize, usize, &'static str)> {
    static BARE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:^|[\s(*_~])(?:(?<url>https?://[^\s<>]+)|(?<www>www\.[^\s<>]+)|(?<mail>(?:(?:mailto|xmpp):)?[a-z0-9._+-]+@[a-z0-9._-]+))").unwrap()
    });
    BARE.captures_iter(text).filter_map(|matched| {
        if let Some(mail) = matched.name("mail") {
            let label = mail.as_str().trim_end_matches('.');
            let (_, domain) = label.rsplit_once('@')?;
            if !domain.contains('.')
                || domain.ends_with(['-', '_'])
                || domain.split('.').any(str::is_empty)
            {
                return None;
            }
            return Some((
                mail.start(),
                mail.start() + label.len(),
                if label.contains(':') { "" } else { "mailto:" },
            ));
        }
        let prefix = if matched.name("www").is_some() {
            "http://"
        } else {
            ""
        };
        let url = matched.name("url").or_else(|| matched.name("www"))?;
        let label = autolink_path(url.as_str());
        let authority = label.split_once("://").map_or(label, |(_, tail)| tail);
        let host = authority.split(['/', '?', '#', ':']).next()?;
        let mut segments = host.rsplit('.');
        if !host.contains('.')
            || !segments.by_ref().take(2).all(|part| !part.contains('_'))
            || !host.split('.').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            })
        {
            return None;
        }
        Some((url.start(), url.start() + label.len(), prefix))
    })
}

fn autolink_path(text: &str) -> &str {
    let (mut open, mut closed) = (0, 0);
    for byte in text.bytes() {
        open += usize::from(byte == b'(');
        closed += usize::from(byte == b')');
    }
    let mut end = text.len();
    while let Some(byte) = text.as_bytes()[..end].last() {
        match byte {
            b'?' | b'!' | b'.' | b',' | b':' | b'*' | b'_' | b'~' => end -= 1,
            b')' if closed > open => {
                closed -= 1;
                end -= 1;
            }
            b';' => {
                if let Some((head, entity)) = text[..end - 1].rsplit_once('&')
                    && !entity.is_empty()
                    && entity.bytes().all(|byte| byte.is_ascii_alphanumeric())
                {
                    end = head.len();
                }
                break;
            }
            _ => break,
        }
    }
    &text[..end]
}

fn inline_link(text: &str) -> Option<(String, String, &str)> {
    let (label, rest) = bracketed(text, '[', ']')?;
    let rest = rest.strip_prefix('(')?.trim_start();
    let (destination, rest) = if rest.starts_with('<') {
        let (value, rest) = bracketed(rest, '<', '>')?;
        (!value.contains(['<', '\n'])).then_some((value, rest))?
    } else {
        unwrapped_destination(rest)?
    };
    let trimmed = rest.trim_start();
    let suffix = if let Some(suffix) = trimmed.strip_prefix(')') {
        suffix
    } else {
        if trimmed.len() == rest.len() {
            return None;
        }
        let start = trimmed.chars().next()?;
        let end = match start {
            '"' | '\'' => start,
            '(' => ')',
            _ => return None,
        };
        let (_, after_title) = bracketed(trimmed, start, end)?;
        after_title.trim_start().strip_prefix(')')?
    };
    Some((
        unescape_punctuation(label),
        unescape_punctuation(destination),
        suffix,
    ))
}

fn bracketed(text: &str, open: char, close: char) -> Option<(&str, &str)> {
    let text = text.strip_prefix(open)?;
    let mut nesting = 0;
    for (index, character) in unescaped_chars(text) {
        if character == close && nesting == 0 {
            return Some((&text[..index], &text[index + 1..]));
        }
        if character == open {
            nesting += 1;
        } else if character == close {
            nesting -= 1;
        }
    }
    None
}

fn unwrapped_destination(text: &str) -> Option<(&str, &str)> {
    let mut nesting = 0;
    for (index, character) in unescaped_chars(text) {
        match character {
            '(' => nesting += 1,
            ')' if nesting > 0 => nesting -= 1,
            character if character == ')' || character.is_whitespace() => {
                return (nesting == 0).then_some((&text[..index], &text[index..]));
            }
            '<' | '>' => return None,
            _ => {}
        }
    }
    None
}

fn unescaped_chars(text: &str) -> impl Iterator<Item = (usize, char)> {
    let mut escaped = false;
    text.char_indices().filter(move |&(_, character)| {
        let skip = escaped && character.is_ascii_punctuation();
        escaped = character == '\\' && !skip;
        !skip
    })
}

fn unescape_punctuation(text: &str) -> String {
    let mut chars = text.chars().peekable();
    let mut decoded = String::new();
    while let Some(character) = chars.next() {
        if character == '\\' && chars.peek().is_some_and(char::is_ascii_punctuation) {
            decoded.push(chars.next().unwrap());
        } else {
            decoded.push(character);
        }
    }
    decoded
}

fn delimited<'a>(text: &'a str, marker: &str) -> Option<(&'a str, &'a str)> {
    let rest = text.strip_prefix(marker)?;
    let (inner, suffix) = rest.split_once(marker)?;
    (!inner.is_empty() && inner.trim() == inner).then_some((inner, suffix))
}

fn starts_block(lines: &[Line<'_>], index: usize) -> bool {
    let text = lines[index].text;
    fence_marker(text).is_some()
        || heading(text).is_some()
        || image(text.trim()).is_some()
        || is_rule(text)
        || list_marker(text).is_some_and(|marker| marker.start.is_none_or(|start| start == 1))
        || quote_text(text).is_some()
        || table_start(lines, index)
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let text = trimmed_block(line)?;
    let level = text.bytes().take_while(|byte| *byte == b'#').count();
    let tail = text.get(level..)?;
    if !(1..=6).contains(&level) || (!tail.is_empty() && !tail.starts_with([' ', '\t'])) {
        return None;
    }
    let label = tail.trim();
    let without_closing = label.trim_end_matches('#');
    let label = if without_closing.ends_with([' ', '\t']) || without_closing.is_empty() {
        without_closing.trim_end()
    } else {
        label
    };
    Some((level, label))
}

fn is_rule(line: &str) -> bool {
    let Some(text) = trimmed_block(line) else {
        return false;
    };
    let mut markers = text
        .chars()
        .filter(|character| !character.is_ascii_whitespace());
    let Some(first @ ('-' | '*' | '_')) = markers.next() else {
        return false;
    };
    let mut count = 1;
    for marker in markers {
        if marker != first {
            return false;
        }
        count += 1;
    }
    count >= 3
}

fn image(line: &str) -> Option<(String, String)> {
    let (alt, source, rest) = inline_link(line.strip_prefix('!')?)?;
    rest.is_empty().then_some((alt, source))
}

fn table_cells(line: &str) -> Vec<&str> {
    let text = line.trim();
    let text = text.strip_prefix('|').unwrap_or(text);
    let mut cells = Vec::new();
    let mut start = 0;
    let mut escaped = false;
    for (index, character) in text.char_indices() {
        if character == '|' && !escaped {
            cells.push(text[start..index].trim());
            start = index + 1;
        }
        escaped = character == '\\' && !escaped;
    }
    if start < text.len() || cells.is_empty() {
        cells.push(text[start..].trim());
    }
    cells
}

fn is_table_separator(line: &str) -> bool {
    let cells = table_cells(line);
    !cells.is_empty()
        && cells.iter().all(|cell| {
            let cell = cell.trim_matches(':');
            cell.len() >= 3 && cell.chars().all(|character| character == '-')
        })
}

fn internal_note_id(target: &str) -> Option<String> {
    let path = target.split('#').next().unwrap_or(target);
    path.strip_prefix("/notes/")
        .map(|id| id.trim_end_matches('/').to_owned())
}

pub(super) fn relative_source(source_file: &str, path: &str) -> String {
    let directory = source_file
        .rsplit_once('/')
        .map_or("", |(parent, _)| parent);
    let mut segments = Vec::new();
    for part in directory.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            _ => segments.push(part),
        }
    }
    segments.join("/")
}

#[cfg(test)]
mod tests {
    use super::{Block, Inline, list_marker_label, parse, parse_inline, relative_source};

    #[test]
    fn parses_reader_structures_and_links() {
        let blocks = parse(
            "# Hello\n\nRead **bold**, [[note-two|Note two]], and [docs](https://example.com).\n\n- One\n- Two\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n```rust\nfn main() {}\n```\n\n![Map](/content-assets/map.png)",
        );
        assert!(matches!(&blocks[0], Block::Heading { id, .. } if id == "hello"));
        assert!(
            matches!(&blocks[1], Block::Paragraph(parts) if parts.iter().any(|part| matches!(part, Inline::InternalLink { note_id, .. } if note_id == "note-two")))
        );
        assert!(matches!(&blocks[2], Block::List { start: None, items } if items.len() == 2));
        assert!(matches!(&blocks[3], Block::Table { rows, .. } if rows.len() == 1));
        assert!(matches!(&blocks[4], Block::Code { language, .. } if language == "rust"));
        assert!(matches!(&blocks[5], Block::Image { source, .. } if source.ends_with("map.png")));
    }

    #[test]
    fn reads_unicode_and_preserves_wiki_fragments() {
        let parts = parse_inline("Łódź [[note-a#Section One|pierwszy]], [[note-b|drugi]]");
        assert!(matches!(&parts[0], Inline::Text(text) if text == "Łódź "));
        assert!(
            matches!(&parts[1], Inline::InternalLink { note_id, heading, .. }
            if note_id == "note-a" && heading.as_deref() == Some("section-one"))
        );
        assert!(matches!(&parts[3], Inline::InternalLink { note_id, .. } if note_id == "note-b"));
        assert_eq!(
            relative_source("notes/research/paper.md", "../café.md"),
            "notes/café.md"
        );
    }

    #[test]
    fn recognizes_bare_and_angle_autolinks_without_losing_punctuation() {
        let parts = parse_inline(
            "Visit (https://example.com/search?q=(a)), www.example.org/a_b. \
             Try <https://example.net>, <someone+tag@example.net>, or person_1@example.org.",
        );
        let links = parts.iter().filter_map(|part| match part {
            Inline::Link { label, target, .. } => Some((label.as_str(), target.as_str())),
            _ => None,
        });
        assert_eq!(
            links.collect::<Vec<_>>(),
            [
                (
                    "https://example.com/search?q=(a)",
                    "https://example.com/search?q=(a)"
                ),
                ("www.example.org/a_b", "http://www.example.org/a_b"),
                ("https://example.net", "https://example.net"),
                ("someone+tag@example.net", "mailto:someone+tag@example.net"),
                ("person_1@example.org", "mailto:person_1@example.org"),
            ],
        );
        assert!(parts.contains(&Inline::Text("), ".into())));
        assert!(parts.contains(&Inline::Text(".".into())));
        let invalid = parse_inline("prehttps://example.com https://in_valid.net a@b.c_");
        assert!(
            !invalid
                .iter()
                .any(|part| matches!(part, Inline::Link { .. }))
        );
    }

    #[test]
    fn keeps_balanced_link_targets_and_literal_code_spans() {
        let parts = parse_inline(
            "[Atlas [draft]](Atlas_(working).md#rev \"Open draft\") \
             [space](<with space.md>) [escape](escaped\\).md) \
             `` `https://example.net` ``",
        );
        assert_eq!(
            parts
                .into_iter()
                .filter(|part| !matches!(part, Inline::Text(_)))
                .collect::<Vec<_>>(),
            [
                Inline::Link {
                    label: "Atlas [draft]".into(),
                    target: "Atlas_(working).md#rev".into(),
                    position: None,
                },
                Inline::Link {
                    label: "space".into(),
                    target: "with space.md".into(),
                    position: None,
                },
                Inline::Link {
                    label: "escape".into(),
                    target: "escaped).md".into(),
                    position: None,
                },
                Inline::Code("`https://example.net`".into()),
            ],
        );
        assert_eq!(
            parse("`a\nb`\n\n![Map](<maps/New York (draft).png> \"Map\")"),
            [
                Block::Paragraph(vec![Inline::Code("a b".into())]),
                Block::Image {
                    alt: "Map".into(),
                    source: "maps/New York (draft).png".into()
                },
            ],
        );
    }

    #[test]
    fn preserves_nested_checklists_ordered_starts_and_quote_blocks() {
        let blocks = parse(
            "3. First item\n   - [x] Child\n     continued child\n   - [ ] Another child\n4. Second item\n\n> A quote\n>\n> > Nested quote\n>\n> - Quoted list\n\nEnd\n",
        );
        let Block::List { start, items } = &blocks[0] else {
            panic!("{blocks:?}");
        };
        assert_eq!(*start, Some(3));
        assert_eq!(items.len(), 2);
        let Block::List {
            start: None,
            items: children,
        } = &items[0].blocks[1]
        else {
            panic!("{items:?}");
        };
        assert_eq!(children.len(), 2);
        assert_eq!(children[0].checked, Some(true));
        assert_eq!(children[1].checked, Some(false));
        assert_eq!(
            children[0].blocks,
            [Block::Paragraph(vec![
                Inline::Text("Child".into()),
                Inline::Break,
                Inline::Text("continued child".into())
            ])],
        );
        let Block::Quote(quoted) = &blocks[1] else {
            panic!("{blocks:?}");
        };
        assert!(matches!(
            quoted.as_slice(),
            [Block::Paragraph(_), Block::Quote(_), Block::List { .. }]
        ));
        assert_eq!(list_marker_label(Some(3), 1, None), "4.");
        assert_eq!(list_marker_label(None, 0, Some(false)), "☐");
    }

    #[test]
    fn handles_breaks_setext_escapes_and_gfm_table_cells() {
        let blocks = parse(
            "Section title\n=============\n\nFirst line\nSecond line\\\nThird line\n\n| Key | Value |\n| --- | --- |\n| \\| | ~~old~~ |\n\n~~~rust\nlet value = 2;  \n~~~\n",
        );
        assert!(
            matches!(&blocks[0], Block::Heading { line: 1, level: 1, id, .. } if id == "section-title")
        );
        assert!(
            matches!(&blocks[1], Block::Paragraph(parts) if parts.iter().filter(|item| matches!(item, Inline::Break)).count() == 2
            && !parts.contains(&Inline::Text("Second line\\".into())))
        );
        assert!(
            matches!(&blocks[2], Block::Table { rows, .. } if rows == &vec![vec![vec![Inline::Text("|".into())], vec![Inline::Strike("old".into())]]])
        );
        assert!(
            matches!(&blocks[3], Block::Code { language, code } if language == "rust" && code == "let value = 2;  ")
        );
        let content = parse_inline("snake_case_id __strong__ _emphasis_ \\*");
        assert!(content.contains(&Inline::Strong("strong".into())));
        assert!(content.contains(&Inline::Emphasis("emphasis".into())));
        assert!(content.contains(&Inline::Text("*".into())));
    }
}

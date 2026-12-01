mod footnotes;
mod references;

use std::sync::LazyLock;

use castle_runtime::github_slug;
use footnotes::Footnotes;
use references::References;
use regex::Regex;

const MAX_CONTAINER_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Block<Parts = Vec<Inline>> {
    Heading {
        line: usize,
        level: usize,
        text: String,
        id: String,
        parts: Parts,
    },
    Paragraph(Parts),
    List {
        start: Option<usize>,
        items: Vec<ListItem<Parts>>,
    },
    Quote(Vec<Block<Parts>>),
    Code {
        language: String,
        code: String,
    },
    Table {
        headers: Vec<Parts>,
        rows: Vec<Vec<Parts>>,
    },
    Image {
        alt: String,
        source: String,
    },
    Footnotes(Vec<Footnote<Parts>>),
    Rule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ListItem<Parts = Vec<Inline>> {
    pub(super) checked: Option<bool>,
    pub(super) blocks: Vec<Block<Parts>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Footnote<Parts = Vec<Inline>> {
    pub(super) number: usize,
    pub(super) references: usize,
    pub(super) blocks: Vec<Block<Parts>>,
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
    Strong(Vec<Inline>),
    Emphasis(Vec<Inline>),
    Strike(Vec<Inline>),
    Code(String),
    Break,
    FootnoteReference {
        number: usize,
        occurrence: usize,
    },
    Image {
        alt: String,
        source: String,
    },
    Link {
        label: Vec<Inline>,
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
    let mut definitions = Definitions::default();
    let mut blocks = parse_lines(&lines, MAX_CONTAINER_DEPTH, &mut definitions)
        .into_iter()
        .map(|block| materialize(block, &mut definitions))
        .collect::<Vec<_>>();
    let mut footnotes = Vec::new();
    while let Some(label) = definitions.footnotes.order.get(footnotes.len()).cloned() {
        let body = definitions
            .footnotes
            .source
            .remove(&label)
            .unwrap_or_default();
        let note = body
            .into_iter()
            .map(|block| materialize(block, &mut definitions))
            .collect();
        footnotes.push(note);
    }
    if !footnotes.is_empty() {
        blocks.push(Block::Footnotes(
            footnotes
                .into_iter()
                .enumerate()
                .map(|(index, blocks)| Footnote {
                    number: index + 1,
                    references: definitions
                        .footnotes
                        .count(&definitions.footnotes.order[index]),
                    blocks,
                })
                .collect(),
        ));
    }
    blocks
}

type SourceBlock<'a> = Block<Vec<Line<'a>>>;

#[derive(Default)]
struct Definitions<'a> {
    references: References,
    footnotes: Footnotes<'a>,
}

fn parse_lines<'a>(
    lines: &[Line<'a>],
    depth: usize,
    definitions: &mut Definitions<'a>,
) -> Vec<SourceBlock<'a>> {
    if depth == 0 {
        return vec![Block::Paragraph(lines.to_vec())];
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
        } else if let Some((label, body, consumed)) = footnotes::definition(&lines[index..]) {
            let first = !definitions.footnotes.source.contains_key(&label);
            if first {
                definitions
                    .footnotes
                    .source
                    .insert(label.clone(), Vec::new());
            }
            let blocks = parse_lines(&body, depth - 1, definitions);
            if first {
                definitions.footnotes.source.insert(label, blocks);
            }
            index += consumed;
            continue;
        } else if let Some(consumed) = definitions.references.read_definition(&lines[index..]) {
            index += consumed;
            continue;
        } else if let Some((level, title)) = heading(text) {
            index += 1;
            let title_line = line.with_text(title);
            heading_block(line.number, level, title.to_owned(), vec![title_line])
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
            parse_list(lines, &mut index, marker, depth - 1, definitions)
        } else if quote_text(text).is_some() {
            let mut quoted = Vec::new();
            while let Some(next) = lines.get(index).copied() {
                let Some(content) = quote_text(next.text) else {
                    break;
                };
                quoted.push(next.with_text(content));
                index += 1;
            }
            Block::Quote(parse_lines(&quoted, depth - 1, definitions))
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
                heading_block(line.number, level, title, paragraph)
            } else {
                Block::Paragraph(paragraph)
            }
        };
        blocks.push(block);
    }
    blocks
}

fn materialize(block: SourceBlock<'_>, definitions: &mut Definitions<'_>) -> Block {
    match block {
        Block::Heading {
            line,
            level,
            text,
            id,
            parts: source,
        } => Block::Heading {
            line,
            level,
            text,
            id,
            parts: paragraph_parts(source, definitions),
        },
        Block::Paragraph(source) => Block::Paragraph(paragraph_parts(source, definitions)),
        Block::List { start, items } => Block::List {
            start,
            items: items
                .into_iter()
                .map(|item| ListItem {
                    checked: item.checked,
                    blocks: item
                        .blocks
                        .into_iter()
                        .map(|block| materialize(block, definitions))
                        .collect(),
                })
                .collect(),
        },
        Block::Quote(blocks) => Block::Quote(
            blocks
                .into_iter()
                .map(|block| materialize(block, definitions))
                .collect(),
        ),
        Block::Table { headers, rows } => Block::Table {
            headers: headers
                .into_iter()
                .map(|lines| paragraph_parts(lines, definitions))
                .collect(),
            rows: rows
                .into_iter()
                .map(|row| {
                    row.into_iter()
                        .map(|lines| paragraph_parts(lines, definitions))
                        .collect()
                })
                .collect(),
        },
        Block::Code { language, code } => Block::Code { language, code },
        Block::Image { alt, source } => Block::Image { alt, source },
        Block::Footnotes(notes) => Block::Footnotes(
            notes
                .into_iter()
                .map(|note| Footnote {
                    number: note.number,
                    references: note.references,
                    blocks: note
                        .blocks
                        .into_iter()
                        .map(|block| materialize(block, definitions))
                        .collect(),
                })
                .collect(),
        ),
        Block::Rule => Block::Rule,
    }
}

fn paragraph_parts(lines: Vec<Line<'_>>, definitions: &mut Definitions<'_>) -> Vec<Inline> {
    if let [line] = lines.as_slice() {
        return parse_inline_at(line.text, |offset| line.link_position(offset), definitions);
    }
    let mut text = String::new();
    let mut starts = Vec::new();
    for line in lines {
        if !starts.is_empty() {
            text.push('\n');
        }
        starts.push((text.len(), line));
        text.push_str(line.text);
    }
    parse_inline_at(
        &text,
        |offset| {
            let index = starts.partition_point(|(start, _)| *start <= offset);
            let (start, line) = starts[index.checked_sub(1)?];
            line.link_position(offset - start)
        },
        definitions,
    )
}

fn heading_block(line: usize, level: usize, text: String, parts: Vec<Line<'_>>) -> SourceBlock<'_> {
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
    let padding = if (1..=4).contains(&whitespace) {
        whitespace
    } else {
        1
    };
    Some(ListMarker {
        delimiter,
        start,
        indent,
        content_indent: indent + digits + 1 + padding,
        text: tail.get(padding..).unwrap_or_default(),
    })
}

fn parse_list<'a>(
    lines: &[Line<'a>],
    index: &mut usize,
    first: ListMarker<'_>,
    depth: usize,
    definitions: &mut Definitions<'a>,
) -> SourceBlock<'a> {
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
            blocks: parse_lines(&item, depth, definitions),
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

fn parse_table_row(line: Line<'_>) -> Vec<Vec<Line<'_>>> {
    table_cells(line.text)
        .into_iter()
        .map(|cell| vec![line.with_text(cell)])
        .collect()
}

#[cfg(test)]
fn parse_inline(text: &str) -> Vec<Inline> {
    parse_inline_at(text, |_| None, &mut Definitions::default())
}

fn parse_inline_at(
    text: &str,
    position: impl Fn(usize) -> Option<LinkPosition>,
    definitions: &mut Definitions<'_>,
) -> Vec<Inline> {
    parse_inline_tokens(text, &position, true, definitions)
}

fn parse_inline_tokens(
    text: &str,
    position: &dyn Fn(usize) -> Option<LinkPosition>,
    links: bool,
    definitions: &mut Definitions<'_>,
) -> Vec<Inline> {
    let mut result = Vec::new();
    let mut remaining = text;
    let mut autolinks = bare_autolinks(text).filter(|_| links).peekable();
    while !remaining.is_empty() {
        let offset = text.len() - remaining.len();
        while autolinks
            .peek()
            .is_some_and(|(start, _, _)| *start < offset)
        {
            autolinks.next();
        }
        if let Some((_, end, prefix)) = autolinks.next_if(|(start, _, _)| *start == offset) {
            result.push(link(&text[offset..end], prefix).into());
            remaining = &text[end..];
            continue;
        }
        if let Some(rest) = remaining
            .strip_prefix('\n')
            .or_else(|| remaining.strip_prefix("\\\n"))
        {
            result.push(Inline::Break.into());
            remaining = rest;
            continue;
        }
        if let Some(rest) = remaining.strip_prefix('\\')
            && let Some(character) = rest.chars().next().filter(char::is_ascii_punctuation)
        {
            result.push(Inline::Text(character.to_string()).into());
            remaining = &rest[character.len_utf8()..];
            continue;
        }
        if let Some((alt, source, rest)) = remaining
            .strip_prefix('!')
            .and_then(|text| inline_link(text).or_else(|| definitions.references.link(text)))
        {
            result.push(
                Inline::Image {
                    alt: unescape_punctuation(alt),
                    source,
                }
                .into(),
            );
            remaining = rest;
            continue;
        }
        if links
            && let Some(rest) = remaining.strip_prefix("[[")
            && let Some(end) = rest.find("]]")
        {
            let raw = &rest[..end];
            let (target, label) = raw.split_once('|').unwrap_or((raw, raw));
            result.push(
                Inline::InternalLink {
                    label: label.trim().to_owned(),
                    note_id: target.split('#').next().unwrap_or(target).trim().to_owned(),
                    heading: target
                        .split_once('#')
                        .map(|(_, heading)| github_slug(heading)),
                }
                .into(),
            );
            remaining = &rest[end + 2..];
            continue;
        }
        if remaining.starts_with('`') {
            let run = remaining.bytes().take_while(|byte| *byte == b'`').count();
            if let Some((code, rest)) = code_span(remaining, run) {
                result.push(Inline::Code(code).into());
                remaining = rest;
            } else {
                result.push(Inline::Text(remaining[..run].to_owned()).into());
                remaining = &remaining[run..];
            }
            continue;
        }
        if links && let Some((autolink, rest)) = angle_autolink(remaining) {
            result.push(autolink.into());
            remaining = rest;
            continue;
        }
        if links
            && let Some((label, target, rest)) =
                inline_link(remaining).or_else(|| definitions.references.link(remaining))
        {
            let link = if let Some(note_id) = internal_note_id(&target) {
                Inline::InternalLink {
                    label: unescape_punctuation(label),
                    note_id,
                    heading: target
                        .split_once('#')
                        .map(|(_, heading)| heading.to_owned()),
                }
            } else {
                Inline::Link {
                    label: parse_inline_tokens(label, &|_| None, false, definitions),
                    target,
                    position: position(offset),
                }
            };
            result.push(link.into());
            remaining = rest;
            continue;
        }
        if links
            && let Some((label, rest)) = footnotes::label(remaining)
            && let Some((number, occurrence)) = definitions.footnotes.call(label)
        {
            result.push(Inline::FootnoteReference { number, occurrence }.into());
            remaining = rest;
            continue;
        }
        if let Some(delimiter) = Delimiter::at(text, offset) {
            result.push(InlineToken::Delimiter(delimiter));
            remaining = &remaining[delimiter.count..];
            continue;
        }

        let advance = remaining.chars().next().unwrap().len_utf8();
        let next_syntax = remaining[advance..]
            .find(['`', '[', '!', '*', '_', '~', '\\', '\n', '<'])
            .map_or(remaining.len(), |offset| offset + advance);
        let next = autolinks.peek().map_or(next_syntax, |(start, _, _)| {
            (*start - offset).min(next_syntax)
        });
        result.push(Inline::Text(remaining[..next].to_owned()).into());
        remaining = &remaining[next..];
    }
    format_delimiters(result)
}

#[derive(Clone, Copy)]
struct Delimiter {
    marker: u8,
    count: usize,
    original_count: usize,
    opens: bool,
    closes: bool,
}

impl Delimiter {
    fn at(text: &str, offset: usize) -> Option<Self> {
        let marker = text.as_bytes()[offset];
        if !matches!(marker, b'*' | b'_' | b'~') {
            return None;
        }
        let count = text[offset..]
            .bytes()
            .take_while(|byte| *byte == marker)
            .count();
        let before = text[..offset].chars().next_back();
        let after = text[offset + count..].chars().next();
        let before_space = before.is_none_or(char::is_whitespace);
        let after_space = after.is_none_or(char::is_whitespace);
        let before_punctuation = before.is_some_and(markdown_punctuation);
        let after_punctuation = after.is_some_and(markdown_punctuation);
        let left = !after_space && (!after_punctuation || before_space || before_punctuation);
        let right = !before_space && (!before_punctuation || after_space || after_punctuation);
        let (opens, closes) = match marker {
            b'_' => (
                left && (!right || before_punctuation),
                right && (!left || after_punctuation),
            ),
            b'~' if count > 2 => (false, false),
            _ => (left, right),
        };
        Some(Self {
            marker,
            count,
            original_count: count,
            opens,
            closes,
        })
    }

    fn match_width(self, closing: Self) -> Option<usize> {
        if self.marker != closing.marker {
            return None;
        }
        if self.marker == b'~' {
            return (self.count == closing.count).then_some(self.count);
        }
        let left = self.original_count;
        let right = closing.original_count;
        if (self.closes || closing.opens)
            && (left + right).is_multiple_of(3)
            && (!left.is_multiple_of(3) || !right.is_multiple_of(3))
        {
            return None;
        }
        Some(self.count.min(closing.count).min(2))
    }
}

fn markdown_punctuation(character: char) -> bool {
    static PUNCTUATION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\p{P}$").unwrap());
    if character.is_ascii() {
        character.is_ascii_punctuation()
    } else {
        PUNCTUATION.is_match(character.encode_utf8(&mut [0; 4]))
    }
}

enum InlineToken {
    Content(Inline, u8),
    Delimiter(Delimiter),
}

impl From<Inline> for InlineToken {
    fn from(inline: Inline) -> Self {
        Self::Content(inline, 0)
    }
}

impl InlineToken {
    fn into_inline(self) -> Inline {
        match self {
            Self::Content(inline, _) => inline,
            Self::Delimiter(run) => {
                Inline::Text(char::from(run.marker).to_string().repeat(run.count))
            }
        }
    }
}

fn format_delimiters(tokens: Vec<InlineToken>) -> Vec<Inline> {
    const MAX_FORMAT_DEPTH: u8 = 32;
    let mut output = Vec::new();
    let mut openers: Vec<(usize, Delimiter)> = Vec::new();
    for token in tokens {
        let InlineToken::Delimiter(mut closing) = token else {
            output.push(token);
            continue;
        };
        while closing.closes && closing.count > 0 {
            let Some((index, width)) =
                openers
                    .iter()
                    .enumerate()
                    .rev()
                    .find_map(|(index, (_, opener))| {
                        opener.match_width(closing).map(|width| (index, width))
                    })
            else {
                break;
            };
            let (start, mut opening) = openers[index];
            openers.truncate(index);
            let contents = output.split_off(start + 1);
            opening.count -= width;
            closing.count -= width;
            output.pop();
            if opening.count > 0 {
                openers.push((start, opening));
                output.push(InlineToken::Delimiter(opening));
            }
            let depth = contents
                .iter()
                .filter_map(|token| match token {
                    InlineToken::Content(_, depth) => Some(*depth),
                    InlineToken::Delimiter(_) => None,
                })
                .max()
                .unwrap_or(0);
            if depth >= MAX_FORMAT_DEPTH {
                output.extend(contents);
                continue;
            }
            let parts = contents.into_iter().map(InlineToken::into_inline).collect();
            let group = match (opening.marker, width) {
                (b'~', _) => Inline::Strike(parts),
                (_, 2) => Inline::Strong(parts),
                _ => Inline::Emphasis(parts),
            };
            output.push(InlineToken::Content(group, depth + 1));
        }
        if closing.count > 0 {
            if closing.opens {
                openers.push((output.len(), closing));
            }
            output.push(InlineToken::Delimiter(closing));
        }
    }
    output.into_iter().map(InlineToken::into_inline).collect()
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
        label: vec![Inline::Text(label.to_owned())],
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

fn inline_link(text: &str) -> Option<(&str, String, &str)> {
    let (label, rest) = bracketed(text, '[', ']')?;
    let rest = rest.strip_prefix('(')?.trim_start();
    let (destination, rest) = link_destination(rest)?;
    let trimmed = rest.trim_start();
    let suffix = if let Some(suffix) = trimmed.strip_prefix(')') {
        suffix
    } else {
        if trimmed.len() == rest.len() {
            return None;
        }
        link_title(trimmed)?.trim_start().strip_prefix(')')?
    };
    Some((label, unescape_punctuation(destination), suffix))
}

fn link_destination(text: &str) -> Option<(&str, &str)> {
    if text.starts_with('<') {
        let (value, rest) = bracketed(text, '<', '>')?;
        (!value.contains(['<', '\n'])).then_some((value, rest))
    } else {
        unwrapped_destination(text)
    }
}

fn link_title(text: &str) -> Option<&str> {
    let start = text.chars().next()?;
    let end = title_closer(start)?;
    bracketed(text, start, end).map(|(_, rest)| rest)
}

fn title_closer(open: char) -> Option<char> {
    match open {
        '"' | '\'' => Some(open),
        '(' => Some(')'),
        _ => None,
    }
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
    (nesting == 0).then_some((text, ""))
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

fn starts_block(lines: &[Line<'_>], index: usize) -> bool {
    let text = lines[index].text;
    fence_marker(text).is_some()
        || heading(text).is_some()
        || image(text.trim()).is_some()
        || is_rule(text)
        || list_marker(text).is_some_and(|marker| marker.start.is_none_or(|start| start == 1))
        || quote_text(text).is_some()
        || footnotes::starts_definition(text)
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
    rest.is_empty().then(|| (unescape_punctuation(alt), source))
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
    fn numbers_footnotes_by_first_use_and_retains_each_return_position() {
        let blocks = parse(concat!(
            "First[^Long], then [^short], then [^LONG] again. Unknown[^missing].\n\n",
            "[^short]: A short note.\n\n",
            "[^long]: First paragraph referencing [^nested].\n\n",
            "    - A list inside the footnote\n\n",
            "[^unused]: An unreferenced note.\n\n",
            "[^nested]: Nested footnote, pointing back to [^long].\n",
        ));
        let [Block::Paragraph(parts), Block::Footnotes(notes)] = blocks.as_slice() else {
            panic!("expected article and footnotes: {blocks:?}");
        };
        let references = parts
            .iter()
            .filter_map(|part| match part {
                Inline::FootnoteReference { number, occurrence } => Some((*number, *occurrence)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(references, [(1, 1), (2, 1), (1, 2)]);
        assert!(
            parts
                .iter()
                .any(|part| matches!(part, Inline::Text(text) if text.contains("[^missing]")))
        );
        assert_eq!(
            notes
                .iter()
                .map(|note| (note.number, note.references))
                .collect::<Vec<_>>(),
            [(1, 3), (2, 1), (3, 1)]
        );
        assert!(matches!(
            notes[0].blocks.as_slice(),
            [Block::Paragraph(_), Block::List { .. }]
        ));
        assert!(
            matches!(&notes[2].blocks[0], Block::Paragraph(parts) if parts.contains(&Inline::FootnoteReference { number: 1, occurrence: 3 }))
        );
    }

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
            Inline::Link { label, target, .. } => match label.as_slice() {
                [Inline::Text(label)] => Some((label.as_str(), target.as_str())),
                _ => None,
            },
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
                    label: vec![
                        Inline::Text("Atlas ".into()),
                        Inline::Text("[draft]".into())
                    ],
                    target: "Atlas_(working).md#rev".into(),
                    position: None,
                },
                Inline::Link {
                    label: vec![Inline::Text("space".into())],
                    target: "with space.md".into(),
                    position: None,
                },
                Inline::Link {
                    label: vec![Inline::Text("escape".into())],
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
    fn formats_nested_spans_links_and_images_without_consuming_code_markers() {
        let parts = parse_inline("**Bold *[link](note_(draft).md)*** ~old~ *`not*italic`*");
        assert_eq!(
            parts,
            [
                Inline::Strong(vec![
                    Inline::Text("Bold ".into()),
                    Inline::Emphasis(vec![Inline::Link {
                        label: vec![Inline::Text("link".into())],
                        target: "note_(draft).md".into(),
                        position: None,
                    }]),
                ]),
                Inline::Text(" ".into()),
                Inline::Strike(vec![Inline::Text("old".into())]),
                Inline::Text(" ".into()),
                Inline::Emphasis(vec![Inline::Code("not*italic".into())]),
            ],
        );
        assert_eq!(
            parse_inline(
                "See ![Map](<maps/New York.png>) and [![Plan](plan.png) **draft**](note.md)."
            ),
            [
                Inline::Text("See ".into()),
                Inline::Image {
                    alt: "Map".into(),
                    source: "maps/New York.png".into()
                },
                Inline::Text(" and ".into()),
                Inline::Link {
                    label: vec![
                        Inline::Image {
                            alt: "Plan".into(),
                            source: "plan.png".into()
                        },
                        Inline::Text(" ".into()),
                        Inline::Strong(vec![Inline::Text("draft".into())]),
                    ],
                    target: "note.md".into(),
                    position: None,
                },
                Inline::Text(".".into()),
            ],
        );
        assert_eq!(
            parse_inline(r"\*literal* ***both***"),
            [
                Inline::Text("*".into()),
                Inline::Text("literal".into()),
                Inline::Text("*".into()),
                Inline::Text(" ".into()),
                Inline::Emphasis(vec![Inline::Strong(vec![Inline::Text("both".into())])]),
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
            matches!(&blocks[2], Block::Table { rows, .. } if rows == &vec![vec![vec![Inline::Text("|".into())], vec![Inline::Strike(vec![Inline::Text("old".into())])]]])
        );
        assert!(
            matches!(&blocks[3], Block::Code { language, code } if language == "rust" && code == "let value = 2;  ")
        );
        let content = parse_inline("snake_case_id __strong__ _emphasis_ \\*");
        assert!(content.contains(&Inline::Strong(vec![Inline::Text("strong".into())])));
        assert!(content.contains(&Inline::Emphasis(vec![Inline::Text("emphasis".into())])));
        assert!(content.contains(&Inline::Text("*".into())));
    }
    #[test]
    fn resolves_reference_links_and_images_across_blocks() {
        let blocks = parse(
            "See [**guide**][PLAN   ID], [STRASSE][], [map], or [listed].\n![Map][map]\n\n\
             > [Plan id]: <Planning notes.md#Start> \"Read the plan\"\n\n\
             - [listed]: /tasks\n\n\
             [Straße]: /library\n[map]:\n  <assets/City map.png>\n  'City\n  map'\n\
             [plan id]: /ignored\n",
        );
        let Block::Paragraph(parts) = &blocks[0] else {
            panic!("expected reference paragraph");
        };
        let links = parts
            .iter()
            .filter_map(|part| match part {
                Inline::Link {
                    label,
                    target,
                    position,
                } => Some((label, target.as_str(), *position)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(links.len(), 4);
        assert_eq!(
            links[0].0,
            &vec![Inline::Strong(vec![Inline::Text("guide".into())])]
        );
        assert_eq!(links[0].1, "Planning notes.md#Start");
        assert_eq!(
            links[0].2,
            super::LinkPosition::from_anchor("link-occurrence-1-5")
        );
        assert_eq!(links[1].1, "/library");
        assert_eq!(links[2].1, "assets/City map.png");
        assert_eq!(links[3].1, "/tasks");
        assert!(parts.iter().any(|part| matches!(
            part, Inline::Image { alt, source } if alt == "Map" && source == "assets/City map.png"
        )));
        assert!(matches!(&blocks[1], Block::Quote(children) if children.is_empty()));
        assert!(matches!(&blocks[2], Block::List { items, .. } if items[0].blocks.is_empty()));
        assert_eq!(blocks.len(), 3);
    }

    #[test]
    fn keeps_unresolved_references_and_definition_like_code_as_text() {
        let blocks = parse(
            "Paragraph begins\n[interrupt]: /not-a-definition\n\n\
             ```md\n[code]: /not-a-definition\n```\n\n\
             [Known][missing], [Interrupt], [Code], and [Line\nbreak].\n\n\
             [known]: /shortcut\n[Line\n break]: (/destination)\n",
        );
        assert!(
            matches!(&blocks[1], Block::Code { code, .. } if code == "[code]: /not-a-definition")
        );
        let Block::Paragraph(parts) = &blocks[2] else {
            panic!("expected paragraph");
        };
        let targets = parts
            .iter()
            .filter_map(|part| match part {
                Inline::Link { target, .. } => Some(target.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(targets, ["(/destination)"]);
        assert_eq!(blocks.len(), 3);
    }
}

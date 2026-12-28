//! Match positions are byte offsets in rendered Markdown. Build the readable
//! version of each paragraph once, retaining the extent of every link label.

use std::{collections::HashMap, ops::Range, sync::LazyLock};

use super::{MARKDOWN_LINK_PATTERN, clean_inline_markdown};

// A list item often has no terminal punctuation. Keep its context local
// instead of copying the entire list into every occurrence.
static PARAGRAPH_START: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"(?m)^[ \t]*(?:$|(?:[-*+]|[0-9]{1,9}[.)])[ \t])").unwrap());

#[derive(Default)]
pub(super) struct Paragraph {
    end: usize,
    text: String,
    labels: HashMap<usize, Range<usize>>,
    boundaries: Vec<usize>,
}

impl Paragraph {
    pub(super) fn sentence(&mut self, source: &str, link: regex::Match<'_>) -> String {
        if link.start() >= self.end {
            // Link offsets are ordered. Advance from the last boundary,
            // skipping any intervening paragraphs without a resolved link.
            let from = self.end;
            let mut start = from;
            self.end = source.len();
            for boundary in PARAGRAPH_START.find_iter(&source[from..]) {
                let at = from + boundary.start();
                if at >= link.end() {
                    self.end = at;
                    break;
                }
                if at <= link.start() {
                    start = at;
                }
            }
            self.render(&source[start..self.end], start);
        }
        let Some(label) = self.labels.get(&link.start()) else {
            return clean_inline_markdown(link.as_str());
        };
        // Punctuation in this label belongs to the link, even for "Dr. A".
        let before = self.boundaries.partition_point(|&end| end <= label.start);
        let after = self.boundaries.partition_point(|&end| end <= label.end);
        let start = self.boundaries[..before].last().copied().unwrap_or(0);
        let end = self
            .boundaries
            .get(after)
            .copied()
            .unwrap_or(self.text.len());
        self.text[start..end].trim().to_owned()
    }

    fn render(&mut self, source: &str, offset: usize) {
        self.text.clear();
        self.labels.clear();
        self.boundaries.clear();
        let mut copied = 0;
        for link in MARKDOWN_LINK_PATTERN.find_iter(source) {
            let prefix = &source[copied..link.start()];
            self.append(prefix.strip_suffix('!').unwrap_or(prefix));
            let start = self.text.len();
            let label = link.as_str()[1..].split_once("](").unwrap().0;
            self.append(label);
            self.labels
                .insert(offset + link.start(), start..self.text.len());
            copied = link.end();
        }
        self.append(&source[copied..]);
        self.boundaries.extend(
            self.text
                .match_indices(['.', '!', '?', '。', '！', '？'])
                .map(|(i, punctuation)| i + punctuation.len()),
        );
    }

    fn append(&mut self, fragment: &str) {
        if fragment.is_empty() {
            return;
        }
        // clean_inline_markdown trims its input. Preserve spacing on either
        // side of the label without adding spaces before punctuation.
        if fragment.starts_with(char::is_whitespace) && !self.text.ends_with(' ') {
            self.text.push(' ');
        }
        let cleaned = clean_inline_markdown(fragment);
        for (i, word) in cleaned.split_whitespace().enumerate() {
            if i != 0 {
                self.text.push(' ');
            }
            self.text.push_str(word);
        }
        if fragment.ends_with(char::is_whitespace) && !self.text.ends_with(' ') {
            self.text.push(' ');
        }
    }
}

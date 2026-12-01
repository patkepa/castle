use std::collections::HashMap;

use unicase::UniCase;

use super::{Line, SourceBlock, leading_spaces, starts_block, trimmed_block, unescaped_chars};

type Label = UniCase<String>;

#[derive(Default)]
pub(super) struct Footnotes<'a> {
    pub(super) source: HashMap<Label, Vec<SourceBlock<'a>>>,
    called: HashMap<Label, (usize, usize)>,
    pub(super) order: Vec<Label>,
}

impl Footnotes<'_> {
    pub(super) fn call(&mut self, label: Label) -> Option<(usize, usize)> {
        if let Some((number, count)) = self.called.get_mut(&label) {
            *count += 1;
            return Some((*number, *count));
        }
        if !self.source.contains_key(&label) {
            return None;
        }
        let number = self.order.len() + 1;
        self.order.push(label.clone());
        self.called.insert(label, (number, 1));
        Some((number, 1))
    }

    pub(super) fn count(&self, label: &Label) -> usize {
        self.called[label].1
    }
}

pub(super) fn label(text: &str) -> Option<(Label, &str)> {
    let text = text.strip_prefix("[^")?;
    for (index, ch) in unescaped_chars(text) {
        match ch {
            ']' => {
                let name = &text[..index];
                return (!name.is_empty() && name.chars().take(1000).count() < 1000)
                    .then(|| (UniCase::new(name.to_owned()), &text[index + 1..]));
            }
            '[' | ' ' | '\t' | '\r' | '\n' => return None,
            _ => {}
        }
    }
    None
}

pub(super) fn starts_definition(text: &str) -> bool {
    trimmed_block(text)
        .and_then(label)
        .is_some_and(|(_, rest)| rest.starts_with(':'))
}

pub(super) fn definition<'a>(lines: &[Line<'a>]) -> Option<(Label, Vec<Line<'a>>, usize)> {
    let first = lines.first().copied()?;
    let (label, rest) = label(trimmed_block(first.text)?)?;
    let first_text = rest.strip_prefix(':')?.trim_start_matches([' ', '\t']);
    let mut body = vec![first.with_text(first_text)];
    let mut separated = first_text.is_empty();
    let mut consumed = 1;
    while let Some(next) = lines.get(consumed).copied() {
        let text = next.text;
        if text.trim().is_empty() {
            separated = true;
            body.push(next.with_text(""));
        } else if let Some(continuation) = continuation(text) {
            separated = false;
            body.push(next.with_text(continuation));
        } else if !separated && !starts_block(lines, consumed) {
            body.push(next);
        } else {
            break;
        }
        consumed += 1;
    }
    Some((label, body, consumed))
}

fn continuation(text: &str) -> Option<&str> {
    let spaces = leading_spaces(text);
    if spaces >= 4 {
        return Some(&text[4..]);
    }
    text[spaces..].strip_prefix('\t')
}

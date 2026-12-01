use std::{borrow::Cow, collections::HashMap};

use unicase::UniCase;

use super::{
    Line, bracketed, link_destination, title_closer, trimmed_block, unescape_punctuation,
    unescaped_chars,
};

const MAX_LABEL_CHARS: usize = 999;

#[derive(Default)]
pub(super) struct References(HashMap<UniCase<String>, String>);

impl References {
    pub(super) fn read_definition(&mut self, lines: &[Line<'_>]) -> Option<usize> {
        let first = trimmed_block(lines.first()?.text)?;
        first.strip_prefix('[')?;
        let mut candidate = Cow::Borrowed(first);
        let mut consumed = 1;
        let (label, rest) = loop {
            if let Some(label) = reference_label(&candidate) {
                break label;
            }
            if candidate.chars().take(MAX_LABEL_CHARS + 2).count() > MAX_LABEL_CHARS + 1
                || unescaped_chars(&candidate[1..]).any(|(_, ch)| matches!(ch, '[' | ']'))
            {
                return None;
            }
            let next = nonempty_text(lines.get(consumed)?)?;
            let candidate = candidate.to_mut();
            candidate.push('\n');
            candidate.push_str(next);
            consumed += 1;
        };
        let key = normalize_label(label)?;
        let mut rest = rest.strip_prefix(':')?.trim_matches([' ', '\t']);
        if rest.is_empty() {
            rest = nonempty_text(lines.get(consumed)?)?;
            consumed += 1;
        }
        let (destination, suffix) = link_destination(rest)?;
        if destination.is_empty() && !rest.starts_with('<') {
            return None;
        }

        let after_spaces = suffix.trim_start_matches([' ', '\t']);
        if !after_spaces.is_empty() {
            if after_spaces.len() == suffix.len() {
                return None;
            }
            consumed += title_continuation(after_spaces, &lines[consumed..])?;
        } else if let Some(first) = lines.get(consumed).and_then(nonempty_text)
            && let Some(additional) = title_continuation(first, &lines[consumed + 1..])
        {
            consumed += additional + 1;
        }

        self.0
            .entry(key)
            .or_insert_with(|| unescape_punctuation(destination));
        Some(consumed)
    }

    pub(super) fn link<'a>(&self, text: &'a str) -> Option<(&'a str, String, &'a str)> {
        if self.0.is_empty() {
            return None;
        }
        let (label, rest) = bracketed(text, '[', ']')?;
        let (key, suffix) = match reference_label(rest) {
            Some(("", suffix)) => (label, suffix),
            Some((explicit, suffix)) => (explicit, suffix),
            None => (label, rest),
        };
        let target = self.0.get(&normalize_label(key)?)?.clone();
        Some((label, target, suffix))
    }
}

fn reference_label(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix('[')?;
    for (index, ch) in unescaped_chars(rest) {
        match ch {
            '[' => return None,
            ']' => {
                let label = &rest[..index];
                return (label.chars().take(MAX_LABEL_CHARS + 1).count() <= MAX_LABEL_CHARS)
                    .then_some((label, &rest[index + 1..]));
            }
            _ => {}
        }
    }
    None
}

fn normalize_label(label: &str) -> Option<UniCase<String>> {
    if label.chars().take(MAX_LABEL_CHARS + 1).count() > MAX_LABEL_CHARS
        || unescaped_chars(label).any(|(_, ch)| matches!(ch, '[' | ']'))
    {
        return None;
    }
    let mut words = label
        .split([' ', '\t', '\n', '\r'])
        .filter(|word| !word.is_empty());
    let mut normalized = words.next()?.to_owned();
    for word in words {
        normalized.push(' ');
        normalized.push_str(word);
    }
    Some(UniCase::new(normalized))
}

fn nonempty_text<'a>(line: &Line<'a>) -> Option<&'a str> {
    let text = line.text.trim_matches([' ', '\t']);
    (!text.is_empty()).then_some(text)
}

fn title_continuation(first: &str, lines: &[Line<'_>]) -> Option<usize> {
    let open = first.chars().next()?;
    let close = title_closer(open)?;
    let mut depth = 0;
    let body =
        std::iter::once(Some(&first[open.len_utf8()..])).chain(lines.iter().map(nonempty_text));
    for (added, line) in body.enumerate() {
        let line = line?;
        for (index, ch) in unescaped_chars(line) {
            if ch == close && depth == 0 {
                let suffix = &line[index + ch.len_utf8()..];
                return suffix.trim_matches([' ', '\t']).is_empty().then_some(added);
            }
            if ch == open {
                depth += 1;
            } else if ch == close {
                depth -= 1;
            }
        }
    }
    None
}

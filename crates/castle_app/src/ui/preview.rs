//! Compact, human-readable passages shared by the library, search and backlinks.
use std::{ops::Range, sync::LazyLock};

use castle_runtime::normalize_search_text;
use regex::Regex;

/// Indexed excerpts can end inside a Markdown destination, so also recognize
/// unfinished links and retain just their labels or image descriptions.
pub(super) fn plain_preview(source: &str) -> String {
    static LINKS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"!?\[([^\]\n]*)\]\((?:[^()\n]|\([^()\n]*\))*(?:\)|$)").unwrap()
    });
    static CHECKS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)(?:^|\s)(?:[-*+] )?\[[ xX]\](?:\s+|$)").unwrap());
    let text = LINKS.replace_all(source, "$1");
    let text = CHECKS.replace_all(&text, " · ");
    text.lines()
        .map(|line| {
            let line = line.trim_start_matches([' ', '·']);
            line.strip_prefix("- ")
                .or_else(|| line.strip_prefix("* "))
                .unwrap_or(line)
        })
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
        .replace("**", "")
        .replace('`', "")
}

/// The first paragraph of a note as plain words, without its headings,
/// pictures, lists and tables.
pub(super) fn opening(content: &str) -> Option<String> {
    static EMPHASIS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(^|[\s(])[*_]([^*_\s][^*_\n]*)[*_]").unwrap());
    static LISTED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(#|\||>|!\[|[-*+]\s|\d+[.)]\s|-{3,}$|<)").unwrap());
    let mut fenced = false;
    let mut paragraph = String::new();
    for line in content.lines().map(str::trim) {
        let fence = line.starts_with("```") || line.starts_with("~~~");
        fenced ^= fence;
        let text = !fence && !fenced && !line.is_empty() && !LISTED.is_match(line);
        if text {
            paragraph.push_str(line);
            paragraph.push(' ');
        } else if !paragraph.is_empty() {
            break;
        }
    }
    let text = EMPHASIS.replace_all(&plain_preview(&paragraph), "$1$2").into_owned();
    (!text.is_empty()).then_some(text)
}

/// The byte ranges of `text` that spell one of `tokens`, matched the way
/// search matches: ignoring case and accents. Ranges are sorted and merged.
pub(super) fn marks(text: &str, tokens: &[&str]) -> Vec<Range<usize>> {
    if tokens.is_empty() || text.is_empty() {
        return Vec::new();
    }
    // The normalized text, and for each of its bytes the original character.
    let mut normalized = String::new();
    let mut origin = Vec::new();
    for (start, character) in text.char_indices() {
        let end = start + character.len_utf8();
        if character.is_ascii() {
            normalized.push(character.to_ascii_lowercase());
            origin.push(start..end);
            continue;
        }
        let folded = normalize_search_text(&text[start..end]);
        origin.extend(std::iter::repeat_n(start..end, folded.len()));
        normalized.push_str(&folded);
    }
    let mut ranges = tokens
        .iter()
        .filter(|token| !token.is_empty())
        .flat_map(|token| {
            normalized
                .match_indices(token)
                .map(|(at, _)| origin[at].start..origin[at + token.len() - 1].end)
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_opens_with_its_first_whole_paragraph() {
        let note = "# Garden\n\n![A bench](assets/bench.webp)\n\n- [ ] Water\n\n\
            Tall grasses create a *quiet corner*\nwithout a [wall](/note/wall). \n\nMore.";
        assert_eq!(
            opening(note).as_deref(),
            Some("Tall grasses create a quiet corner without a wall.")
        );
        assert_eq!(opening("# Only a title\n\n```\ncode\n```\n"), None);
    }

    #[test]
    fn previews_keep_meaning_without_markdown_destinations_or_checkboxes() {
        assert_eq!(
            plain_preview("![A garden](assets/flower_(2).jpg) by [Zoë](/note/people/zoe)"),
            "A garden by Zoë"
        );
        assert_eq!(
            plain_preview("- [ ] **Book** the hall [x] Invite [Łukasz](/note/people/lu…"),
            "Book the hall · Invite Łukasz"
        );
        assert_eq!(
            plain_preview("C++ and [text] without a link"),
            "C++ and [text] without a link"
        );
    }
}

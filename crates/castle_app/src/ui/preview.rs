//! Compact, human-readable passages shared by the library, search and backlinks.
use std::{borrow::Cow, ops::Range, sync::LazyLock};

use castle_runtime::normalize_search_text;
use regex::{Captures, Regex};

/// Indexed excerpts can end inside a Markdown destination, so also recognize
/// unfinished links and retain just their labels or image descriptions.
pub(super) fn plain_preview(source: &str) -> String {
    static WIKI_LINKS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"!?\[\[([^\[\]|\n]*)(?:\|([^\[\]\n]*))?(\]\]|\]?$)").unwrap());
    static LINKS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"!?\[([^\]\n]*)\]\((?:[^()\n]|\([^()\n]*\))*(?:\)|$)").unwrap()
    });
    static CHECKS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)(?:^|\s)(?:[-*+] )?\[[ xX]\](?:\s+|$)").unwrap());
    let text = WIKI_LINKS.replace_all(source, |link: &Captures| match link.get(2) {
        Some(label) => label.as_str().to_owned(),
        None => target_name(&link[1], &link[3] == "]]"),
    });
    let text = LINKS.replace_all(&text, "$1");
    let text = CHECKS.replace_all(&text, " · ");
    without_table(&text)
        .lines()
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

/// What to call the target of a wiki link without a label. The path of a link
/// that isn't whole has no name yet.
fn target_name(target: &str, whole: bool) -> String {
    let (path, heading) = target.split_once('#').unwrap_or((target, ""));
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.trim_end_matches(".md") {
        _ if !whole && path.contains('/') => "…".to_owned(),
        "" => heading.to_owned(),
        name => name.replace('_', " "),
    }
}

/// Reads the cells of a table one after another, without its lines. The index
/// can have joined the rows already.
fn without_table(text: &str) -> Cow<'_, str> {
    static TABLE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^\s*\||\|\s+(?:\||:?-{3,})").unwrap());
    if !TABLE.is_match(text) {
        return text.into();
    }
    let mut words = String::new();
    for cell in text.split('|').map(str::trim) {
        if cell.trim_matches(['-', ':']).is_empty() {
            continue;
        }
        if words.ends_with(['.', ',', ':', ';', '!', '?']) {
            words.push(' ');
        } else if !words.is_empty() {
            words.push_str(", ");
        }
        words.push_str(cell);
    }
    words.into()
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
    let text = EMPHASIS
        .replace_all(&plain_preview(&paragraph), "$1$2")
        .into_owned();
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

    #[test]
    fn previews_read_wiki_links_and_tables_as_words() {
        assert_eq!(
            plain_preview("Ask [[people/zoe|Zoë]] at the [[events/2026/open_studio#Food]]."),
            "Ask Zoë at the open studio."
        );
        // An excerpt can end inside a link, where a path says nothing yet.
        assert_eq!(plain_preview("Ask [[people/zoe|Zo…"), "Ask Zo…");
        assert_eq!(
            plain_preview("Go to the [[Atlas op…"),
            "Go to the Atlas op…"
        );
        assert_eq!(plain_preview("Go to the [[events/2026/atl…"), "Go to the …");
        assert_eq!(
            plain_preview("| Field | Example |\n| :-- | --: |\n| Status | On hold |"),
            "Field, Example, Status, On hold"
        );
        // The index joins the lines of a table before it cuts a passage.
        assert_eq!(
            plain_preview("Set these. | Field | Example | | --- | --- | | Status | On…"),
            "Set these. Field, Example, Status, On…"
        );
        assert_eq!(
            plain_preview("a || b, or this | that"),
            "a || b, or this | that"
        );
    }
}

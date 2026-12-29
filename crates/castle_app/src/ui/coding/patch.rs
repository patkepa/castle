//! Patches in the conversation, as code with line numbers. Agents describe
//! edits in a few formats: Git's own, hunks under a line such as `update a.rs`,
//! a new file given whole, and a proposal that has no line numbers yet.
mod rows;

use gpui::{Div, ElementId, Pixels, SharedString, StyledText, div, prelude::*, px, rgb};
use std::collections::HashSet;

use super::{transcript::highlight_code, view::caption};
use crate::theme::*;

/// Match the signs and counts to the file changes in the review panel.
pub(super) const ADDED: u32 = SUCCESS;
pub(super) const REMOVED: u32 = DANGER;
const NUMBER: u32 = 0x575757;
const CODE_SIZE: Pixels = px(11.5);
pub(super) const LINE_HEIGHT: Pixels = px(21.);
const SIGN_WIDTH: Pixels = px(24.);
const FILE_INSET: Pixels = px(7.);
/// The room above another file.
const FILE_GAP: Pixels = px(10.);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    None,
    Added,
    Removed,
}

#[derive(Debug, PartialEq, Eq)]
enum Line<T> {
    File(T),
    /// Unchanged lines were left out here.
    Gap,
    Code(Change, Option<usize>, T),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Stats {
    pub files: Vec<String>,
    pub added: usize,
    pub removed: usize,
}

/// Start and length of both sides of `-1,3 +1,4 @@ fn main()`.
fn hunk(header: &str) -> Option<[(usize, usize); 2]> {
    let mut parts = header.split(' ');
    let mut side = |sign| {
        let range = parts.next()?.strip_prefix(sign)?;
        let (start, count) = range.split_once(',').unwrap_or((range, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    Some([side('-')?, side('+')?])
}

fn git_path(names: &str) -> &str {
    // Without a rename both sides name the same file.
    let half = names.len() / 2;
    match (names.get(..half), names.get(half + 1..)) {
        (Some(old), Some(new)) if old.get(2..) == new.get(2..) => &new[2..],
        _ => names
            .rsplit_once(" b/")
            .map_or(names, |(_, new)| new.trim_end_matches('"')),
    }
}

/// Visit the patch in order. A folded diff needs counts, never a row buffer.
fn scan<'a>(patch: &'a str, mut emit: impl FnMut(Line<&'a str>)) {
    const METADATA: [&str; 11] = [
        "index ",
        "--- ",
        "+++ ",
        "new file mode ",
        "deleted file mode ",
        "old mode ",
        "new mode ",
        "similarity index ",
        "rename ",
        "copy ",
        "Binary files ",
    ];
    let mut empty = true;
    let mut after_code = false;
    let mut next = [None; 2];
    let mut left = [0; 2];
    let mut git = false;
    // A file given whole has no signs, only a word saying what happened to it.
    let mut whole = None;
    let mut source = patch.lines().peekable();
    while let Some(line) = source.next() {
        if left == [0, 0] {
            if let Some([old, new]) = line.strip_prefix("@@ ").and_then(hunk) {
                if after_code {
                    emit(Line::Gap);
                    after_code = false;
                }
                next = [Some(old.0), Some(new.0)];
                left = [old.1, new.1];
                whole = None;
                continue;
            }
            if let Some(names) = line.strip_prefix("diff --git ") {
                emit(Line::File(git_path(names)));
                (empty, after_code) = (false, false);
                (git, whole, next) = (true, None, [None; 2]);
                continue;
            }
            if git && METADATA.iter().any(|prefix| line.starts_with(prefix)) {
                continue;
            }
            let numbered = source.peek().is_some_and(|line| line.starts_with("@@ "));
            if let Some((verb, path)) = line.split_once(' ')
                && !path.is_empty()
                && matches!(
                    verb,
                    "add" | "delete" | "update" | "edit" | "write" | "multiedit" | "notebookedit"
                )
                && (empty || numbered || !path.contains(' '))
            {
                emit(Line::File(path));
                (empty, after_code) = (false, false);
                (git, next) = (false, [None; 2]);
                let signed = source
                    .peek()
                    .is_none_or(|line| line.starts_with(['+', '-']));
                whole = match verb {
                    "add" if !signed => Some(Change::Added),
                    "delete" if !signed => Some(Change::Removed),
                    _ => None,
                };
                if whole.is_some() {
                    next = [Some(1); 2];
                }
                continue;
            }
            if line.is_empty() && whole.is_none() {
                continue;
            }
        }
        if line.starts_with("\\ No newline") {
            continue;
        }
        let (change, text) = match (whole, line.as_bytes().first()) {
            (Some(change), _) => (change, line),
            (None, Some(b'+')) => (Change::Added, &line[1..]),
            (None, Some(b'-')) => (Change::Removed, &line[1..]),
            (None, Some(b' ')) => (Change::None, &line[1..]),
            (None, _) => (Change::None, line),
        };
        let number = next[usize::from(change != Change::Removed)];
        for (side, other) in [Change::Added, Change::Removed].into_iter().enumerate() {
            if change != other {
                next[side] = next[side].map(|number| number + 1);
                left[side] = usize::saturating_sub(left[side], 1);
            }
        }
        emit(Line::Code(change, number, text));
        (empty, after_code) = (false, true);
    }
}

pub(super) fn stats(patch: &str) -> Stats {
    let mut stats = Stats::default();
    let mut seen = HashSet::new();
    scan(patch, |line| match line {
        Line::File(path) if seen.insert(path) => {
            stats.files.push(path.to_owned());
        }
        Line::Code(Change::Added, ..) => stats.added += 1,
        Line::Code(Change::Removed, ..) => stats.removed += 1,
        _ => {}
    });
    stats
}

fn language(path: &str) -> &str {
    path.rsplit_once('.').map_or("", |(_, extension)| extension)
}

/// Wide enough for the numbers up to `last`.
fn gutter(last: usize) -> Pixels {
    let digits = last.max(1).ilog10() + 1;
    px(digits as f32 * 7.5 + 12.)
}

fn line_number(number: Option<usize>, width: Pixels) -> Div {
    div()
        .flex_none()
        .w(width)
        .text_right()
        .text_size(px(11.))
        .text_color(rgb(NUMBER))
        .children(number.map(|number| number.to_string()))
}

fn highlighted(text: &SharedString, language: &str) -> StyledText {
    StyledText::new(text.clone()).with_highlights(highlight_code(text, language))
}

/// One line of a file `count` lines long. It never wraps.
pub(super) fn source_line(
    path: &str,
    text: &SharedString,
    number: usize,
    count: usize,
    marked: bool,
) -> Div {
    div()
        .flex()
        .min_w_full()
        .h(LINE_HEIGHT)
        .whitespace_nowrap()
        .text_color(rgb(QUIET))
        .when(marked, |line| line.bg(rgb(ACTIVE)))
        .child(line_number(Some(number), gutter(count)))
        .child(
            div()
                .flex_none()
                .px_3()
                .child(highlighted(text, language(path))),
        )
}

/// `named` shows a lone file's path. Several files are always named.
pub(in crate::ui) fn view(id: impl Into<ElementId>, patch: &str, named: bool) -> Div {
    div()
        .text_size(CODE_SIZE)
        .line_height(LINE_HEIGHT)
        .font_family(CODE_FONT)
        .rounded(px(4.))
        .bg(rgb(PANEL))
        .overflow_hidden()
        .child(rows::Rows::new(id.into(), patch, named))
}

fn row(line: &Line<SharedString>, extension: &str, gutter: Option<Pixels>, first: bool) -> Div {
    match line {
        Line::File(path) => caption(path.to_owned())
            .px_3()
            .pt(FILE_INSET + if first { px(0.) } else { FILE_GAP })
            .pb(FILE_INSET)
            .font_family(UI_FONT)
            .text_color(rgb(QUIET)),
        Line::Gap => div().px_3().text_color(rgb(NUMBER)).child("⋯"),
        Line::Code(change, number, text) => {
            let (sign, ink) = match change {
                Change::Added => ("+", ADDED),
                Change::Removed => ("−", REMOVED),
                Change::None => (" ", QUIET),
            };
            // Keep syntax highlighting on the code that remains.
            let code = if *change == Change::Removed {
                StyledText::new(text.clone())
            } else {
                highlighted(text, extension)
            };
            div()
                .flex()
                .min_h(LINE_HEIGHT)
                .when(*change != Change::None, |row| row.bg(rgb(ink).opacity(0.1)))
                .text_color(rgb(if *change == Change::Added {
                    TEXT
                } else {
                    QUIET
                }))
                .children(gutter.map(|width| line_number(*number, width)))
                .child(
                    div()
                        .flex_none()
                        .w(SIGN_WIDTH)
                        .text_center()
                        .text_color(rgb(ink))
                        .child(sign),
                )
                .child(div().flex_1().min_w_0().pr_3().child(code))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(patch: &str) -> Vec<Line<&str>> {
        let mut lines = vec![];
        scan(patch, |line| lines.push(line));
        lines
    }

    #[test]
    fn a_git_patch_keeps_its_line_numbers_and_drops_its_headers() {
        let patch = "diff --git a/src/a.rs b/src/a.rs\nindex 1..2 100644\n--- a/src/a.rs\n\
                     +++ b/src/a.rs\n@@ -3,2 +3,2 @@ fn main() {\n one\n--- old\n+++ new\n\
                     @@ -20 +20,2 @@\n x\n+y\n\\ No newline at end of file\n";
        assert_eq!(
            read(patch),
            [
                Line::File("src/a.rs"),
                Line::Code(Change::None, Some(3), "one"),
                Line::Code(Change::Removed, Some(4), "-- old"),
                Line::Code(Change::Added, Some(4), "++ new"),
                Line::Gap,
                Line::Code(Change::None, Some(20), "x"),
                Line::Code(Change::Added, Some(21), "y"),
            ]
        );
    }

    #[test]
    fn agents_own_formats_read_the_same_way() {
        let patch = "add new.rs\nfn new() {}\n\n// end\nupdate a b.rs\n@@ -1 +1 @@\n-old\n+new";
        assert_eq!(
            read(patch),
            [
                Line::File("new.rs"),
                Line::Code(Change::Added, Some(1), "fn new() {}"),
                Line::Code(Change::Added, Some(2), ""),
                Line::Code(Change::Added, Some(3), "// end"),
                Line::File("a b.rs"),
                Line::Code(Change::Removed, Some(1), "old"),
                Line::Code(Change::Added, Some(1), "new"),
            ]
        );
        assert_eq!(
            read("edit a.rs\n-old\n+new\n"),
            [
                Line::File("a.rs"),
                Line::Code(Change::Removed, None, "old"),
                Line::Code(Change::Added, None, "new"),
            ]
        );
    }

    #[test]
    fn stats_count_each_file_once() {
        let edit = "update a.rs\n@@ -1 +1,2 @@\n-old\n+new\n+er\n";
        let stats = stats(&format!("{edit}\n{edit}\nwrite b.rs\n+x\n"));
        assert_eq!(stats.files, ["a.rs", "b.rs"]);
        assert_eq!((stats.added, stats.removed), (5, 2));
    }

    #[test]
    fn git_paths_may_hold_spaces_and_renames() {
        assert_eq!(git_path("a/my b/x.rs b/my b/x.rs"), "my b/x.rs");
        assert_eq!(git_path("a/old.rs b/new.rs"), "new.rs");
    }
}

//! Patches in the conversation, as code with line numbers. Agents describe
//! edits in a few formats: Git's own, hunks under a line such as `update a.rs`,
//! a new file given whole, and a proposal that has no line numbers yet.
use gpui::{Div, Pixels, StyledText, div, prelude::*, px, rgb};

use super::{transcript::highlight_code, view::caption};
use crate::theme::*;

pub(super) const ADDED: u32 = 0x8dd4a4;
pub(super) const REMOVED: u32 = 0xf39898;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    None,
    Added,
    Removed,
}

#[derive(Debug, PartialEq, Eq)]
enum Line<'a> {
    File(&'a str),
    /// Unchanged lines were left out here.
    Gap,
    Code(Change, Option<usize>, &'a str),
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

fn read(patch: &str) -> Vec<Line<'_>> {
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
    let mut lines = vec![];
    let mut next = [None; 2];
    let mut left = [0; 2];
    let mut git = false;
    // A file given whole has no signs, only a word saying what happened to it.
    let mut whole = None;
    let mut source = patch.lines().peekable();
    while let Some(line) = source.next() {
        if left == [0, 0] {
            if let Some([old, new]) = line.strip_prefix("@@ ").and_then(hunk) {
                if matches!(lines.last(), Some(Line::Code(..))) {
                    lines.push(Line::Gap);
                }
                next = [Some(old.0), Some(new.0)];
                left = [old.1, new.1];
                whole = None;
                continue;
            }
            if let Some(names) = line.strip_prefix("diff --git ") {
                lines.push(Line::File(git_path(names)));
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
                && (lines.is_empty() || numbered || !path.contains(' '))
            {
                lines.push(Line::File(path));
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
        lines.push(Line::Code(change, number, text));
    }
    lines
}

pub(super) fn stats(patch: &str) -> Stats {
    let mut stats = Stats::default();
    for line in read(patch) {
        match line {
            Line::File(path) if !stats.files.iter().any(|file| file == path) => {
                stats.files.push(path.to_owned());
            }
            Line::Code(Change::Added, ..) => stats.added += 1,
            Line::Code(Change::Removed, ..) => stats.removed += 1,
            _ => {}
        }
    }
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
        .text_color(rgb(MUTED))
        .opacity(0.7)
        .children(number.map(|number| number.to_string()))
}

fn highlighted(text: &str, language: &str) -> StyledText {
    StyledText::new(text.to_owned()).with_highlights(highlight_code(text, language))
}

/// One line of a file `count` lines long. It never wraps.
pub(super) fn source_line(
    path: &str,
    text: &str,
    number: usize,
    count: usize,
    marked: bool,
) -> Div {
    div()
        .flex()
        .min_w_full()
        .h(px(19.))
        .whitespace_nowrap()
        .text_color(rgb(TEXT_SECONDARY))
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
pub(super) fn view(patch: &str, named: bool) -> Div {
    let lines = read(patch);
    let files = lines.iter().filter(|line| matches!(line, Line::File(_)));
    let named = named || files.count() > 1;
    let widest = lines.iter().filter_map(|line| match line {
        Line::Code(_, number, _) => *number,
        _ => None,
    });
    let gutter = widest.max().map(gutter);
    let mut extension = "";
    let mut view = div()
        .text_size(px(12.))
        .line_height(px(19.))
        .font_family(CODE_FONT)
        .rounded_md()
        .border_1()
        .border_color(rgb(LINE))
        .bg(rgb(PANEL))
        .overflow_hidden();
    let mut first = true;
    for line in lines {
        let row = match line {
            Line::File(path) => {
                extension = language(path);
                if !named {
                    continue;
                }
                caption(path.to_owned())
                    .px_3()
                    .py(px(6.))
                    .bg(rgb(RAISED))
                    .when(!first, |row| row.border_t_1())
                    .border_b_1()
                    .border_color(rgb(LINE))
            }
            Line::Gap => div()
                .px_3()
                .bg(rgb(RAISED))
                .text_color(rgb(MUTED))
                .child("⋯"),
            Line::Code(change, number, text) => {
                let (sign, ink, background) = match change {
                    Change::Added => ("+", ADDED, 0x10251b),
                    Change::Removed => ("−", REMOVED, 0x32191a),
                    Change::None => (" ", MUTED, PANEL),
                };
                div()
                    .flex()
                    .min_h(px(19.))
                    .bg(rgb(background))
                    .text_color(rgb(TEXT_SECONDARY))
                    .children(gutter.map(|width| line_number(number, width)))
                    .child(
                        div()
                            .flex_none()
                            .w(px(24.))
                            .text_center()
                            .text_color(rgb(ink))
                            .child(sign),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pr_3()
                            .child(highlighted(text, extension)),
                    )
            }
        };
        view = view.child(row);
        first = false;
    }
    view
}

#[cfg(test)]
mod tests {
    use super::*;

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

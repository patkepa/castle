use std::{cmp::Reverse, ops::Range};

use super::write::source_of;

/// Stands in [`Text::text`] for one inline object.
pub const ATOM: char = '\u{FFFC}';

/// Text as it is shown, with its formatting beside it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Text {
    pub text: String,
    /// Sorted by where they start, longer ones first.
    pub marks: Vec<Mark>,
    /// One for every [`ATOM`] in the text, in the same order.
    pub atoms: Vec<Atom>,
    pub(super) spellings: Spellings,
}

/// How the file spells characters that have more than one spelling, such as
/// `\$` and `&amp;`. Texts that differ only in this are equal.
#[derive(Clone, Debug, Default)]
pub(super) struct Spellings(pub Vec<Spelling>);

impl PartialEq for Spellings {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Spellings {}

/// One character, by its place in the text.
#[derive(Clone, Debug)]
pub(super) struct Spelling {
    pub range: Range<usize>,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub range: Range<usize>,
    pub kind: MarkKind,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MarkKind {
    Link {
        address: String,
        title: Option<String>,
    },
    Bold,
    Italic,
    Strike,
    Code,
    /// Covers a line break that Markdown keeps when lines are joined.
    HardBreak,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Atom {
    Math {
        latex: String,
        display: bool,
    },
    Image {
        alt: String,
        address: String,
        title: Option<String>,
    },
    NoteLink {
        /// Includes the `#heading`, if there is one.
        target: String,
        label: Option<String>,
        embed: bool,
    },
    Footnote {
        label: String,
    },
}

impl Atom {
    /// Only accept a formula the Markdown reader can recover after saving.
    pub fn math(latex: &str, display: bool) -> Option<Self> {
        let atom = Self::Math {
            latex: latex.into(),
            display,
        };
        (Self::read_math(&source_of(&atom))? == atom).then_some(atom)
    }

    pub(super) fn read_math(markdown: &str) -> Option<Self> {
        let doc = super::NoteDocument::read_fragment(markdown);
        let [block] = doc.blocks() else { return None };
        let text = block.text()?;
        let [math @ Self::Math { .. }] = &text.atoms[..] else {
            return None;
        };
        (text.text == ATOM.to_string()).then(|| math.clone())
    }
}

impl Text {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }

    /// `range` must lie on character boundaries. Text inserted at the end of a
    /// mark joins it, except for links and hard breaks. Text that replaces
    /// other text takes its formatting. Atoms inside `range` are removed.
    pub fn replace(&mut self, range: Range<usize>, with: &str) {
        let with = with.replace(ATOM, "");
        let count = |text: &str| text.matches(ATOM).count();
        let first = count(&self.text[..range.start]);
        self.atoms
            .drain(first..first + count(&self.text[range.clone()]));
        self.text.replace_range(range.clone(), &with);

        let inserted = range.start + with.len();
        let shift = |offset: usize| offset - range.end + inserted;
        self.marks.retain_mut(|mark| {
            let Range { start, end } = mark.range;
            let joins = match mark.kind {
                MarkKind::HardBreak if start < range.end && end > range.start => return false,
                MarkKind::HardBreak | MarkKind::Link { .. } => !range.is_empty(),
                _ => true,
            };
            mark.range.start = if start >= range.end {
                shift(start)
            } else if start > range.start {
                inserted
            } else {
                start
            };
            mark.range.end = if end > range.end || (end == range.end && joins) {
                shift(end)
            } else if end > range.start {
                inserted
            } else {
                end
            };
            mark.range.start < mark.range.end
        });
        self.spellings.0.retain_mut(|spelling| {
            let Range { start, end } = spelling.range;
            if start >= range.end {
                spelling.range = shift(start)..shift(end);
            }
            start >= range.end || end <= range.start
        });
        self.normalize();
    }

    /// Cuts off everything from `at` on.
    pub(super) fn split_off(&mut self, at: usize) -> Self {
        let mut rest = self.clone();
        rest.replace(0..at, "");
        self.replace(at..self.text.len(), "");
        rest
    }

    pub(super) fn append(&mut self, mut other: Self) {
        let length = self.text.len();
        let shift = |range: &mut Range<usize>| *range = range.start + length..range.end + length;
        other
            .marks
            .iter_mut()
            .for_each(|mark| shift(&mut mark.range));
        let spellings = &mut other.spellings.0;
        spellings.iter_mut().for_each(|it| shift(&mut it.range));
        self.text.push_str(&other.text);
        self.marks.append(&mut other.marks);
        self.atoms.append(&mut other.atoms);
        self.spellings.0.append(&mut other.spellings.0);
        self.normalize();
    }

    /// Removes spaces and line breaks that start the text.
    pub(super) fn trim_start(&mut self) {
        let kept = self.text.trim_start_matches([' ', '\t', '\n']).len();
        self.replace(0..self.text.len() - kept, "");
    }

    pub(super) fn trim_end(&mut self) {
        let kept = self.text.trim_end_matches([' ', '\t', '\n']).len();
        self.replace(kept..self.text.len(), "");
    }

    /// Puts everything on one line.
    pub(super) fn join_lines(&mut self) {
        self.text = self.text.replace('\n', " ");
        self.marks.retain(|mark| mark.kind != MarkKind::HardBreak);
    }

    /// Sets or clears one kind of formatting on part of the text.
    pub(super) fn set_mark(&mut self, range: Range<usize>, kind: &MarkKind, is_on: bool) {
        let marks = std::mem::take(&mut self.marks);
        for mark in marks {
            if mark.kind != *kind || mark.range.end < range.start || mark.range.start > range.end {
                self.marks.push(mark);
                continue;
            }
            for part in [
                mark.range.start..range.start.max(mark.range.start),
                range.end.min(mark.range.end)..mark.range.end,
            ] {
                if part.start < part.end {
                    self.marks.push(Mark {
                        range: part,
                        kind: mark.kind.clone(),
                    });
                }
            }
        }
        if is_on && !range.is_empty() {
            self.marks.push(Mark {
                range,
                kind: kind.clone(),
            });
        }
        self.normalize();
    }

    /// The links that `range` is in or touches some of.
    pub(super) fn links(&self, range: Range<usize>) -> impl Iterator<Item = &Mark> {
        self.marks.iter().filter(move |mark| {
            matches!(mark.kind, MarkKind::Link { .. })
                && mark.range.start < range.end
                && mark.range.end > range.start
        })
    }

    pub(super) fn has_footnote(&self, range: Range<usize>) -> bool {
        let count = |text: &str| text.matches(ATOM).count();
        let first = count(&self.text[..range.start]);
        self.atoms[first..first + count(&self.text[range])]
            .iter()
            .any(|atom| matches!(atom, Atom::Footnote { .. }))
    }

    /// Makes a link of part of the text, or none.
    pub(super) fn set_link(&mut self, range: Range<usize>, address: Option<String>) {
        self.set_link_with_title(range, address, None);
    }

    pub(super) fn set_link_with_title(
        &mut self,
        range: Range<usize>,
        address: Option<String>,
        title: Option<String>,
    ) {
        let links = self.links(range.clone());
        for link in links.map(|mark| mark.kind.clone()).collect::<Vec<_>>() {
            self.set_mark(range.clone(), &link, false);
        }
        let Some(address) = address else {
            return;
        };
        let link = MarkKind::Link { address, title };
        // A footnote is a link itself.
        let mut from = range.start;
        let atoms = self.text[..range.end].match_indices(ATOM).zip(&self.atoms);
        let footnotes = atoms
            .filter(|((at, _), atom)| *at >= range.start && matches!(atom, Atom::Footnote { .. }))
            .map(|((at, _), _)| at)
            .chain([range.end])
            .collect::<Vec<_>>();
        for at in footnotes {
            self.set_mark(from..at, &link, true);
            from = at + ATOM.len_utf8();
        }
    }

    /// Text inside code has no atoms or line breaks. Gives the range it has
    /// then.
    pub(super) fn spell_out(&mut self, range: Range<usize>) -> Range<usize> {
        let rest = self.split_off(range.end);
        let mut inside = self.split_off(range.start);
        inside.write_out(|atom| Some(source_of(atom)));
        inside.join_lines();
        let end = range.start + inside.text.len();
        self.append(inside);
        self.append(rest);
        range.start..end
    }

    pub(super) fn replace_with_atom(&mut self, range: Range<usize>, atom: Atom) {
        let is_around = |mark: &&Mark| {
            mark.range.start <= range.start
                && mark.range.end >= range.end
                && mark.kind != MarkKind::HardBreak
        };
        let around = self.marks.iter().filter(is_around);
        let around = around.map(|mark| mark.kind.clone()).collect::<Vec<_>>();
        let rest = self.split_off(range.end);
        self.replace(range.start..range.end, "");
        self.push_atom(atom);
        for kind in around {
            self.set_mark(range.start..self.text.len(), &kind, true);
        }
        self.append(rest);
    }

    /// Writes out the atoms that `written` gives a text for.
    pub(super) fn write_out(&mut self, written: impl Fn(&Atom) -> Option<String>) {
        let mut from = 0;
        let mut kept = 0;
        while let Some(at) = self.text[from..].find(ATOM) {
            let at = from + at;
            let Some(text) = written(&self.atoms[kept]) else {
                from = at + ATOM.len_utf8();
                kept += 1;
                continue;
            };
            self.atoms.remove(kept);
            self.text.replace_range(at..at + ATOM.len_utf8(), &text);
            from = at + text.len();
            let shift = |offset: &mut usize| {
                if *offset > at {
                    *offset = *offset - ATOM.len_utf8() + text.len();
                }
            };
            for mark in &mut self.marks {
                shift(&mut mark.range.start);
                shift(&mut mark.range.end);
            }
            for spelling in &mut self.spellings.0 {
                shift(&mut spelling.range.start);
                shift(&mut spelling.range.end);
            }
        }
    }

    /// Whether nothing would be left of it in a file.
    pub(super) fn is_blank(&self) -> bool {
        self.text.trim_matches([' ', '\t', '\n']).is_empty()
            && !self.marks.iter().any(|mark| {
                mark.kind == MarkKind::Code && self.text[mark.range.clone()].contains([' ', '\t'])
            })
    }

    /// Joins marks of the same kind that touch or overlap, and sorts them.
    pub(super) fn normalize(&mut self) {
        self.marks
            .sort_by(|a, b| (&a.kind, a.range.start).cmp(&(&b.kind, b.range.start)));
        self.marks.dedup_by(|next, mark| {
            let joins = next.kind == mark.kind
                && next.kind != MarkKind::HardBreak
                && next.range.start <= mark.range.end;
            if joins {
                mark.range.end = mark.range.end.max(next.range.end);
            }
            joins
        });
        self.marks.sort_by(|a, b| {
            let key = |mark: &Mark| (mark.range.start, Reverse(mark.range.end));
            (key(a), &a.kind).cmp(&(key(b), &b.kind))
        });
    }
}

//! Decides when an open note is saved, and what happens when its file is not
//! what it was.

use std::time::{Duration, Instant};

use castle_runtime::SourceDocument;

/// A pause this long in typing saves the note.
const PAUSE: Duration = Duration::from_secs(1);
/// Typing without a pause saves it this often.
const LONGEST: Duration = Duration::from_secs(10);
/// A save that takes longer than this is shown.
const SLOW: Duration = Duration::from_secs(1);

pub(super) struct Saving {
    /// Of the file as this note last read or wrote it.
    revision: String,
    source_file: String,
    /// Counts every edit.
    edits: u64,
    /// How many of them are in the file.
    saved: u64,
    /// The first and last edit that no save has taken on yet.
    since: Option<(Instant, Instant)>,
    sending: Option<Sending>,
    /// A save found another version, which has to be read.
    has_conflict: bool,
    is_forced: bool,
    phase: Phase,
}

struct Sending {
    started: Instant,
    /// What was seen in the file meanwhile.
    seen: Option<Option<String>>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Quiet,
    Failed(String),
    /// The file would not show what is on the screen.
    Unfaithful,
    /// Another version is in the file.
    Changed(SourceDocument),
    Deleted,
}

/// One save on its way.
#[derive(Clone)]
pub(super) struct Ticket {
    /// How many edits it contains.
    edits: u64,
    pub(super) revision: String,
    pub(super) source_file: String,
    /// Write the note even if it would not look the same.
    pub(super) is_forced: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SaveError {
    /// The file is not the version that the note was read from.
    Conflict,
    Unfaithful,
    Failed(String),
}

/// What to do about the file.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Seen {
    Nothing,
    /// Read it again and tell `Saving::seen`.
    Look,
    /// Show this version.
    TakeIn(SourceDocument),
    /// The bar has something to decide.
    Asks,
}

impl Saving {
    pub(super) fn new(document: &SourceDocument) -> Self {
        Self {
            revision: document.revision.clone(),
            source_file: document.source_file.clone(),
            edits: 0,
            saved: 0,
            since: None,
            sending: None,
            has_conflict: false,
            is_forced: false,
            phase: Phase::Quiet,
        }
    }

    pub(super) fn phase(&self) -> &Phase {
        &self.phase
    }

    pub(super) fn is_unsaved(&self) -> bool {
        self.edits != self.saved
    }

    pub(super) fn is_slow(&self, now: Instant) -> bool {
        let started = self.sending.as_ref().map(|sending| sending.started);
        started.is_some_and(|started| now.saturating_duration_since(started) >= SLOW)
    }

    pub(super) fn edited(&mut self, now: Instant) {
        self.edits += 1;
        let first = self.since.map_or(now, |(first, _)| first);
        self.since = Some((first, now));
    }

    fn is_blocked(&self) -> bool {
        self.is_busy() || matches!(self.phase, Phase::Changed(_) | Phase::Deleted)
    }

    pub(super) fn source_file(&self) -> &str {
        &self.source_file
    }

    pub(super) fn revision(&self) -> &str {
        &self.revision
    }

    /// Counts up with every edit.
    pub(super) fn edits(&self) -> u64 {
        self.edits
    }

    /// The file is there, but could not be read.
    pub(super) fn unreadable(&mut self, reason: String) {
        if self.sending.is_none() && std::mem::take(&mut self.has_conflict) {
            self.phase = Phase::Failed(reason);
        }
    }

    /// Whether what happens next depends on a thread that has not answered.
    pub(super) fn is_busy(&self) -> bool {
        self.sending.is_some() || self.has_conflict
    }

    /// When the next save is due by itself.
    #[cfg(test)]
    fn due(&self) -> Option<Instant> {
        self.due_for(false)
    }

    pub(super) fn due_for(&self, shared: bool) -> Option<Instant> {
        let (first, last) = self.since.filter(|_| !self.is_blocked())?;
        if shared {
            return Some(
                (last + Duration::from_millis(130)).min(first + Duration::from_millis(400)),
            );
        }
        Some((last + PAUSE).min(first + LONGEST))
    }

    /// Starts a save, if there is something to save and nothing is in the way.
    pub(super) fn begin(&mut self, now: Instant) -> Option<Ticket> {
        if !self.is_unsaved() || self.is_blocked() {
            return None;
        }
        self.since = None;
        self.sending = Some(Sending {
            started: now,
            seen: None,
        });
        Some(Ticket {
            edits: self.edits,
            revision: self.revision.clone(),
            source_file: self.source_file.clone(),
            is_forced: std::mem::take(&mut self.is_forced),
        })
    }

    /// Takes the result of a save, which is the file's new revision.
    pub(super) fn finish(&mut self, ticket: Ticket, result: Result<String, SaveError>) -> Seen {
        let seen = self.sending.take().and_then(|sending| sending.seen);
        match result {
            Ok(revision) => {
                self.saved = ticket.edits;
                self.revision = revision;
                self.phase = Phase::Quiet;
            }
            Err(SaveError::Conflict) => {
                self.has_conflict = true;
                return Seen::Look;
            }
            Err(SaveError::Unfaithful) => self.phase = Phase::Unfaithful,
            Err(SaveError::Failed(reason)) => self.phase = Phase::Failed(reason),
        }
        // What was seen can be older than what was just written.
        match seen {
            Some(revision) if revision.as_ref() != Some(&self.revision) => Seen::Look,
            _ => Seen::Nothing,
        }
    }

    /// Takes what the file holds now, or `None` if it is gone.
    pub(super) fn seen(&mut self, found: Option<SourceDocument>) -> Seen {
        if let Some(sending) = &mut self.sending {
            sending.seen = Some(found.map(|found| found.revision));
            return Seen::Nothing;
        }
        let had_conflict = std::mem::take(&mut self.has_conflict);
        let Some(found) = found else {
            if !self.is_unsaved() {
                return Seen::Nothing;
            }
            self.phase = Phase::Deleted;
            return Seen::Asks;
        };
        self.source_file.clone_from(&found.source_file);
        if found.revision == self.revision {
            if had_conflict {
                self.phase = Phase::Failed("The note could not be saved.".into());
            } else if matches!(self.phase, Phase::Changed(_) | Phase::Deleted) {
                self.phase = Phase::Quiet;
            }
            return Seen::Nothing;
        }
        if self.is_unsaved() {
            self.phase = Phase::Changed(found);
            return Seen::Asks;
        }
        self.revision.clone_from(&found.revision);
        self.phase = Phase::Quiet;
        Seen::TakeIn(found)
    }

    /// The next save replaces the version that the bar shows.
    pub(super) fn keep_mine(&mut self) {
        if let Phase::Changed(theirs) = std::mem::replace(&mut self.phase, Phase::Quiet) {
            self.revision = theirs.revision;
        }
    }

    /// Gives up the unsaved edits for the version that the bar shows.
    pub(super) fn use_theirs(&mut self) -> Option<SourceDocument> {
        if !matches!(self.phase, Phase::Changed(_)) {
            return None;
        }
        let Phase::Changed(theirs) = std::mem::replace(&mut self.phase, Phase::Quiet) else {
            return None;
        };
        self.revision.clone_from(&theirs.revision);
        self.saved = self.edits;
        self.since = None;
        Some(theirs)
    }

    /// Only the save the user approved can bypass the read-back check.
    pub(super) fn save_anyway(&mut self) {
        if self.phase != Phase::Unfaithful {
            return;
        }
        self.is_forced = true;
        self.phase = Phase::Quiet;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(revision: &str) -> SourceDocument {
        SourceDocument {
            note_id: "notes/a".into(),
            source_file: "notes/a.md".into(),
            markdown: format!("text of {revision}"),
            revision: revision.into(),
        }
    }

    fn after(start: Instant, milliseconds: u64) -> Instant {
        start + Duration::from_millis(milliseconds)
    }

    #[test]
    fn opening_and_leaving_saves_nothing() {
        let now = Instant::now();
        let mut saving = Saving::new(&version("1"));
        assert!(!saving.is_unsaved());
        assert_eq!(saving.due(), None);
        assert!(saving.begin(now).is_none());
    }

    #[test]
    fn saves_a_second_after_the_last_edit() {
        let now = Instant::now();
        let mut saving = Saving::new(&version("1"));
        saving.edited(now);
        assert_eq!(saving.due(), Some(after(now, 1_000)));
        saving.edited(after(now, 700));
        assert_eq!(saving.due(), Some(after(now, 1_700)));
        let ticket = saving.begin(after(now, 1_700)).unwrap();
        assert_eq!(
            (&*ticket.revision, &*ticket.source_file),
            ("1", "notes/a.md")
        );
        assert_eq!(saving.due(), None);
        assert!(saving.is_unsaved());
        assert_eq!(saving.finish(ticket, Ok("2".into())), Seen::Nothing);
        assert!(!saving.is_unsaved());
        assert_eq!(saving.due(), None);
    }

    #[test]
    fn saves_every_ten_seconds_while_typing() {
        let now = Instant::now();
        let mut saving = Saving::new(&version("1"));
        for tenth in 0..=99 {
            saving.edited(after(now, tenth * 100));
        }
        assert_eq!(saving.due(), Some(after(now, 10_000)));
    }

    #[test]
    fn edits_during_a_save_go_into_the_next_one() {
        let now = Instant::now();
        let mut saving = Saving::new(&version("1"));
        saving.edited(now);
        let first = saving.begin(now).unwrap();
        saving.edited(after(now, 200));
        assert_eq!(saving.due(), None);
        assert!(saving.begin(after(now, 300)).is_none());
        saving.finish(first, Ok("2".into()));
        assert!(saving.is_unsaved());
        assert_eq!(saving.due(), Some(after(now, 1_200)));
        let second = saving.begin(after(now, 1_200)).unwrap();
        assert_eq!(second.revision, "2");
        saving.finish(second, Ok("3".into()));
        assert!(!saving.is_unsaved());
    }

    #[test]
    fn its_own_save_is_not_a_change_from_elsewhere() {
        let now = Instant::now();
        let mut saving = Saving::new(&version("1"));
        saving.edited(now);
        let ticket = saving.begin(now).unwrap();
        saving.finish(ticket, Ok("2".into()));
        assert_eq!(saving.seen(Some(version("2"))), Seen::Nothing);

        // The change can be noticed before the save has answered. What was
        // read then can be older than the save, so the file is read again.
        saving.edited(now);
        let ticket = saving.begin(now).unwrap();
        saving.edited(now);
        assert_eq!(saving.seen(Some(version("3"))), Seen::Nothing);
        assert_eq!(saving.finish(ticket, Ok("3".into())), Seen::Nothing);
        let ticket = saving.begin(now).unwrap();
        assert_eq!(saving.seen(Some(version("3"))), Seen::Nothing);
        assert_eq!(saving.finish(ticket, Ok("4".into())), Seen::Look);
        assert_eq!(saving.seen(Some(version("4"))), Seen::Nothing);
    }

    #[test]
    fn another_version_is_taken_in_when_nothing_is_unsaved() {
        let now = Instant::now();
        let mut saving = Saving::new(&version("1"));
        assert_eq!(saving.seen(Some(version("2"))), Seen::TakeIn(version("2")));
        assert_eq!(saving.seen(Some(version("2"))), Seen::Nothing);
        saving.edited(now);
        assert_eq!(saving.begin(now).unwrap().revision, "2");
    }

    #[test]
    fn another_version_asks_when_something_is_unsaved_and_nothing_is_saved_meanwhile() {
        let now = Instant::now();
        let mut saving = Saving::new(&version("1"));
        saving.edited(now);
        assert_eq!(saving.seen(Some(version("2"))), Seen::Asks);
        assert_eq!(saving.phase(), &Phase::Changed(version("2")));
        saving.edited(after(now, 100));
        assert_eq!(saving.due(), None);
        assert!(saving.begin(after(now, 5_000)).is_none());
        assert_eq!(saving.seen(Some(version("3"))), Seen::Asks);
        assert_eq!(saving.phase(), &Phase::Changed(version("3")));
        // Someone put the version back that this note was opened with.
        assert_eq!(saving.seen(Some(version("1"))), Seen::Nothing);
        assert_eq!(saving.phase(), &Phase::Quiet);
        assert!(saving.due().is_some());
    }

    #[test]
    fn another_version_during_a_save_asks_after_it_fails() {
        let now = Instant::now();
        let mut saving = Saving::new(&version("1"));
        saving.edited(now);
        let ticket = saving.begin(now).unwrap();
        assert_eq!(saving.finish(ticket, Err(SaveError::Conflict)), Seen::Look);
        assert_eq!(saving.due(), None);
        assert_eq!(saving.seen(Some(version("2"))), Seen::Asks);
        assert_eq!(saving.phase(), &Phase::Changed(version("2")));
    }

    #[test]
    fn a_conflict_without_another_version_is_a_failure() {
        let now = Instant::now();
        let mut saving = Saving::new(&version("1"));
        saving.edited(now);
        let ticket = saving.begin(now).unwrap();
        saving.finish(ticket, Err(SaveError::Conflict));
        assert_eq!(saving.seen(Some(version("1"))), Seen::Nothing);
        assert!(matches!(saving.phase(), Phase::Failed(_)));
        assert_eq!(saving.due(), None);
        assert!(saving.begin(now).is_some());
    }

    #[test]
    fn keep_mine_saves_over_the_version_that_was_shown() {
        let now = Instant::now();
        let mut saving = Saving::new(&version("1"));
        saving.edited(now);
        saving.seen(Some(version("2")));
        saving.keep_mine();
        assert_eq!(saving.phase(), &Phase::Quiet);
        let ticket = saving.begin(now).unwrap();
        assert_eq!(ticket.revision, "2");
        // It changed once more before this was written.
        saving.finish(ticket, Err(SaveError::Conflict));
        assert_eq!(saving.seen(Some(version("3"))), Seen::Asks);
    }

    #[test]
    fn the_other_version_can_be_chosen() {
        let now = Instant::now();
        let mut saving = Saving::new(&version("1"));
        saving.edited(now);
        saving.seen(Some(version("2")));
        assert_eq!(saving.use_theirs(), Some(version("2")));
        assert!(!saving.is_unsaved());
        saving.edited(now);
        assert_eq!(saving.begin(now).unwrap().revision, "2");
    }

    #[test]
    fn a_failed_save_is_tried_again_after_the_next_edit() {
        let now = Instant::now();
        let mut saving = Saving::new(&version("1"));
        saving.edited(now);
        let ticket = saving.begin(now).unwrap();
        saving.finish(ticket, Err(SaveError::Failed("The disk is full.".into())));
        assert_eq!(saving.phase(), &Phase::Failed("The disk is full.".into()));
        assert!(saving.is_unsaved());
        assert_eq!(saving.due(), None);
        saving.edited(after(now, 5_000));
        assert_eq!(saving.due(), Some(after(now, 6_000)));
        let ticket = saving.begin(after(now, 6_000)).unwrap();
        saving.finish(ticket, Ok("2".into()));
        assert_eq!(saving.phase(), &Phase::Quiet);
    }

    #[test]
    fn a_note_that_would_look_different_waits_for_save_anyway() {
        let now = Instant::now();
        let mut saving = Saving::new(&version("1"));
        saving.edited(now);
        let ticket = saving.begin(now).unwrap();
        assert!(!ticket.is_forced);
        saving.finish(ticket, Err(SaveError::Unfaithful));
        assert_eq!(saving.phase(), &Phase::Unfaithful);
        assert_eq!(saving.due(), None);
        saving.save_anyway();
        let forced = saving.begin(now).unwrap();
        assert!(forced.is_forced);
        saving.edited(now);
        saving.finish(forced, Ok("2".into()));
        assert!(!saving.begin(now).unwrap().is_forced);
    }

    #[test]
    fn a_moved_file_is_saved_where_it_is_now() {
        let now = Instant::now();
        let mut saving = Saving::new(&version("1"));
        saving.edited(now);
        let moved = SourceDocument {
            source_file: "notes/b.md".into(),
            ..version("1")
        };
        assert_eq!(saving.seen(Some(moved)), Seen::Nothing);
        assert_eq!(saving.begin(now).unwrap().source_file, "notes/b.md");
    }

    #[test]
    fn a_deleted_file_asks_only_when_something_is_unsaved() {
        let now = Instant::now();
        let mut saving = Saving::new(&version("1"));
        assert_eq!(saving.seen(None), Seen::Nothing);
        saving.edited(now);
        assert_eq!(saving.seen(None), Seen::Asks);
        assert_eq!(saving.phase(), &Phase::Deleted);
        assert!(saving.begin(now).is_none());
        // It was put back from the trash.
        assert_eq!(saving.seen(Some(version("1"))), Seen::Nothing);
        assert!(saving.begin(now).is_some());
    }

    #[test]
    fn a_save_is_slow_after_a_second() {
        let now = Instant::now();
        let mut saving = Saving::new(&version("1"));
        assert!(!saving.is_slow(now));
        saving.edited(now);
        let _ticket = saving.begin(now).unwrap();
        assert!(!saving.is_slow(after(now, 900)));
        assert!(saving.is_slow(after(now, 1_000)));
    }
}

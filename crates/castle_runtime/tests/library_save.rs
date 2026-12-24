//! End-to-end timings for local edits, including publication to the app.
//! Run with cargo test -p castle-runtime --test library_save -- --ignored --nocapture

use std::{
    fs,
    sync::{Arc, mpsc::Receiver},
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use castle_runtime::{
    AppSnapshot, LibrarySession, LibrarySessionOptions, RuntimeEvent, SaveSourceInput,
    ServiceStatusKind, import_project,
};

fn wait_for_snapshot(events: &Receiver<RuntimeEvent>) -> Result<Arc<AppSnapshot>> {
    loop {
        match events.recv_timeout(Duration::from_secs(300))? {
            RuntimeEvent::LibraryReady { snapshot, .. }
            | RuntimeEvent::ContentChanged { snapshot, .. } => return Ok(snapshot),
            RuntimeEvent::ServiceStatus { status, .. }
                if status.kind == ServiceStatusKind::Unavailable =>
            {
                bail!("{}", status.message)
            }
            _ => {}
        }
    }
}

#[test]
#[ignore = "generates large portable projects and measures local disk I/O"]
fn save_one_note_in_a_large_library() -> Result<()> {
    for count in [1_000, 10_000, 50_000] {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("source");
        let notes = source.join("notes");
        fs::create_dir_all(&notes)?;
        for i in 0..count {
            fs::write(
                notes.join(format!("note-{i}.md")),
                format!("# Note {i}\n\nOriginal body.\n"),
            )?;
        }
        let project = temp.path().join("benchmark.castle");
        import_project(&source, &project)?;
        let start = Instant::now();
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            project,
            temp.path(),
            temp.path().join("cache"),
        ));
        let mut snapshot = wait_for_snapshot(&events)?;
        assert_eq!(snapshot.notes.len(), count);
        let open = start.elapsed();
        let client = session.client();
        let mut note = client.read_source("notes/note-0")?;
        let mut saves = Vec::new();
        for i in 0..3 {
            let input = SaveSourceInput {
                note_id: note.note_id.clone(),
                source_file: note.source_file.clone(),
                expected_revision: note.revision,
                markdown: format!("# Note 0\n\nChanged body {i}.\n"),
            };
            let start = Instant::now();
            note.revision = client.save_source(input)?.revision;
            let next = wait_for_snapshot(&events)?;
            assert!(next.sequence() > snapshot.sequence());
            snapshot = next;
            saves.push(start.elapsed());
        }
        saves.sort_unstable();
        eprintln!(
            "{count} notes, open {open:?}, median save {:?} over 3 edits",
            saves[1]
        );
        session.shutdown();
    }
    Ok(())
}

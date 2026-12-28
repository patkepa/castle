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
    for (count, nested) in [
        (1_000, false),
        (10_000, false),
        (50_000, false),
        (10_000, true),
    ] {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("source");
        let notes = source.join("notes");
        fs::create_dir_all(&notes)?;
        // Change the context of a shared backlink in a library with many folders.
        let link = if nested { " [[Note 42]]" } else { "" };
        let note_id = |i: usize| {
            if nested {
                format!("notes/group-{}/note-{i}", i / 50)
            } else {
                format!("notes/note-{i}")
            }
        };
        for i in 0..count {
            let path = source.join(note_id(i)).with_extension("md");
            if nested && i.is_multiple_of(50) {
                fs::create_dir_all(path.parent().unwrap())?;
            }
            fs::write(path, format!("# Note {i}\n\nOriginal body{link}.\n"))?;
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
        let mut note = client.read_source(note_id(0))?;
        let mut saves = Vec::new();
        for i in 0..3 {
            let input = SaveSourceInput {
                note_id: note.note_id.clone(),
                source_file: note.source_file.clone(),
                expected_revision: note.revision,
                markdown: format!("# Note 0\n\nChanged body {i}{link}.\n"),
            };
            let start = Instant::now();
            note.revision = client.save_source(input)?.revision;
            let next = wait_for_snapshot(&events)?;
            assert!(next.sequence() > snapshot.sequence());
            snapshot = next;
            saves.push(start.elapsed());
            if nested {
                let target = snapshot.note_content(&note_id(42)).unwrap();
                let backlink = target
                    .backlinks
                    .iter()
                    .find(|group| group.source_note_id == note.note_id)
                    .unwrap();
                assert_eq!(
                    backlink.occurrences[0].context,
                    format!("Changed body {i} Note 42.")
                );
            }
        }
        saves.sort_unstable();
        let layout = if nested {
            "linked notes in 200 folders"
        } else {
            "notes"
        };
        eprintln!(
            "{count} {layout}, open {open:?}, median save {:?} over 3 edits",
            saves[1]
        );
        session.shutdown();
    }
    Ok(())
}

#[test]
#[ignore = "measures search during publication of a large library"]
fn search_during_a_single_note_update() -> Result<()> {
    use castle_runtime::{SearchRequest, SearchScope};

    let temp = tempfile::tempdir()?;
    let source = temp.path().join("source");
    let notes = source.join("notes");
    fs::create_dir_all(&notes)?;
    let body = "Original body and some text about today's project. The next steps are to set the budget, book the tickets and finish the presentation.";
    for index in 0..10_000 {
        fs::write(
            notes.join(format!("note-{index}.md")),
            format!("# Note {index}\n\n{body}\n"),
        )?;
    }
    let project = temp.path().join("benchmark.castle");
    import_project(&source, &project)?;
    let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
        project,
        temp.path(),
        temp.path().join("cache"),
    ));
    let client = session.client();
    let first = wait_for_snapshot(&events)?;
    client.prepare_search_index(&first)?;
    let mut note = client.read_source("notes/note-0")?;
    for index in 0..3 {
        let term = format!("pineapple{index}");
        note.revision = client
            .save_source(SaveSourceInput {
                note_id: note.note_id.clone(),
                source_file: note.source_file.clone(),
                expected_revision: note.revision,
                markdown: format!("# Note 0\n\n{body} {term}.\n"),
            })?
            .revision;
        let snapshot = wait_for_snapshot(&events)?;
        let request = SearchRequest {
            query: term.clone(),
            limit: Some(12),
            ..Default::default()
        };
        let worker = client.clone();
        let pending = snapshot.clone();
        let start = Instant::now();
        let publisher = std::thread::spawn(move || {
            worker
                .prepare_search_index(&pending)
                .map(|()| start.elapsed())
        });
        // The palette starts searching after this debounce.
        std::thread::sleep(Duration::from_millis(140));
        let query = Instant::now();
        let result = client.search_if_ready(&snapshot, request.clone(), SearchScope::AllNotes)?;
        if let Some(response) = result {
            assert_eq!(response.results[0].note_id, note.note_id);
        } else {
            assert_eq!(snapshot.fallback_search(&term, 12)[0].id, note.note_id);
        }
        let latency = query.elapsed();
        let publication = publisher.join().unwrap()?;
        let ranked = client
            .search_if_ready(&snapshot, request, SearchScope::AllNotes)?
            .unwrap();
        assert_eq!(ranked.results[0].note_id, note.note_id);
        eprintln!(
            "10,000 notes, query at +140 ms took {latency:?}, publication took {publication:?}"
        );
    }
    session.shutdown();
    Ok(())
}

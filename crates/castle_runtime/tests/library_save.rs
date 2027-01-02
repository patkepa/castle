//! End-to-end timings for local edits, including publication to the app.
//! Run with cargo test -p castle-runtime --test library_save -- --ignored --nocapture

use std::{
    fs,
    sync::{Arc, mpsc::Receiver},
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use castle_runtime::{
    AppSnapshot, CreateTaskInput, LibrarySession, LibrarySessionOptions, RuntimeEvent,
    SaveSourceInput, ServiceStatusKind, TaskFields, import_project,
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
#[ignore = "generates 50 MiB of binary payloads with image paths"]
fn measure_image_project_storage() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("source");
    let assets = source.join("assets");
    fs::create_dir_all(&assets)?;
    fs::create_dir_all(source.join("notes"))?;
    for i in 0..100 {
        fs::write(
            source.join(format!("notes/n-{i}.md")),
            format!("# Note {i}\n"),
        )?;
    }
    // Measure extraction separately from image decoding.
    for i in 0..128 {
        fs::write(
            assets.join(format!("photo-{i}.webp")),
            vec![i as u8; 400 * 1024],
        )?;
    }
    let project = temp.path().join("images.castle");
    import_project(&source, &project)?;
    let start = Instant::now();
    let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
        &project,
        temp.path(),
        temp.path().join("cache"),
    ));
    let snapshot = wait_for_snapshot(&events)?;
    let open = start.elapsed();
    let sizes = fs::read_dir(snapshot.library_root().join("assets"))?
        .map(|entry| Ok(entry?.metadata()?.len()))
        .collect::<Result<Vec<_>>>()?;
    assert_eq!(sizes.len(), 128);
    let markers = sizes.iter().sum::<u64>();
    assert!(markers < 128 * 256);
    let start = Instant::now();
    let photo = snapshot.asset_path("/assets/photo-5.webp").unwrap();
    assert_eq!(fs::read(photo)?, vec![5; 400 * 1024]);
    eprintln!(
        "project {} B, open {open:?}, working image files {markers} B, first image {:?}",
        project.metadata()?.len(),
        start.elapsed()
    );
    session.shutdown();
    let mut library = castle_project::Library::open(&project)?;
    for i in 16..128 {
        fs::remove_file(library.root().join(format!("assets/photo-{i}.webp")))?;
    }
    let copy = temp.path().join("copy.castle");
    library.save_copy(&copy)?;
    let report = castle_project::Project::inspect(&copy)?;
    assert_eq!(report.local_chunk_bytes, 16 * 400 * 1024);
    eprintln!(
        "copy after removing 112 of 128 images {} B",
        report.file_bytes
    );
    Ok(())
}

#[test]
#[ignore = "generates about 50 MiB of Markdown and two local search generations"]
fn measure_large_project_storage() -> Result<()> {
    fn tree_size(root: &std::path::Path) -> Result<u64> {
        let mut bytes = 0;
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            bytes += if entry.file_type()?.is_dir() {
                tree_size(&entry.path())?
            } else {
                entry.metadata()?.len()
            };
        }
        Ok(bytes)
    }

    let temp = tempfile::tempdir()?;
    let source = temp.path().join("source");
    let folder = source.join("notes");
    fs::create_dir_all(&folder)?;
    let words = include_str!("../../../ARCHITECTURE.md")
        .split_whitespace()
        .filter(|s| s.chars().all(char::is_alphanumeric))
        .collect::<Vec<_>>();
    for i in 0..10_000 {
        let mut text = format!("# Note {i}\n\n");
        for word in words.iter().cycle().skip(i % words.len()) {
            text.push_str(word);
            text.push(' ');
            if text.len() >= 5_240 {
                break;
            }
        }
        fs::write(folder.join(format!("note-{i}.md")), text)?;
    }
    let project = temp.path().join("large.castle");
    let cache = temp.path().join("cache");
    import_project(&source, &project)?;
    eprintln!(
        "Markdown {} B, project {} B",
        tree_size(&source)?,
        project.metadata()?.len()
    );
    for warm in [false, true] {
        let start = Instant::now();
        let (session, events) =
            LibrarySession::spawn(LibrarySessionOptions::new(&project, temp.path(), &cache));
        let snapshot = wait_for_snapshot(&events)?;
        assert_eq!(snapshot.notes.len(), 10_000);
        eprintln!(
            "warm={warm}, open {:?}, working files {} B",
            start.elapsed(),
            tree_size(snapshot.library_root())?
        );
        if !warm {
            let client = session.client();
            let start = Instant::now();
            client.prepare_search_index(&snapshot)?;
            let initial = start.elapsed();
            for term in ["note-9934", "note-1234", "nowherezz", "castle", "note-9934"] {
                let start = Instant::now();
                let response = client.search(
                    &snapshot,
                    castle_runtime::SearchRequest {
                        query: term.to_owned(),
                        ..Default::default()
                    },
                )?;
                eprintln!(
                    "search {term:?} {:?}, hits {}",
                    start.elapsed(),
                    response.results.len()
                );
                if term.starts_with("note-") {
                    assert_eq!(response.results[0].note_id, format!("notes/{term}"));
                }
            }
            let mut note = client.read_source("notes/note-0")?;
            let original = note.markdown.clone();
            let mut times = Vec::new();
            let mut snapshot = snapshot;
            for i in 0..5 {
                let input = SaveSourceInput {
                    note_id: note.note_id.clone(),
                    source_file: note.source_file.clone(),
                    expected_revision: note.revision,
                    markdown: format!("{original}\n\nBenchmarkUpdate {i}.\n"),
                };
                let start = Instant::now();
                note.revision = client.save_source(input)?.revision;
                snapshot = wait_for_snapshot(&events)?;
                times.push(start.elapsed());
            }
            times.sort_unstable();
            let start = Instant::now();
            client.prepare_search_index(&snapshot)?;
            eprintln!(
                "median edit {:?}, index initial {initial:?}, update {:?}, search cache {} B",
                times[2],
                start.elapsed(),
                tree_size(&cache.join("knowledge"))?
            );
            let start = Instant::now();
            let response = client.search(
                &snapshot,
                castle_runtime::SearchRequest {
                    query: "BenchmarkUpdate".to_owned(),
                    ..Default::default()
                },
            )?;
            eprintln!("search after refresh {:?}", start.elapsed());
            assert_eq!(response.results[0].note_id, note.note_id);
        } else {
            assert!(
                session
                    .client()
                    .read_source("notes/note-0")?
                    .markdown
                    .ends_with("BenchmarkUpdate 4.\n")
            );
        }
        let start = Instant::now();
        session.shutdown();
        eprintln!(
            "shutdown {:?}, derived cache {} B",
            start.elapsed(),
            tree_size(&cache.join("compiled"))?
        );
    }
    Ok(())
}

#[test]
fn adding_tasks_leaves_unopened_notes_in_the_project() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("source");
    let folder = source.join("notes");
    fs::create_dir_all(&folder)?;
    for i in 0..520 {
        fs::write(folder.join(format!("note-{i}.md")), format!("# Note {i}\n"))?;
    }
    let project = temp.path().join("tasks.castle");
    import_project(&source, &project)?;
    let open = || {
        LibrarySession::spawn(LibrarySessionOptions::new(
            &project,
            temp.path(),
            temp.path().join("cache"),
        ))
    };
    let (session, events) = open();
    let first = wait_for_snapshot(&events)?;
    let notes = first.library_root().join("notes");
    assert_eq!(fs::read_dir(&notes)?.count(), 0);
    for n in 1..=2 {
        let start = Instant::now();
        session.client().create_task(CreateTaskInput {
            fields: TaskFields {
                title: "Call tomorrow".into(),
                ..Default::default()
            },
        })?;
        let snapshot = wait_for_snapshot(&events)?;
        eprintln!("Task {n} created in {:?}", start.elapsed());
        assert_eq!(snapshot.tasks.len(), n);
        assert_eq!(fs::read_dir(&notes)?.count(), 0);
    }
    session.shutdown();
    let (session, events) = open();
    let reopened = wait_for_snapshot(&events)?;
    assert_eq!(reopened.tasks.len(), 2);
    assert!(reopened.note_by_id("notes/note-519").is_some());
    session.shutdown();
    Ok(())
}

#[test]
fn large_sessions_extract_only_edited_notes_and_recover_from_a_damaged_cache() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("source");
    let folder = source.join("notes/group");
    fs::create_dir_all(&folder)?;
    for i in 0..520 {
        fs::write(
            folder.join(format!("note-{i}.md")),
            format!("# Note {i}\n\nOriginal content {i}.\n"),
        )?;
    }
    let project = temp.path().join("library.castle");
    let cache = temp.path().join("cache");
    import_project(&source, &project)?;
    let open = || LibrarySession::spawn(LibrarySessionOptions::new(&project, temp.path(), &cache));
    let (session, events) = open();
    let first = wait_for_snapshot(&events)?;
    let group = first.library_root().join("notes/group");
    let count = |s: &AppSnapshot| {
        s.folders
            .iter()
            .find(|f| f.directory == ["group"])
            .unwrap()
            .entry_count
    };
    assert_eq!(first.notes.len(), 520);
    assert_eq!(count(&first), 520);
    assert_eq!(fs::read_dir(&group)?.count(), 0);
    let client = session.client();
    client.prepare_search_index(&first)?;
    let note = client.read_source("notes/group/note-0")?;
    assert!(note.markdown.contains("Original content 0"));
    let input = SaveSourceInput {
        note_id: note.note_id,
        source_file: note.source_file,
        expected_revision: note.revision,
        markdown: "# Note 0\n\nThe updated text.\n".into(),
    };
    client.save_source(input.clone())?;
    let changed = wait_for_snapshot(&events)?;
    assert_eq!(count(&changed), 520);
    assert!(client.save_source(input).is_err());
    assert_eq!(fs::read_dir(&group)?.count(), 1);
    let copy = temp.path().join("copy.castle");
    client.save_project_copy(copy.clone())?;
    let exported = temp.path().join("exported");
    castle_project::Project::open(&copy)?.export(&exported)?;
    assert_eq!(fs::read_dir(exported.join("notes/group"))?.count(), 520);
    assert_eq!(
        fs::read(exported.join("notes/group/note-500.md"))?,
        fs::read(folder.join("note-500.md"))?
    );
    session.shutdown();
    let path = fs::read_dir(cache.join("compiled"))?
        .next()
        .unwrap()?
        .path();
    for corrupt in [false, true] {
        if corrupt {
            fs::write(&path, b"broken cache")?;
        }
        let (session, events) = open();
        let snapshot = wait_for_snapshot(&events)?;
        assert_eq!(snapshot.notes.len(), 520);
        assert_eq!(count(&snapshot), 520);
        assert_eq!(
            snapshot.fallback_search("updated text", 3)[0].id,
            "notes/group/note-0"
        );
        assert!(
            session
                .client()
                .read_source("notes/group/note-0")?
                .markdown
                .contains("updated text")
        );
        session.shutdown();
    }
    Ok(())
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

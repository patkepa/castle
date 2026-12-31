use super::*;

const TEST_HOST: &str = "iroh://5866666666666666666666666666666666666666666666666666666666666666";

#[test]
fn one_format_compresses_edits_and_preserves_the_outbox_only_for_compaction() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("original.castle");
    Project::create(&file)?;
    let fresh = Project::inspect(&file)?;
    assert_eq!(fresh.version, PROJECT_VERSION);
    assert!(!fresh.sync_enabled);
    let mut library = Library::open(&file)?;
    let note = library.root.join("notes/offline.md");
    fs::write(&note, "Private first draft\n".repeat(8192))?;
    library.commit()?;
    library.project.enable_sync(TEST_HOST)?;
    let latest = "# Final\n\nPolski tekst ółść\n".repeat(4096);
    fs::write(&note, &latest)?;
    library.commit()?;
    let original = &library.project;
    original
        .rt
        .block_on(original.db.execute("UPDATE project SET cursor=42", ()))?;
    let cursor = |project: &Project| -> Result<i64> {
        project.rt.block_on(async {
            Ok(project
                .db
                .query("SELECT cursor FROM project", ())
                .await?
                .next()
                .await?
                .context("Missing project")?
                .get::<i64>(0)?)
        })
    };
    let before = original.storage_report()?;
    assert_eq!(before.version, fresh.version);
    assert!(before.sync_enabled);
    assert!(before.stored_pending_text_bytes < before.pending_text_bytes / 2);
    assert!(before.stored_text_bytes < latest.len() as u64 / 2);
    let pending = |project: &Project| -> Result<Vec<_>> {
        let mut sequence = 0;
        let mut changes = vec![];
        while let Some((next, change)) =
            project.rt.block_on(sync::pending(&project.db, sequence))?
        {
            sequence = next;
            changes.push((next, change));
        }
        Ok(changes)
    };
    let queued = pending(original)?;
    assert!(queued.last().unwrap().1.parent_pending);
    let compact = temp.path().join("compact.castle");
    original.compact_into(&compact)?;
    let compacted = Project::open(&compact)?;
    assert_eq!(compacted.header()?, original.header()?);
    assert_eq!(pending(&compacted)?, queued);
    assert_eq!(compacted.sync_endpoint(), Some(TEST_HOST));
    assert_eq!(cursor(&compacted)?, 42);
    let report = compacted.storage_report()?;
    assert_eq!(report.version, fresh.version);
    assert!(report.sync_enabled);
    assert_eq!(report.pending_text_bytes, before.pending_text_bytes);
    assert_eq!(
        report.stored_pending_text_bytes,
        before.stored_pending_text_bytes
    );
    assert!(report.stored_text_bytes < latest.len() as u64 / 2);
    let independent = temp.path().join("copy.castle");
    compacted.publish_copy(&independent)?;
    assert!(compacted.publish_copy(&independent).is_err());
    let copy = Project::inspect(&independent)?;
    assert_eq!(copy.version, fresh.version);
    assert!(!copy.sync_enabled);
    assert_eq!(copy.pending_operations, 0);
    let reopened = Library::open(&independent)?;
    assert_eq!(cursor(&reopened.project)?, 0);
    assert_ne!(original.project_id()?, reopened.project.project_id()?);
    assert_eq!(
        fs::read_to_string(reopened.root.join("notes/offline.md"))?,
        latest
    );
    assert_eq!(pending(original)?, queued);
    Ok(())
}

#[test]
fn compact_copies_drop_deleted_binary_pages_and_abort_on_corruption() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("source.castle");
    Project::create(&file)?;
    let mut library = Library::open(&file)?;
    let path = library.root.join("old.bin");
    let marker = b"Removed attachment contents";
    fs::write(&path, marker.repeat(50000))?;
    library.commit()?;
    fs::remove_file(&path)?;
    fs::write(library.root.join("kept.bin"), b"keep")?;
    library.commit()?;
    let independent = temp.path().join("copy.castle");
    library.save_copy(&independent)?;
    let compact = fs::read(&independent)?;
    assert!(compact.len() < file.metadata()?.len() as usize / 2);
    assert!(!compact.windows(marker.len()).any(|bytes| bytes == marker));
    assert_eq!(Project::inspect(&independent)?.local_chunk_bytes, 4);
    library
        .project
        .rt
        .block_on(library.project.db.execute("DELETE FROM chunk", ()))?;
    let failed = temp.path().join("failed.castle");
    assert!(library.project.publish_copy(&failed).is_err());
    assert!(!failed.exists());
    Ok(())
}

#[test]
fn rejects_invalid_or_oversized_compressed_text() -> Result<()> {
    let frame = zstd::bulk::compress(&[b'a'; 4096], 3)?;
    assert!(storage::decode_text(turso::Value::Blob(frame.clone()), 32).is_err());
    assert!(storage::decode_text(turso::Value::Blob(frame), MAX_TEXT + 1).is_err());
    assert!(storage::decode_text(turso::Value::Blob(vec![0; 128]), 1024).is_err());
    Ok(())
}

#[test]
fn viewing_large_images_keeps_the_worktree_and_export_intact() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("source");
    fs::create_dir_all(root.join("assets"))?;
    let bytes = vec![42; 400 * 1024];
    fs::write(root.join("assets/photo.webp"), &bytes)?;
    let file = dir.path().join("library.castle");
    Project::import(&root, &file)?;
    let (mut library, _) = Library::open_app(&file)?;
    let path = library.root.join("assets/photo.webp");
    let marker = fs::read(&path)?;
    assert!(marker.len() < 256);
    let before = library.project.header()?;
    let resolver = library.image_resolver();
    let resolved = resolver.resolve(path.clone())?;
    assert_eq!(fs::read(&resolved)?, bytes);
    assert_eq!(resolver.resolve(path.clone())?, resolved);
    assert_eq!(fs::read(&path)?, marker);
    let copy = dir.path().join("copy.castle");
    library.save_copy(&copy)?;
    assert_eq!(library.project.header()?, before);
    drop(library);
    assert!(!resolved.exists());
    let reopened = Library::open(&copy)?;
    assert_eq!(fs::read(reopened.root.join("assets/photo.webp"))?, bytes);
    Ok(())
}

#[test]
fn rejects_invalid_endpoints_before_any_transfer() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("project.castle");
    Project::create(&file)?;
    let mut project = Project::open(&file)?;
    assert!(project.enable_sync("https://castle.example").is_err());
    project.rt.block_on(
        project
            .db
            .execute("UPDATE project SET endpoint='https://castle.example'", ()),
    )?;
    project.checkpoint()?;
    drop(project);
    assert!(Project::open(&file).is_err());
    Ok(())
}

#[test]
fn each_sample_installation_gets_an_independent_project() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("sample.castle");
    Project::create(&source)?;
    let original = Project::open(&source)?.project_id()?;
    let mut ids = HashSet::from([original.clone()]);
    for name in ["first.castle", "second.castle"] {
        let dest = temp.path().join(name);
        Project::install_sample(&source, &dest)?;
        assert!(ids.insert(Project::open(&dest)?.project_id()?));
        assert!(Library::open(&dest)?.root().join("notes").is_dir());
        assert!(Project::install_sample(&source, &dest).is_err());
    }
    assert_eq!(Project::open(&source)?.project_id()?, original);
    Ok(())
}

#[test]
fn added_images_are_readable_in_the_live_library_and_after_reopening() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("test.castle");
    Project::create(&path)?;
    let image = temp.path().join("photo 1.PNG");
    let bytes = b"\x89PNG\r\n\x1a\n";
    fs::write(&image, bytes)?;
    let mut library = Library::open_live(&path)?;
    let name = library.add_media(&image)?;
    assert_eq!(name, "assets/photo 1.PNG");
    assert_eq!(fs::read(library.root.join(&name))?, bytes);
    fs::write(&image, b"different contents")?;
    assert!(library.add_media(&image).is_err());
    drop(library);
    let library = Library::open_live(&path)?;
    assert_eq!(fs::read(library.root.join(name))?, bytes);
    Ok(())
}

#[test]
fn live_libraries_require_a_project_file_even_for_test_fixtures() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let folder = dir.path().join("folder.castle");
    fs::create_dir(&folder)?;
    assert!(Library::open_live(&folder).is_err());
    Ok(())
}

#[test]
fn import_detects_sources_changed_during_validation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("source");
    fs::create_dir(&root)?;
    fs::write(root.join("note.md"), "original")?;
    let destination = dir.path().join("library.castle");
    let result = Project::import_with_validation(&root, &destination, |source| {
        fs::write(source.join("note.md"), "edited during import")?;
        Ok(())
    });
    assert!(result.is_err());
    assert!(!destination.exists());
    assert_eq!(
        fs::read_to_string(root.join("note.md"))?,
        "edited during import"
    );
    Ok(())
}

#[test]
fn round_trip_preserves_documents_empty_folders_and_shared_payloads() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("source");
    fs::create_dir_all(root.join(".castle"))?;
    fs::create_dir(root.join("empty"))?;
    let body = b"---\r\ntitle: Castle\r\n---\r\n";
    fs::write(root.join("note.md"), body)?;
    let bytes = [vec![1; CHUNK], vec![2; 55]].concat();
    fs::write(root.join("movie.mp4"), &bytes)?;
    fs::write(root.join("again.mp4"), &bytes)?;
    fs::write(root.join(".castle/settings.toml"), b"# test")?;
    let path = dir.path().join("example.castle");
    Project::import(&root, &path)?;
    let project = Project::open(&path)?;
    assert!(Project::open(&path).is_err());
    let mut slice = Vec::new();
    project.read_range("movie.mp4", CHUNK as u64 - 2, 4, &mut slice)?;
    assert_eq!(slice, [1, 1, 2, 2]);
    assert!(
        project
            .read_range("movie.mp4", u64::MAX, 1, &mut Vec::new())
            .is_err()
    );
    let count = project.rt.block_on(async {
        project
            .db
            .query("SELECT COUNT(*) FROM chunk", ())
            .await?
            .next()
            .await?
            .unwrap()
            .get::<i64>(0)
    })?;
    assert_eq!(count, 2);
    let output = dir.path().join("output");
    project.export(&output)?;
    assert_eq!(fs::read(output.join("note.md"))?, body);
    assert_eq!(fs::read(output.join("again.mp4"))?, bytes);
    assert!(output.join("empty").is_dir());
    assert_eq!(fs::read(output.join(".castle/settings.toml"))?, b"# test");
    assert!(project.export(&output).is_err());
    assert!(Project::import(&root, &path).is_err());
    Ok(())
}

#[test]
fn extracts_verified_markdown_across_batches_and_rejects_corruption() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("source");
    fs::create_dir_all(root.join("notes"))?;
    for i in 0..513 {
        fs::write(root.join(format!("notes/{i:03}.md")), format!("# Note {i}"))?;
    }
    fs::write(root.join("notes/last.mdx"), "Last")?;
    fs::write(root.join("notes/other.txt"), "Other")?;
    let path = dir.path().join("test.castle");
    Project::import(&root, &path)?;
    let project = Project::open(&path)?;
    let output = dir.path().join("output");
    let mut sources = BTreeMap::new();
    project.rt.block_on(project.extract_entries(
        &output,
        false,
        Selection::All,
        Some(&mut sources),
        None,
    ))?;
    assert_eq!(sources.len(), 514);
    for i in [0, 255, 511, 512] {
        let name = format!("notes/{i:03}.md");
        let dest = output.join(&name);
        assert_eq!(sources[&dest], format!("# Note {i}"));
        assert_eq!(fs::read_to_string(&dest)?, sources[&dest]);
        assert_eq!(
            dest.metadata()?.modified()?,
            root.join(name).metadata()?.modified()?
        );
    }
    assert_eq!(sources[&output.join("notes/last.mdx")], "Last");
    assert_eq!(fs::read_to_string(output.join("notes/other.txt"))?, "Other");

    project.rt.block_on(project.db.execute(
        "UPDATE entry SET source='# Note 000' WHERE path='notes/255.md'",
        (),
    ))?;
    let destination = dir.path().join("corrupt");
    let error = project.export(&destination).unwrap_err();
    assert!(error.to_string().contains("255.md"));
    assert!(!destination.exists());
    Ok(())
}

#[test]
fn acknowledged_edit_is_portable_and_copy_does_not_overwrite() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("source");
    fs::create_dir(&root)?;
    fs::write(root.join("note.md"), "first")?;
    let file = dir.path().join("test.castle");
    Project::import(&root, &file)?;
    let mut opened = Library::open(&file)?;
    fs::write(opened.root().join("note.md"), "second")?;
    fs::create_dir(opened.root().join("notes"))?;
    fs::write(opened.root().join("notes/new.md"), "new")?;
    opened.commit()?;
    let copy = dir.path().join("second.castle");
    opened.save_copy(&copy)?;
    assert!(opened.save_copy(&copy).is_err());
    drop(opened);
    // Copy only the main file, without any adjacent journal.
    let moved = dir.path().join("moved.castle");
    fs::copy(&file, &moved)?;
    for src in [copy, moved] {
        let project = Library::open(&src)?;
        assert_eq!(fs::read(project.root().join("note.md"))?, b"second");
        assert_eq!(fs::read(project.root().join("notes/new.md"))?, b"new");
    }
    Ok(())
}

#[test]
fn unsafe_entry_cannot_escape_export() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("empty");
    fs::create_dir(&root)?;
    let path = dir.path().join("bad.castle");
    Project::import(&root, &path)?;
    let project = Project::open(&path)?;
    project.rt.block_on(project.db.execute(
        "INSERT INTO entry(path,kind,modified_ns,size) VALUES('../outside','directory',0,0)",
        (),
    ))?;
    assert!(project.export(&dir.path().join("destination")).is_err());
    assert!(!dir.path().join("outside").exists());
    Ok(())
}

#[test]
fn text_saves_skip_chunk_cleanup_unless_they_replace_binary_data() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("cleanup.castle");
    Project::create(&file)?;
    let mut lib = Library::open(&file)?;
    fs::write(lib.root().join("notes/plan.md"), "first")?;
    fs::write(lib.root().join("notes/data.md"), [0xff])?;
    lib.commit()?;
    drop(lib);

    let mut lib = Library::open(&file)?;
    let state = |lib: &Library| -> Result<(i64, i64)> {
        let p = &lib.project;
        p.rt.block_on(async {
            let row =
                p.db.query(
                    "SELECT pending,(SELECT count(*) FROM chunk) FROM cleanup",
                    (),
                )
                .await?
                .next()
                .await?
                .unwrap();
            Ok((row.get(0)?, row.get(1)?))
        })
    };
    fs::write(lib.root().join("notes/plan.md"), "second")?;
    lib.commit_live_edit()?;
    assert_eq!(state(&lib)?, (0, 1));
    fs::write(lib.root().join("notes/data.md"), "plain text")?;
    lib.commit_live_edit()?;
    assert_eq!(state(&lib)?, (1, 1));
    drop(lib);
    let reopened = Library::open(&file)?;
    assert_eq!(state(&reopened)?, (0, 0));
    assert_eq!(
        fs::read(reopened.root().join("notes/data.md"))?,
        b"plain text"
    );
    Ok(())
}

#[test]
fn recovers_unpublished_chunks_on_reopen() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("empty");
    fs::create_dir(&root)?;
    let path = dir.path().join("recover.castle");
    Project::import(&root, &path)?;
    let p = Project::open(&path)?;
    p.rt.block_on(p.db.execute_batch(
        "UPDATE cleanup SET pending=1; INSERT INTO chunk VALUES('orphan',zeroblob(16));",
    ))?;
    drop(p);
    let p = Project::open(&path)?;
    let count = p.rt.block_on(async {
        p.db.query("SELECT count(*) FROM chunk", ())
            .await?
            .next()
            .await?
            .unwrap()
            .get::<i64>(0)
    })?;
    assert_eq!(count, 0);
    Ok(())
}

#[test]
fn rejects_unsupported_project_versions_before_cleanup() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for version in [1, 2, 3, 4, 999] {
        let path = dir.path().join(format!("v{version}.castle"));
        Project::create(&path)?;
        let project = Project::open(&path)?;
        project
            .rt
            .block_on(project.db.execute("UPDATE cleanup SET pending=1", ()))?;
        project.rt.block_on(
            project
                .db
                .execute("UPDATE project SET version=?", [version]),
        )?;
        project.checkpoint()?;
        drop(project);
        let before = fs::read(&path)?;
        let error = Project::open(&path)
            .err()
            .context("unexpectedly opened a different project version")?;
        assert!(
            error
                .to_string()
                .contains("Unsupported Castle project version")
        );
        assert!(Project::inspect(&path).is_err());
        assert_eq!(fs::read(&path)?, before);
    }
    Ok(())
}

#[test]
fn offline_changes_survive_reopen_and_copies_start_independent() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("shared.castle");
    Project::create(&file)?;
    let mut project = Project::open(&file)?;
    project.enable_sync(TEST_HOST)?;
    let id = project.header()?.0;
    drop(project);
    let mut library = Library::open(&file)?;
    fs::write(library.root().join("notes/task.md"), "draft")?;
    library.commit()?;
    fs::rename(
        library.root().join("notes/task.md"),
        library.root().join("notes/renamed.md"),
    )?;
    library.commit()?;
    fs::remove_file(library.root().join("notes/renamed.md"))?;
    library.commit()?;
    let copy = dir.path().join("independent.castle");
    library.save_copy(&copy)?;
    drop(library);
    let project = Project::open(&file)?;
    project.rt.block_on(async {
        let mut rows = project.db.query("SELECT identity,parent,operation,kind FROM sync_change WHERE path LIKE '%.md' ORDER BY sequence", ()).await?;
        let first = rows.next().await?.unwrap();
        let rename = rows.next().await?.unwrap();
        let delete = rows.next().await?.unwrap();
        assert_eq!(first.get::<String>(0)?, rename.get::<String>(0)?);
        assert_eq!(first.get::<String>(2)?, rename.get::<String>(1)?);
        assert_eq!(rename.get::<String>(2)?, delete.get::<String>(1)?);
        assert_eq!(delete.get::<String>(3)?, "deleted");
        Ok::<_,anyhow::Error>(())
    })?;
    let independent = Project::open(&copy)?;
    assert!(independent.sync_endpoint().is_none());
    assert_ne!(id, independent.header()?.0);
    Ok(())
}

#[test]
fn rewriting_a_source_before_renaming_it_preserves_sync_identity() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("test.castle");
    Project::create(&path)?;
    Project::open(&path)?.enable_sync(TEST_HOST)?;
    let mut lib = Library::open(&path)?;
    fs::write(lib.root().join("notes/first.md"), "before")?;
    lib.commit()?;
    fs::write(lib.root().join("notes/second.md"), "after")?;
    fs::remove_file(lib.root().join("notes/first.md"))?;
    lib.record_move("notes/first.md", "notes/second.md");
    lib.commit()?;
    let p = &lib.project;
    p.rt.block_on(async {
        let mut rows = p.db.query("SELECT identity,parent,operation,source FROM sync_change WHERE kind!='directory' ORDER BY sequence", ()).await?;
        let create = rows.next().await?.unwrap();
        let moved = rows.next().await?.unwrap();
        assert_eq!(create.get::<String>(0)?, moved.get::<String>(0)?);
        assert_eq!(create.get::<String>(2)?, moved.get::<String>(1)?);
        assert_eq!(moved.get::<String>(3)?, "after");
        assert!(rows.next().await?.is_none());
        Ok(())
    })
}

#[test]
fn local_projects_have_no_poll_deadline_and_sync_edits_change_status() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("idle.castle");
    Project::create(&path)?;
    let mut library = Library::open(&path)?;
    let poller = CloudPoller::default();
    assert!(library.checkpoint_deadline().is_none());
    assert!(poller.deadline(&library).is_none());
    assert!(library.sync_revision().is_none());
    library.project.enable_sync(TEST_HOST)?;
    assert!(
        poller
            .deadline(&library)
            .is_some_and(|at| at <= Instant::now())
    );
    let initial = library.sync_revision().unwrap();
    fs::write(library.root().join("notes/plan.md"), "Plan")?;
    library.commit_created_file("notes/plan.md")?;
    assert_eq!(library.sync_revision(), Some(initial + 1));
    assert!(poller.status(&library)?["pending"].as_u64().unwrap() > 0);
    Ok(())
}

#[test]
fn a_busy_checkpoint_retries_only_the_checkpoint_after_an_edit() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("busy.castle");
    Project::create(&path)?;
    let mut library = Library::open(&path)?;
    let before = library.project.header()?.1;
    // Keep an older read snapshot open across the commit, like a slow media reader.
    let reader = library.project.database.connect()?;
    library.project.rt.block_on(async {
        reader.execute("BEGIN", ()).await?;
        reader
            .query("SELECT revision FROM project", ())
            .await?
            .next()
            .await?
            .unwrap();
        Ok::<_, anyhow::Error>(())
    })?;
    let file = "notes/plan.md";
    fs::write(library.root().join(file), "Plan")?;
    library.commit_created_file(file)?;
    assert_eq!(library.project.header()?.1, before + 1);
    assert!(library.checkpoint_warning().is_some());
    assert!(library.checkpoint_deadline().is_some());
    library
        .project
        .rt
        .block_on(reader.execute("ROLLBACK", ()))?;
    drop(reader);
    // A retry must not commit an unrelated edit made since the first write.
    fs::write(library.root().join(file), "Uncommitted draft")?;
    library.pending_checkpoint.as_mut().unwrap().retry_at = Instant::now();
    library.retry_checkpoint();
    assert!(library.checkpoint_warning().is_none());
    assert!(library.checkpoint_deadline().is_none());
    assert_eq!(library.project.header()?.1, before + 1);
    let copy = temp.path().join("copy.castle");
    fs::copy(&path, &copy)?;
    let reopened = Library::open(&copy)?;
    assert_eq!(fs::read_to_string(reopened.root().join(file))?, "Plan");
    Ok(())
}

#[test]
fn scanned_source_edits_commit_once_and_keep_other_changes_detectable() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("notes.castle");
    Project::create(&project)?;
    Project::open(&project)?.enable_sync(TEST_HOST)?;
    let mut library = Library::open(&project)?;
    let before = library.project.header()?.1;
    let note = library.root.join("notes/one.md");
    let other = library.root.join("notes/other.md");
    fs::write(&note, "First")?;
    let scan = library.scan_live_files(|_, _| {})?;
    library.commit_live_file(scan, Some(&note))?;
    assert!(library.upload_requested);
    assert_eq!(library.project.header()?.1, before + 1);
    library.upload_requested = false;

    let unchanged = library
        .unchanged_live_files(|_, _| true)
        .expect("clean worktree");
    library.commit_live_file(unchanged, None)?;
    assert!(!library.upload_requested);
    assert_eq!(library.project.header()?.1, before + 1);

    assert!(library.unchanged_live_files(|_, _| false).is_none());
    let scan = library
        .unchanged_live_files(|_, _| true)
        .expect("clean worktree");
    fs::write(&note, "Second")?;
    fs::write(&other, "Arrived while saving")?;
    library.commit_live_file(scan, Some(&note))?;
    assert!(library.upload_requested);
    assert_eq!(library.project.header()?.1, before + 2);

    // A preceding change in the working tree must join the next commit.
    assert!(library.unchanged_live_files(|_, _| true).is_none());
    let scan = library.scan_live_files(|_, _| {})?;
    fs::write(&note, "Third")?;
    library.commit_live_file(scan, Some(&note))?;
    library.commit()?;
    assert_eq!(library.project.header()?.1, before + 3);
    drop(library);
    let reopened = Library::open(&project)?;
    assert_eq!(
        fs::read_to_string(reopened.root.join("notes/one.md"))?,
        "Third"
    );
    assert_eq!(
        fs::read_to_string(reopened.root.join("notes/other.md"))?,
        "Arrived while saving"
    );
    Ok(())
}

#[test]
fn failed_journal_write_rolls_back_content_and_can_be_retried() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("offline.castle");
    Project::create(&file)?;
    let mut p = Project::open(&file)?;
    p.enable_sync(TEST_HOST)?;
    drop(p);
    let mut lib = Library::open(&file)?;
    fs::write(lib.root().join("notes/new.md"), "keep my edit")?;
    let p = &lib.project;
    p.rt.block_on(p.db.execute("ALTER TABLE sync_change RENAME TO unavailable", ()))?;
    assert!(lib.commit().is_err());
    assert!(!lib.upload_requested);
    let p = &lib.project;
    p.rt.block_on(async {
        assert!(
            p.db.query("SELECT path FROM entry WHERE path='notes/new.md'", ())
                .await?
                .next()
                .await?
                .is_none()
        );
        p.db.execute("ALTER TABLE unavailable RENAME TO sync_change", ())
            .await?;
        Ok::<_, anyhow::Error>(())
    })?;
    lib.commit()?;
    assert!(lib.upload_requested);
    lib.upload_requested = false;
    lib.commit()?;
    assert!(!lib.upload_requested);
    drop(lib);
    let lib = Library::open(&file)?;
    assert_eq!(
        fs::read_to_string(lib.root().join("notes/new.md"))?,
        "keep my edit"
    );
    assert!(lib.sync_status()?["pending"].as_u64().unwrap() >= 2);
    Ok(())
}

#[test]
fn import_pending_edits_keeps_the_last_version_and_reassembles_attachments() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let original = dir.path().join("shared.castle");
    let archive = dir.path().join("pending.castle");
    let recovered = dir.path().join("recovered.castle");
    Project::create(&original)?;
    Project::open(&original)?.enable_sync(TEST_HOST)?;
    let mut library = Library::open(&original)?;
    let root = library.root().to_owned();
    fs::write(root.join("notes/first.md"), "one")?;
    fs::write(root.join("notes/gone.md"), "removed")?;
    let binary = [vec![45; CHUNK], vec![72; 43]].concat();
    fs::write(root.join("movie.mp4"), &binary)?;
    library.commit()?;
    fs::rename(root.join("notes/first.md"), root.join("notes/last.md"))?;
    fs::write(root.join("notes/last.md"), "second")?;
    fs::remove_file(root.join("notes/gone.md"))?;
    library.commit()?;
    library.export_pending(&archive)?;
    let original_archive = fs::read(&archive)?;
    let summary = import_recovery(&archive, &recovered)?;
    assert_eq!(summary.deleted, 1);
    assert_eq!(summary.restored, 3);
    assert_eq!(fs::read(&archive)?, original_archive);
    assert!(Project::open(&recovered)?.sync_endpoint().is_none());
    let restored = Library::open(&recovered)?;
    assert_eq!(fs::read(restored.root().join("movie.mp4"))?, binary);
    assert_eq!(fs::read(restored.root().join("notes/last.md"))?, b"second");
    assert!(!restored.root().join("notes/gone.md").exists());
    assert!(!restored.root().join("notes/first.md").exists());
    assert!(import_recovery(&archive, &recovered).is_err());
    assert!(import_recovery(&archive, &original).is_err());
    Ok(())
}

#[test]
fn invalid_archives_do_not_publish_any_files() -> Result<()> {
    use castle_sync::{Change, Content, Entry};
    let dir = tempfile::tempdir()?;
    let output = dir.path().join("result.castle");
    let source = dir.path().join("payload");
    fs::create_dir_all(source.join("recovery/chunks"))?;
    let hash = castle_sync::digest(b"abc");
    fs::write(source.join("recovery/chunks").join(&hash), "bad")?;
    for (index, path) in ["notes/../../escape", "assets/media", "notes/missing"]
        .iter()
        .enumerate()
    {
        let archive = dir.path().join(format!("{index}.castle"));
        let chunk = if index == 2 {
            "1".repeat(64)
        } else {
            hash.clone()
        };
        let change = Change {
            operation: "1".repeat(32),
            identity: "2".repeat(32),
            parent: None,
            parent_pending: false,
            resolves: None,
            entry: Some(Entry {
                path: path.to_string(),
                content: Content::Binary {
                    size: 3,
                    digest: hash.clone(),
                    chunks: vec![chunk],
                },
            }),
        };
        fs::write(
            source.join("recovery/changes.ndjson"),
            serde_json::to_vec(&change)?,
        )?;
        Project::import(&source, &archive)?;
        assert!(import_recovery(&archive, &output).is_err());
        assert!(!output.exists());
    }
    Ok(())
}

#[test]
fn rejects_browser_json_recovery_without_creating_a_project() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let export = temp.path().join("edits.json");
    let project = temp.path().join("pending.castle");
    fs::write(&export, br#"{"pending":[]}"#)?;
    assert!(import_recovery(&export, &project).is_err());
    assert!(!project.exists());
    Ok(())
}

#[test]
fn pending_path_blocks_equivalent_names_and_dependent_renames_until_acknowledged() -> Result<()> {
    use castle_sync::{Change, Content, Entry, Revision};
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("paths.castle");
    Project::create(&file)?;
    Project::open(&file)?.enable_sync(TEST_HOST)?;
    let mut lib = Library::open(&file)?;
    let revision = |cursor: i64, identity: &str, path: &str| {
        let entry = Some(Entry {
            path: path.into(),
            content: Content::Text {
                source: identity.into(),
            },
        });
        Revision {
            cursor,
            accepted_ns: 1,
            author: "remote".into(),
            conflict: false,
            result: entry.clone(),
            change: Change {
                operation: format!("{cursor:032x}"),
                identity: identity.into(),
                parent: None,
                parent_pending: false,
                resolves: None,
                entry,
            },
        }
    };
    lib.accept_page(&[revision(1, "a", "a.md"), revision(2, "c", "c.md")])?;
    fs::write(lib.root().join("Bé.md"), "local")?;
    lib.commit()?;
    lib.accept_page(&[revision(3, "a", "be\u{301}.md"), revision(4, "c", "a.md")])?;
    assert_eq!(fs::read_to_string(lib.root().join("a.md"))?, "a");
    assert_eq!(fs::read_to_string(lib.root().join("c.md"))?, "c");
    assert_eq!(fs::read_to_string(lib.root().join("Bé.md"))?, "local");
    let p = &lib.project;
    let (operation, identity) = p.rt.block_on(async {
        let row =
            p.db.query(
                "SELECT operation,identity FROM sync_change WHERE path LIKE 'B%'",
                (),
            )
            .await?
            .next()
            .await?
            .unwrap();
        Ok::<_, anyhow::Error>((row.get::<String>(0)?, row.get::<String>(1)?))
    })?;
    let mut ack = revision(5, &identity, "Bé.md");
    ack.change.operation = operation;
    ack.result = None;
    ack.conflict = true;
    lib.accept_page(&[ack])?;
    assert_eq!(fs::read_to_string(lib.root().join("a.md"))?, "c");
    assert_eq!(fs::read_to_string(lib.root().join("be\u{301}.md"))?, "a");
    assert!(!lib.root().join("c.md").exists());
    Ok(())
}

#[test]
fn independent_copy_skips_removed_uncached_media() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("source.castle");
    let copy = temp.path().join("copy.castle");
    Project::create(&file)?;
    let mut lib = Library::open_for_compilation(&file)?;
    fs::write(lib.root().join("obsolete.mp4"), b"obsolete")?;
    fs::write(lib.root().join("keep.mp4"), b"keep")?;
    lib.commit()?;
    lib.project.enable_sync(TEST_HOST)?;
    let p = &lib.project;
    p.rt.block_on(p.db.execute(
        "DELETE FROM chunk WHERE digest=?",
        [castle_sync::digest(b"obsolete")],
    ))?;
    fs::remove_file(lib.root().join("obsolete.mp4"))?;
    lib.save_copy(&copy)?;
    let saved = Library::open(&copy)?;
    assert!(!saved.root().join("obsolete.mp4").exists());
    assert_eq!(fs::read(saved.root().join("keep.mp4"))?, b"keep");
    Ok(())
}

#[test]
fn atomic_text_edits_queue_only_the_file_and_keep_the_same_identity() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("edit.castle");
    Project::create(&file)?;
    let mut lib = Library::open(&file)?;
    let note = lib.root().join("notes/plan.md");
    fs::write(&note, "before")?;
    lib.commit()?;
    lib.project.enable_sync(TEST_HOST)?;
    let initial = lib.sync_status()?["pending"].as_u64().unwrap();
    let mut replacement = tempfile::NamedTempFile::new_in(note.parent().unwrap())?;
    replacement.write_all(b"after")?;
    replacement.persist(&note)?;
    lib.commit_live_edit()?;
    assert_eq!(lib.sync_status()?["pending"], initial + 1);
    let p = &lib.project;
    let (_, edit) =
        p.rt.block_on(sync::pending(&p.db, initial as i64))?
            .unwrap();
    assert_eq!(edit.entry.unwrap().path, "notes/plan.md");
    assert!(edit.parent_pending && edit.parent.is_some());
    Ok(())
}

fn remote_revision(cursor: i64, path: &str, content: CloudContent) -> CloudRevision {
    use castle_sync::{Change, Entry, Revision};
    let entry = Some(Entry {
        path: path.into(),
        content,
    });
    Revision {
        cursor,
        accepted_ns: 42,
        author: "remote".into(),
        conflict: false,
        result: entry.clone(),
        change: Change {
            operation: format!("{cursor:032x}"),
            identity: "a".repeat(32),
            parent: None,
            parent_pending: false,
            resolves: None,
            entry,
        },
    }
}

#[test]
fn sync_updates_materialize_only_the_note_that_changed() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("sync.castle");
    Project::create(&file)?;
    let mut lib = Library::open(&file)?;
    for i in 0..512 {
        fs::write(lib.root.join(format!("notes/n-{i}.md")), "unchanged")?;
    }
    lib.commit()?;
    lib.project.enable_sync(TEST_HOST)?;
    let path = "notes/remote.md";
    let revision = |cursor, source: &str| {
        remote_revision(
            cursor,
            path,
            CloudContent::Text {
                source: source.into(),
            },
        )
    };
    lib.accept_page_update(&[revision(1, "first")])?;
    drop(lib);
    let (mut lib, initial) = Library::open_app(&file)?;
    assert_eq!(initial.sources.len(), 513);
    assert_eq!(
        lib.accept_page_update(&[revision(2, "first")])?,
        SyncUpdate::Unchanged
    );
    assert_eq!(fs::read_dir(lib.root.join("notes"))?.count(), 0);
    assert_eq!(
        lib.accept_page_update(&[revision(3, "next")])?,
        SyncUpdate::ReplacedFile(path.into())
    );
    assert_eq!(fs::read_to_string(lib.root.join(path))?, "next");
    assert_eq!(lib.deferred_count(&lib.root.join("notes")), 512);
    assert_eq!(fs::read_dir(lib.root.join("notes"))?.count(), 1);
    let collision = lib.root.join("notes/n-0.md");
    fs::write(&collision, "external")?;
    assert!(lib.materialize_all().is_err());
    assert!(lib.commit().is_err());
    assert_eq!(fs::read_to_string(&collision)?, "external");
    fs::remove_file(collision)?;
    lib.materialize_all()?;
    assert_eq!(fs::read_dir(lib.root.join("notes"))?.count(), 513);
    assert_eq!(lib.known, scan(&lib.root)?);
    Ok(())
}

#[test]
fn sync_installs_a_new_event_branch_without_rewriting_siblings() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("calendar.castle");
    Project::create(&file)?;
    let mut lib = Library::open(&file)?;
    let untouched = lib.root.join("notes/plan.md");
    fs::write(&untouched, "# Plan")?;
    lib.commit()?;
    lib.project.enable_sync(TEST_HOST)?;
    let before = Stamp::read(&untouched)?;
    let pending = lib.sync_status()?["pending"].clone();
    let add = |cursor, path, content| {
        let mut rev = remote_revision(cursor, path, content);
        rev.change.identity = format!("{cursor:032x}");
        rev
    };
    let path = "events/2027/walk.md";
    let page = [
        add(1, "events", CloudContent::Directory),
        add(2, "events/2027", CloudContent::Directory),
        add(
            3,
            path,
            CloudContent::Text {
                source: "Walk".into(),
            },
        ),
    ];
    assert_eq!(
        lib.accept_page_update(&page)?,
        SyncUpdate::AddedPath(path.into())
    );
    assert_eq!(fs::read_to_string(lib.root.join(path))?, "Walk");
    assert_eq!(Stamp::read(&untouched)?, before);
    assert_eq!(lib.known, scan(lib.root())?);
    lib.commit()?;
    assert_eq!(lib.sync_status()?["pending"], pending);

    // Two independent leaves still publish together.
    let batch = [
        add(4, "events/2028", CloudContent::Directory),
        add(5, "events/2029", CloudContent::Directory),
    ];
    assert_eq!(lib.accept_page_update(&batch)?, SyncUpdate::Rebuilt);
    assert!(lib.root.join("events/2028").is_dir());
    assert!(lib.root.join("events/2029").is_dir());
    Ok(())
}

#[test]
fn incoming_replacement_preserves_unrelated_files_and_rolls_back_bad_payloads() -> Result<()> {
    use castle_sync::Content;
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("sync.castle");
    Project::create(&file)?;
    let mut lib = Library::open(&file)?;
    let other = lib.root().join("notes/image.png");
    fs::write(&other, vec![8; CHUNK + 1])?;
    lib.commit()?;
    lib.project.enable_sync(TEST_HOST)?;
    let before = Stamp::read(&other)?;
    let revision = |cursor, content| remote_revision(cursor, "notes/remote.md", content);
    let text = |value: &str| Content::Text {
        source: value.into(),
    };
    let path = "notes/remote.md";
    let pending = lib.sync_status()?["pending"].clone();
    assert_eq!(
        lib.accept_page_update(&[revision(1, text("first"))])?,
        SyncUpdate::AddedPath(path.into())
    );
    assert_eq!(Stamp::read(&other)?, before);
    assert_eq!(lib.known, scan(lib.root())?);
    assert_eq!(
        lib.accept_page_update(&[revision(2, text("later"))])?,
        SyncUpdate::ReplacedFile(path.into())
    );
    assert_eq!(Stamp::read(&other)?, before);
    assert_eq!(lib.known, scan(lib.root())?);
    lib.commit()?;
    assert_eq!(lib.sync_status()?["pending"], pending);
    let bad = Content::Binary {
        size: 1,
        digest: "0".repeat(64),
        chunks: Vec::new(),
    };
    assert!(lib.accept_page(&[revision(3, bad)]).is_err());
    assert_eq!(lib.sync_status()?["cursor"], 2);
    assert_eq!(fs::read(lib.root().join(path))?, b"later");
    assert_eq!(Stamp::read(&other)?, before);
    drop(lib);
    let reopened = Library::open(&file)?;
    assert_eq!(fs::read(reopened.root().join(path))?, b"later");
    assert_eq!(
        fs::read(reopened.root().join("notes/image.png"))?,
        vec![8; CHUNK + 1]
    );
    Ok(())
}

#[test]
fn unchanged_acknowledgements_advance_the_cursor_without_replacing_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("echo.castle");
    Project::create(&file)?;
    let mut lib = Library::open(&file)?;
    fs::write(lib.root().join("notes/plan.md"), "draft")?;
    lib.commit()?;
    lib.project.enable_sync(TEST_HOST)?;
    let before = scan(lib.root())?;
    let p = &lib.project;
    let mut page = Vec::new();
    let mut cursor = 0;
    while let Some((next, change)) = p.rt.block_on(sync::pending(&p.db, cursor))? {
        cursor = next;
        page.push(CloudRevision {
            cursor,
            change: change.clone(),
            result: change.entry,
            accepted_ns: 1,
            author: "me".into(),
            conflict: false,
        });
    }
    assert!(!lib.accept_page(&page)?);
    assert_eq!(scan(lib.root())?, before);
    let status = lib.sync_status()?;
    assert_eq!(status["pending"], 0);
    assert_eq!(status["cursor"], cursor);
    Ok(())
}

#[test]
fn offline_media_move_does_not_prevent_recovery_of_pending_markdown() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("shared.castle");
    let archive = dir.path().join("pending.castle");
    let recovered = dir.path().join("recovered.castle");
    Project::create(&file)?;
    let mut lib = Library::open(&file)?;
    fs::create_dir(lib.root().join("notes/clips"))?;
    fs::write(lib.root().join("notes/clips/movie.mp4"), vec![7; 4 * CHUNK])?;
    lib.commit()?;
    lib.project.enable_sync(TEST_HOST)?;
    let p = &lib.project;
    p.rt.block_on(p.db.execute_batch("DELETE FROM sync_change; DELETE FROM chunk;"))?;
    p.checkpoint()?;
    drop(lib);
    let mut lib = Library::open_for_compilation(&file)?;
    let root = lib.root();
    fs::create_dir_all(root.join(".castle/trash"))?;
    fs::rename(root.join("notes/clips"), root.join(".castle/trash/clips"))?;
    fs::write(root.join("notes/draft.md"), "offline")?;
    lib.commit()?;
    assert_eq!(lib.export_pending(&archive)?, 1);
    let summary = import_recovery(&archive, &recovered)?;
    assert_eq!(summary.unavailable, 1);
    let recovered = Library::open(&recovered)?;
    assert_eq!(
        fs::read(recovered.root().join("notes/draft.md"))?,
        b"offline"
    );
    assert!(
        !recovered
            .root()
            .join(".castle/trash/clips/movie.mp4")
            .exists()
    );
    Ok(())
}

#[test]
fn restores_pending_ink_and_notes_after_an_offline_trash_round_trip() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("ink.castle");
    Project::create(&file)?;
    let mut lib = Library::open(&file)?;
    let drawing = "castle-drawings/notes/a.json";
    let ink = lib.root().join(drawing);
    let trash = lib.root().join("castle-drawings/trash/x/a.json");
    fs::create_dir_all(ink.parent().unwrap())?;
    let source = r#"{"strokes":[{"id":"line"}]}"#;
    fs::write(&ink, source)?;
    lib.commit()?;
    lib.project.enable_sync(TEST_HOST)?;
    fs::create_dir_all(trash.parent().unwrap())?;
    fs::rename(&ink, &trash)?;
    lib.commit()?;
    fs::rename(&trash, &ink)?;
    fs::write(lib.root().join("notes/draft.md"), "draft")?;
    lib.commit()?;

    let archive = dir.path().join("pending.castle");
    let restored = dir.path().join("restored.castle");
    lib.export_pending(&archive)?;
    import_recovery(&archive, &restored)?;
    let recovered = Library::open(&restored)?;
    assert_eq!(fs::read_to_string(recovered.root().join(drawing))?, source);
    assert_eq!(fs::read(recovered.root().join("notes/draft.md"))?, b"draft");
    Ok(())
}

#[test]
fn deferred_attachment_survives_reopen_until_the_local_conflict_clears() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("deferred.castle");
    Project::create(&file)?;
    let mut lib = Library::open(&file)?;
    fs::write(lib.root().join("image.png"), b"local")?;
    lib.commit()?;
    lib.project.enable_sync(TEST_HOST)?;
    let p = &lib.project;
    let (_, local) = p.rt.block_on(sync::pending(&p.db, 0))?.unwrap();
    assert_eq!(local.entry.as_ref().unwrap().path, "image.png");

    // Stage the bytes as a download would, before the manifest can be applied.
    let digest = castle_sync::digest(b"remote");
    p.rt.block_on(p.db.execute(
        "INSERT INTO chunk VALUES(?,?)",
        params![digest.as_str(), b"remote".to_vec()],
    ))?;
    let binary = CloudContent::Binary {
        size: 6,
        digest: digest.clone(),
        chunks: vec![digest],
    };
    assert!(!lib.accept_page(&[remote_revision(1, "image.png", binary)])?);
    drop(lib);

    let mut lib = Library::open(&file)?;
    let conflict = CloudRevision {
        cursor: 2,
        change: local,
        result: None,
        accepted_ns: 2,
        author: "me".into(),
        conflict: true,
    };
    assert!(lib.accept_page(&[conflict])?);
    assert_eq!(fs::read(lib.root().join("image.png"))?, b"remote");
    drop(lib);
    let p = Project::open(&file)?;
    assert_eq!(
        p.rt.block_on(async {
            p.db.query("SELECT count(*) FROM chunk", ())
                .await?
                .next()
                .await?
                .unwrap()
                .get::<i64>(0)
        })?,
        1
    );
    Ok(())
}

#[test]
fn publishes_a_synced_note_while_a_reader_delays_the_checkpoint() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("busy.castle");
    Project::create(&file)?;
    Project::open(&file)?.enable_sync(TEST_HOST)?;
    let mut lib = Library::open(&file)?;
    let reader = lib.project.database.connect()?;
    lib.project.rt.block_on(async {
        reader.execute("BEGIN", ()).await?;
        reader
            .query("SELECT revision FROM project", ())
            .await?
            .next()
            .await?
            .unwrap();
        Ok::<_, anyhow::Error>(())
    })?;
    let path = "notes/remote.md";
    let page = [remote_revision(
        1,
        path,
        CloudContent::Text {
            source: "remote".into(),
        },
    )];
    assert_eq!(
        lib.accept_page_update(&page)?,
        SyncUpdate::AddedPath(path.into())
    );
    assert_eq!(lib.sync_status()?["cursor"], 1);
    assert_eq!(fs::read(lib.root().join(path))?, b"remote");
    assert!(lib.checkpoint_warning().is_some());
    lib.project.rt.block_on(reader.execute("ROLLBACK", ()))?;
    lib.pending_checkpoint.as_mut().unwrap().retry_at = Instant::now();
    lib.retry_checkpoint();
    assert!(lib.checkpoint_warning().is_none());
    Ok(())
}

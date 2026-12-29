use super::*;

const TEST_HOST: &str = "iroh://5866666666666666666666666666666666666666666666666666666666666666";

#[test]
fn legacy_sync_links_stay_local_and_cannot_start_a_transfer() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("project.castle");
    Project::create(&file)?;
    let mut project = Project::open(&file)?;
    assert!(project.enable_sync("https://castle.example").is_err());
    project.enable_sync(TEST_HOST)?;
    project.rt.block_on(project.db.execute(
        "UPDATE sync_state SET endpoint='https://castle.example'",
        (),
    ))?;
    drop(project);
    let mut library = Library::open(&file)?;
    fs::write(library.root().join("draft.md"), "local")?;
    library.commit()?;
    assert!(library.transfer()?.is_none());
    assert!(!CloudPoller::default().tick(&mut library)?);
    assert!(!library.upload_requested);
    let copy = dir.path().join("independent.castle");
    library.save_copy(&copy)?;
    let independent = Library::open(&copy)?;
    assert_eq!(independent.sync_status()?["enabled"], false);
    assert_eq!(
        fs::read_to_string(independent.root().join("draft.md"))?,
        "local"
    );
    assert_ne!(
        independent.project.project_id()?,
        library.project.project_id()?
    );
    assert!(library.sync_status()?["pending"].as_u64().unwrap() > 0);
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
    project
        .rt
        .block_on(project.extract_entries(&output, false, None, Some(&mut sources)))?;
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
fn rejects_future_project_versions_before_cleanup() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("future.castle");
    Project::create(&path)?;
    let project = Project::open(&path)?;
    project
        .rt
        .block_on(project.db.execute("UPDATE project SET version=999", ()))?;
    project.checkpoint()?;
    drop(project);
    let error = Project::open(&path)
        .err()
        .context("unexpectedly opened a newer project")?;
    assert!(
        error
            .to_string()
            .contains("Unsupported Castle project version")
    );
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
    assert!(independent.sync_endpoint()?.is_none());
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
    assert!(Project::open(&recovered)?.sync_endpoint()?.is_none());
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
fn legacy_local_changes_imports_only_the_latest_pending_text_from_each_note() -> Result<()> {
    use serde_json::json;
    let temp = tempfile::tempdir()?;
    let export = temp.path().join("castle-local-changes.json");
    let project = temp.path().join("pending.castle");
    let first = "a".repeat(32);
    let change = |operation: String, parent: Option<&str>, path: &str, body: &str| {
        json!({
            "identity": "1".repeat(32), "operation": operation,
            "parent": parent, "parent_pending": parent.is_some(),
            "entry": {"path": path, "content": {"kind":"text", "source": body}}
        })
    };
    let changes = json!({
        "entries": {"unused": {"entry": {"path": "notes/cached.md"}}},
        "cursor": 42, "conflicts": {},
        "pending": [
            change(first.clone(), None, "notes/first.md", "draft"),
            change("b".repeat(32), Some(&first), "notes/final.md", "latest")
        ]
    });
    let original = serde_json::to_vec_pretty(&changes)?;
    fs::write(&export, &original)?;
    assert_eq!(import_recovery(&export, &project)?.restored, 1);
    let library = Library::open(&project)?;
    assert_eq!(
        fs::read_to_string(library.root().join("notes/final.md"))?,
        "latest"
    );
    assert!(!library.root().join("notes/first.md").exists());
    assert!(!library.root().join("notes/cached.md").exists());
    assert_eq!(fs::read(&export)?, original);
    assert!(import_recovery(&export, &project).is_err());
    let bad = temp.path().join("invalid.castle");
    for pending in [
        json!([]),
        json!([change(first.clone(), None, "../escape", "bad")]),
    ] {
        fs::write(&export, serde_json::to_vec(&json!({"pending": pending}))?)?;
        assert!(import_recovery(&export, &bad).is_err());
        assert!(!bad.exists());
    }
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
    let revision = |cursor, content| remote_revision(cursor, "notes/remote.md", content);
    let text = |value: &str| Content::Text {
        source: value.into(),
    };
    assert_eq!(
        lib.accept_page_update(&[revision(1, text("first"))])?,
        SyncUpdate::Rebuilt
    );
    let before = Stamp::read(&other)?;
    let pending = lib.sync_status()?["pending"].clone();
    let path = "notes/remote.md";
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

/// Answers pushes as a server from before drawings does: one that starts an
/// entry it has already seen is refused.
fn older_server(pushes: usize) -> Result<(String, std::thread::JoinHandle<Vec<String>>)> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let (sender, mut streams) = tokio::sync::mpsc::channel(4);
    castle_sync::Client::register_host(TEST_HOST[7..].parse()?, sender)?;
    let thread = std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        let mut seen = vec![castle_sync::drawing_identity("castle-drawings/a.json").unwrap()];
        for cursor in 1..=pushes {
            let mut stream = streams.recv().await.unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).await.unwrap();
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).await.unwrap();
            let castle_sync::Request::Push { change, .. } = serde_json::from_slice(&body).unwrap()
            else {
                panic!("not a push");
            };
            let is_known = seen.contains(&change.identity);
            let (status, body) = if is_known && change.parent.is_none() {
                (
                    "400 Bad Request",
                    serde_json::json!({"error": "Invalid entry ancestry"}),
                )
            } else {
                seen.push(change.identity.clone());
                let result = change.entry.clone();
                let revision = castle_sync::Revision {
                    author: "owner".into(),
                    accepted_ns: 1,
                    cursor: cursor as i64,
                    change,
                    result,
                    conflict: false,
                };
                ("200 OK", serde_json::to_value(revision).unwrap())
            };
            let body = body.to_string();
            let response = format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            stream.write_all(response.as_bytes()).await.unwrap();
        }
        seen
        })
    });
    let address = TEST_HOST.into();
    Ok((address, thread))
}

#[test]
fn a_server_that_refuses_a_shared_identity_gets_an_ordinary_new_file() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("test.castle");
    Project::import(
        &{
            let source = temp.path().join("source");
            fs::create_dir(&source)?;
            source
        },
        &path,
    )?;
    // The folder, the refused file, and the file again under another identity.
    let (address, server) = older_server(3)?;
    let mut project = Project::open(&path)?;
    project.enable_sync(&address)?;
    drop(project);
    let mut library = Library::open(&path)?;
    fs::create_dir(library.root().join("castle-drawings"))?;
    fs::write(
        library.root().join("castle-drawings/a.json"),
        "{\"strokes\":[]}",
    )?;
    library.commit()?;
    drop(library);
    let project = Project::open(&path)?;
    project.upload_pending(&castle_sync::Client::new(&address, "a".repeat(64))?)?;
    let seen = server.join().unwrap();
    assert_eq!(seen.len(), 3);
    assert_eq!(
        seen[1],
        castle_sync::drawing_identity("castle-drawings").unwrap()
    );
    assert_ne!(seen[2], seen[0]);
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
    assert_eq!(lib.accept_page_update(&page)?, SyncUpdate::Rebuilt);
    assert_eq!(lib.sync_status()?["cursor"], 1);
    assert_eq!(fs::read(lib.root().join(path))?, b"remote");
    assert!(lib.checkpoint_warning().is_some());
    lib.project.rt.block_on(reader.execute("ROLLBACK", ()))?;
    lib.pending_checkpoint.as_mut().unwrap().retry_at = Instant::now();
    lib.retry_checkpoint();
    assert!(lib.checkpoint_warning().is_none());
    Ok(())
}

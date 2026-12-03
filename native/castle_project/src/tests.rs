use super::*;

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
    project.enable_sync("https://castle.example")?;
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
fn failed_journal_write_rolls_back_content_and_can_be_retried() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("offline.castle");
    Project::create(&file)?;
    let mut p = Project::open(&file)?;
    p.enable_sync("https://castle.example")?;
    drop(p);
    let mut lib = Library::open(&file)?;
    fs::write(lib.root().join("notes/new.md"), "keep my edit")?;
    let p = &lib.project.as_ref().unwrap().0;
    p.rt.block_on(p.db.execute("ALTER TABLE sync_change RENAME TO unavailable", ()))?;
    assert!(lib.commit().is_err());
    assert!(!lib.upload_requested);
    let p = &lib.project.as_ref().unwrap().0;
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

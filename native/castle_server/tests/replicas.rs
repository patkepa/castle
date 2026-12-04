use anyhow::{Context, Result, ensure};
use castle_project::{Library, Project};
use castle_sync::{Client, Request};
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
};

struct Service(Child);
impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn ticket(db: &Path, account: &str) -> Result<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_castle-server"))
        .arg("--database")
        .arg(db)
        .args(["login-ticket", account])
        .output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}
fn launch(db: &Path) -> Result<(Service, String)> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_castle-server"))
        .arg("--database")
        .arg(db)
        .args(["serve", "--listen", "127.0.0.1:0"])
        .stderr(Stdio::piped())
        .spawn()?;
    let mut line = String::new();
    BufReader::new(child.stderr.take().unwrap()).read_line(&mut line)?;
    let address = line
        .trim()
        .strip_prefix("Castle sync listening on ")
        .with_context(|| line.clone())?;
    Ok((Service(child), format!("http://{address}")))
}
fn signin(endpoint: &str, ticket: String) -> Result<(Client, String)> {
    let guest = Client::new(endpoint, String::new())?;
    let result: Value = guest.call(&Request::SignIn {
        ticket,
        device: "test".into(),
    })?;
    Ok((
        Client::new(endpoint, result["token"].as_str().unwrap().into())?,
        result["device"].as_str().unwrap().into(),
    ))
}
#[test]
fn desktop_and_phone_reconcile_offline_with_revocation_and_restore() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let server = dir.path().join("cloud.db");
    let desktop_ticket = ticket(&server, "owner")?;
    let phone_ticket = ticket(&server, "owner")?;
    let guest_ticket = ticket(&server, "reader")?;
    let (service, endpoint) = launch(&server)?;
    let (desktop, _) = signin(&endpoint, desktop_ticket)?;
    let (phone, device) = signin(&endpoint, phone_ticket)?;
    let (guest, _) = signin(&endpoint, guest_ticket)?;
    let root = dir.path().join("source");
    fs::create_dir(&root)?;
    let base = "---\ntype: task\nstatus: todo\ndescription: first\n---\n";
    fs::write(root.join("task.md"), base)?;
    fs::write(root.join("recording.mp4"), vec![42; 1024 * 1024 + 1])?;
    let a = dir.path().join("desktop.castle");
    let b = dir.path().join("phone.castle");
    Project::import(&root, &a)?;
    let mut project = Project::open(&a)?;
    project.publish(&desktop, "Castle")?;
    let id = project.project_id()?;
    drop(project);
    Project::download(&phone, &id, &b)?;
    for (file, edit) in [
        (&a, base.replace("todo", "done")),
        (&b, base.replace("first", "revised")),
    ] {
        let mut lib = Library::open(file)?;
        fs::write(lib.root().join("task.md"), edit)?;
        lib.commit()?;
    }
    for (file, client) in [(&a, &desktop), (&b, &phone), (&a, &desktop)] {
        Project::open(file)?.exchange(client)?;
    }
    for file in [&a, &b] {
        let lib = Library::open(file)?;
        assert_eq!(
            fs::read_to_string(lib.root().join("task.md"))?,
            base.replace("todo", "done").replace("first", "revised")
        );
        assert_eq!(
            fs::read(lib.root().join("recording.mp4"))?,
            vec![42; 1024 * 1024 + 1]
        );
    }
    assert!(
        guest
            .call::<Value>(&Request::Snapshot {
                project: id.clone()
            })
            .is_err()
    );
    let invitation: String = desktop.call(&Request::Invite {
        project: id.clone(),
        role: "viewer".into(),
    })?;
    guest.call::<bool>(&Request::Accept { ticket: invitation })?;
    let snapshot: Vec<castle_sync::Revision> = guest.call(&Request::Snapshot {
        project: id.clone(),
    })?;
    assert!(!snapshot.is_empty());
    assert!(
        guest
            .call::<Value>(&Request::Push {
                project: id.clone(),
                change: snapshot[0].change.clone()
            })
            .is_err()
    );
    let duplicate: castle_sync::Revision = desktop.call(&Request::Push {
        project: id.clone(),
        change: snapshot[0].change.clone(),
    })?;
    assert_eq!(duplicate, snapshot[0]);
    desktop.call::<bool>(&Request::Revoke { device })?;
    assert!(phone.call::<Value>(&Request::Projects).is_err());
    drop(service);
    let backup = dir.path().join("restored.db");
    ensure!(
        Command::new(env!("CARGO_BIN_EXE_castle-server"))
            .arg("--database")
            .arg(&server)
            .arg("backup")
            .arg(&backup)
            .status()?
            .success(),
        "Backup failed"
    );
    let check = ticket(&backup, "owner")?;
    let (_restored, url) = launch(&backup)?;
    let (restored, _) = signin(&url, check)?;
    assert_eq!(
        snapshot,
        restored.call::<Vec<castle_sync::Revision>>(&Request::Snapshot { project: id })?
    );
    Ok(())
}

fn edit(path: &Path, name: &str, text: &str) -> Result<()> {
    let mut lib = Library::open(path)?;
    fs::write(lib.root().join(name), text)?;
    lib.commit()
}
fn text(path: &Path, name: &str) -> Result<String> {
    Ok(fs::read_to_string(Library::open(path)?.root().join(name))?)
}

#[test]
fn retry_rename_conflict_and_delete_recovery() -> Result<()> {
    let work = tempfile::tempdir()?;
    let db = work.path().join("store");
    let ticket = ticket(&db, "owner")?;
    let (_service, endpoint) = launch(&db)?;
    let (client, _) = signin(&endpoint, ticket)?;
    let a = work.path().join("a.castle");
    let b = work.path().join("b.castle");
    Project::create(&a)?;
    let original = "First paragraph\nSecond paragraph\n";
    edit(&a, "notes/one.md", original)?;
    let mut project = Project::open(&a)?;
    project.publish(&client, "Test")?;
    let id = project.project_id()?;
    drop(project);
    Project::download(&client, &id, &b)?;
    {
        let mut desktop = Library::open(&a)?;
        fs::rename(
            desktop.root().join("notes/one.md"),
            desktop.root().join("notes/renamed.md"),
        )?;
        desktop.commit()?;
    }
    edit(&b, "notes/one.md", &original.replace("First", "Updated"))?;
    Project::open(&a)?.upload_pending(&client)?;
    // Simulate process loss after the service commits and before local acknowledgement.
    Project::open(&a)?.exchange(&client)?;
    Project::open(&b)?.exchange(&client)?;
    Project::open(&a)?.exchange(&client)?;
    assert_eq!(
        text(&a, "notes/renamed.md")?,
        original.replace("First", "Updated")
    );
    assert_eq!(text(&a, "notes/renamed.md")?, text(&b, "notes/renamed.md")?);
    let history: Vec<castle_sync::Revision> = client.call(&Request::Pull {
        project: id.clone(),
        after: 0,
    })?;
    assert_eq!(
        history
            .iter()
            .filter(|r| r
                .change
                .entry
                .as_ref()
                .is_some_and(|e| e.path == "notes/renamed.md"))
            .count(),
        1
    );
    edit(&a, "notes/renamed.md", "Device A\nSecond paragraph\n")?;
    edit(&b, "notes/renamed.md", "Device B\nSecond paragraph\n")?;
    Project::open(&b)?.exchange(&client)?;
    Project::open(&a)?.exchange(&client)?;
    let reviews = client.conflicts(&id)?;
    assert_eq!(reviews.len(), 1);
    client.resolve(&id, &reviews[0], true)?;
    Project::open(&a)?.exchange(&client)?;
    Project::open(&b)?.exchange(&client)?;
    assert!(client.conflicts(&id)?.is_empty());
    assert_eq!(
        text(&b, "notes/renamed.md")?,
        "Device A\nSecond paragraph\n"
    );
    {
        let mut lib = Library::open(&a)?;
        fs::remove_file(lib.root().join("notes/renamed.md"))?;
        lib.commit()?;
    }
    edit(&b, "notes/renamed.md", "Keep this offline edit")?;
    Project::open(&a)?.exchange(&client)?;
    Project::open(&b)?.exchange(&client)?;
    let reviews = client.conflicts(&id)?;
    assert!(reviews[0].current.is_none());
    client.resolve(&id, &reviews[0], true)?;
    Project::open(&a)?.exchange(&client)?;
    assert_eq!(text(&a, "notes/renamed.md")?, "Keep this offline edit");
    Project::open(&b)?.exchange(&client)?;
    edit(&a, "notes/new.md", "First creation")?;
    edit(&b, "notes/new.md", "Second creation")?;
    Project::open(&a)?.exchange(&client)?;
    Project::open(&b)?.exchange(&client)?;
    let reviews = client.conflicts(&id)?;
    let recovery = reviews[0].recovery_path.as_ref().unwrap();
    client.resolve(&id, &reviews[0], true)?;
    Project::open(&a)?.exchange(&client)?;
    assert_eq!(text(&a, "notes/new.md")?, "First creation");
    assert_eq!(text(&a, recovery)?, "Second creation");
    Ok(())
}

#[test]
fn paged_snapshot_skips_large_media_and_pinning_survives_revocation() -> Result<()> {
    let work = tempfile::tempdir()?;
    let db = work.path().join("store");
    let ticket = ticket(&db, "person")?;
    let (_service, endpoint) = launch(&db)?;
    let (client, device) = signin(&endpoint, ticket)?;
    let source = work.path().join("source");
    fs::create_dir(&source)?;
    for index in 0..70 {
        fs::write(
            source.join(format!("{index}.md")),
            format!("Document {index}"),
        )?;
    }
    let media = vec![91u8; 4 * 1024 * 1024 + 57];
    fs::write(source.join("film.mp4"), &media)?;
    let a = work.path().join("a.castle");
    Project::import(&source, &a)?;
    let mut origin = Project::open(&a)?;
    origin.publish(&client, "Archive")?;
    let id = origin.project_id()?;
    let b = work.path().join("b.castle");
    Project::download(&client, &id, &b)?;
    let project = Project::open(&b)?;
    project.keep_offline_with(&client, "film.mp4")?;
    client.call::<bool>(&Request::Revoke { device })?;
    drop(project);
    let lib = Library::open(&b)?;
    assert_eq!(fs::read(lib.root().join("film.mp4"))?, media);
    for index in 0..70 {
        assert_eq!(
            fs::read_to_string(lib.root().join(format!("{index}.md")))?,
            format!("Document {index}")
        );
    }
    Ok(())
}

#[test]
fn watch_wakes_for_project_commits_and_catches_up_after_disconnect() -> Result<()> {
    use std::{sync::mpsc, thread, time::Duration};
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("watch.db");
    let writer_ticket = ticket(&db, "owner")?;
    let reader_ticket = ticket(&db, "owner")?;
    let guest_ticket = ticket(&db, "guest")?;
    let (_server, endpoint) = launch(&db)?;
    let (writer, _) = signin(&endpoint, writer_ticket)?;
    let (reader, _) = signin(&endpoint, reader_ticket)?;
    let (guest, _) = signin(&endpoint, guest_ticket)?;
    let a = dir.path().join("shared.castle");
    let b = dir.path().join("other.castle");
    Project::create(&a)?;
    Project::create(&b)?;
    let mut shared = Project::open(&a)?;
    shared.publish(&writer, "Shared")?;
    let id = shared.project_id()?;
    drop(shared);
    Project::open(&b)?.publish(&writer, "Other")?;
    let cursor: i64 = writer.call(&Request::Watch {
        project: id.clone(),
        after: -1,
    })?;
    let watch = Request::Watch {
        project: id.clone(),
        after: cursor,
    };
    assert!(guest.call::<i64>(&watch).is_err());
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let _ = send.send(reader.call::<i64>(&watch));
    });
    edit(&b, "notes/unrelated.md", "other")?;
    Project::open(&b)?.exchange(&writer)?;
    assert!(matches!(
        receive.recv_timeout(Duration::from_millis(150)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    edit(&a, "notes/edit.md", "ready")?;
    Project::open(&a)?.exchange(&writer)?;
    let notified = receive.recv_timeout(Duration::from_secs(2))??;
    assert!(notified > cursor);
    let reconnect: i64 = writer.call(&Request::Watch {
        project: id.clone(),
        after: cursor,
    })?;
    assert!(reconnect >= notified);
    let revisions: Vec<castle_sync::Revision> = writer.call(&Request::Pull {
        project: id,
        after: cursor,
    })?;
    assert_eq!(revisions.last().unwrap().cursor, reconnect);
    assert!(revisions.iter().any(|r| {
        r.result
            .as_ref()
            .is_some_and(|entry| entry.path == "notes/edit.md")
    }));
    Ok(())
}

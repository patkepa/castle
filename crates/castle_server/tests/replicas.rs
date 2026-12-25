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
    assert!(recovery.starts_with("notes/") && recovery.ends_with(".md"));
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

#[test]
fn server_only_exposes_native_api_and_ignores_browser_cookies() -> Result<()> {
    use std::io::{Read, Write};
    let temp = tempfile::tempdir()?;
    let db = temp.path().join("service.db");
    let sign_in = ticket(&db, "user")?;
    let (_service, endpoint) = launch(&db)?;
    let client = Client::new(&endpoint, String::new())?;
    let session: Value = client.call(&Request::SignIn {
        ticket: sign_in,
        device: "Test".into(),
    })?;
    let token = session["token"].as_str().unwrap();
    let request = |method: &str, path: &str, body: &str| -> Result<String> {
        let address = endpoint.strip_prefix("http://").unwrap();
        let mut connection = std::net::TcpStream::connect(address)?;
        connection.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
        write!(
            connection,
            "{method} {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\nContent-Type: application/json\r\nCookie: __Host-castle={token}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )?;
        let mut reply = String::new();
        connection.read_to_string(&mut reply)?;
        Ok(reply)
    };
    for path in ["/", "/castle.js", "/sw.js", "/manifest.webmanifest"] {
        assert!(request("GET", path, "")?.starts_with("HTTP/1.1 404"));
    }
    for path in ["/v1/session", "/v1/signout"] {
        assert!(request("POST", path, "{}")?.starts_with("HTTP/1.1 404"));
    }
    assert!(request("POST", "/v1/sync", r#"{"action":"projects"}"#)?.starts_with("HTTP/1.1 401"));
    let client = Client::new(&endpoint, token.to_owned())?;
    let devices: Vec<castle_sync::DeviceInfo> = client.call(&Request::Devices)?;
    assert_eq!(devices.len(), 1);
    assert!(devices[0].current);
    Ok(())
}

#[test]
fn owners_manage_members_and_history_pages_contain_only_change_metadata() -> Result<()> {
    use castle_sync::{Change, Content, Entry, HistoryPage, MemberInfo};

    let dir = tempfile::tempdir()?;
    let db = dir.path().join("service.db");
    let owner = ticket(&db, "owner")?;
    let guest = ticket(&db, "guest")?;
    let (_service, url) = launch(&db)?;
    let (owner, _) = signin(&url, owner)?;
    let (guest, _) = signin(&url, guest)?;
    let project = "a".repeat(32);
    owner.call::<bool>(&Request::Create {
        project: project.clone(),
        name: "Team".into(),
    })?;
    let access = Request::Members {
        project: project.clone(),
    };
    let history = Request::History {
        project: project.clone(),
        before: None,
    };
    assert!(guest.call::<Value>(&history).is_err());
    let ticket = owner.call(&Request::Invite {
        project: project.clone(),
        role: "viewer".into(),
    })?;
    guest.call::<bool>(&Request::Accept { ticket })?;
    assert!(guest.call::<Value>(&access).is_err());
    owner.call::<bool>(&Request::SetRole {
        project: project.clone(),
        account: "guest".into(),
        role: "editor".into(),
    })?;
    let members: Vec<MemberInfo> = owner.call(&access)?;
    assert!(
        members
            .iter()
            .any(|m| m.account == "guest" && m.role == "editor")
    );
    for n in 1..=51 {
        guest.call::<Value>(&Request::Push {
            project: project.clone(),
            change: Change {
                identity: format!("{n:032x}"),
                operation: format!("{:032x}", n + 100),
                parent: None,
                parent_pending: false,
                resolves: None,
                entry: Some(Entry {
                    path: format!("notes/{n}.md"),
                    content: Content::Text {
                        source: "private note contents".into(),
                    },
                }),
            },
        })?;
    }
    let raw: Value = guest.call(&history)?;
    assert!(!raw.to_string().contains("private note contents"));
    let first: HistoryPage = serde_json::from_value(raw)?;
    assert_eq!(first.items.len(), 50);
    assert!(first.more);
    assert_eq!(first.items[0].path.as_deref(), Some("notes/51.md"));
    let last: HistoryPage = guest.call(&Request::History {
        project: project.clone(),
        before: Some(first.items[49].cursor),
    })?;
    assert_eq!(last.items.len(), 1);
    assert_eq!(last.items[0].path.as_deref(), Some("notes/1.md"));
    assert!(!last.more);
    owner.call::<bool>(&Request::RemoveMember {
        project,
        account: "guest".into(),
    })?;
    assert!(guest.call::<Value>(&history).is_err());
    Ok(())
}

#[test]
fn concurrent_task_date_and_time_changes_require_review_and_both_replicas_open() -> Result<()> {
    use castle_contracts::{MutateTaskInput, TaskCommand, TaskFields, TaskStatus};
    use castle_core::{CastleService, ServiceOptions};
    let temp = tempfile::tempdir()?;
    let db = temp.path().join("cloud.db");
    let desktop_ticket = ticket(&db, "owner")?;
    let phone_ticket = ticket(&db, "owner")?;
    let (_service, endpoint) = launch(&db)?;
    let (desktop, _) = signin(&endpoint, desktop_ticket)?;
    let (phone, _) = signin(&endpoint, phone_ticket)?;
    let input = temp.path().join("source");
    fs::create_dir_all(input.join("tasks"))?;
    let path = "tasks/report.md";
    fs::write(
        input.join(path),
        "---\ntype: task\nschema_version: 1\nid: task_report\ntitle: \"Report\"\nstatus: todo\nsort_order: 1000\ndescription: \"File report\"\ndue_date: \"2026-12-23\"\n---\n\n# Report\n",
    )?;
    let a = temp.path().join("desktop.castle");
    let b = temp.path().join("phone.castle");
    Project::import(&input, &a)?;
    let mut project = Project::open(&a)?;
    project.publish(&desktop, "Castle temporary task sync check")?;
    let id = project.project_id()?;
    drop(project);
    Project::download(&phone, &id, &b)?;
    let open = |file: &Path| {
        CastleService::open(ServiceOptions {
            library_root: file.to_owned(),
            repository_root: temp.path().to_owned(),
            daemon_cache: None,
        })
    };
    for (file, date, time) in [(&a, "", ""), (&b, "2026-12-23", "09:00")] {
        let mut service = open(file)?;
        let revision = service.read_source("task_report")?.revision;
        let fields = TaskFields {
            title: "Report".into(),
            description: "File report".into(),
            status: TaskStatus::Todo,
            target_date: date.into(),
            target_time: time.into(),
            recurrence: None,
            reminder_minutes: None,
            estimate_minutes: 0,
            tags: vec![],
            people_ids: vec![],
        };
        let edit = service.mutate_task_at_revision(
            MutateTaskInput {
                task_id: "task_report".into(),
                command: TaskCommand::Update { fields },
            },
            Some(&revision),
        )?;
        assert_eq!(
            (
                edit.task.target_date.as_str(),
                edit.task.target_time.as_str()
            ),
            (date, time)
        );
        service.project_library.commit()?;
        drop(service);
        open(file)?;
    }
    for (file, client) in [(&a, &desktop), (&b, &phone), (&a, &desktop)] {
        Project::open(file)?.exchange(client)?;
    }
    let conflicts = desktop.conflicts(&id)?;
    assert_eq!(conflicts.len(), 1);
    for file in [&a, &b] {
        let source = open(file)?.read_source("task_report")?;
        assert!(!source.markdown.contains("due_time:"));
    }
    desktop.resolve(&id, &conflicts[0], true)?;
    for (file, client) in [(&a, &desktop), (&b, &phone)] {
        Project::open(file)?.exchange(client)?;
        let restored = open(file)?.publication_compilation();
        let task = &restored.knowledge_base.tasks[0];
        assert_eq!(task.target_date, "2026-12-23");
        assert_eq!(task.target_time, "09:00");
    }
    assert!(desktop.conflicts(&id)?.is_empty());
    Ok(())
}

#[test]
fn conflict_pages_bound_bytes_and_count_and_restore_older_conflicts() -> Result<()> {
    use castle_sync::{Change, Content, Entry, Revision};
    let temp = tempfile::tempdir()?;
    let db = temp.path().join("store");
    let ticket = ticket(&db, "owner")?;
    let (_service, endpoint) = launch(&db)?;
    let (client, _) = signin(&endpoint, ticket)?;
    let file = temp.path().join("original.castle");
    Project::create(&file)?;
    let mut origin = Project::open(&file)?;
    let id = origin.project_id()?;
    client.call::<bool>(&Request::Create {
        project: id.clone(),
        name: "Review".into(),
    })?;
    origin.enable_sync(&endpoint)?;
    origin.upload_pending(&client)?;
    // No accepted operations should be sent again while their feed pages are pending.
    let no_access = Client::new(&endpoint, String::new())?;
    origin.upload_pending(&no_access)?;
    let push = |index: i64, source: String| -> Result<Revision> {
        client.call(&Request::Push {
            project: id.clone(),
            change: Change {
                identity: "e".repeat(32),
                operation: format!("{index:032x}"),
                parent: (index > 1).then(|| format!("{:032x}", 1)),
                parent_pending: false,
                resolves: None,
                entry: Some(Entry {
                    path: "review.md".into(),
                    content: Content::Text { source },
                }),
            },
        })
    };
    push(1, "original".into())?;
    push(2, "shared".into())?;
    assert!(push(3, "x".repeat(2 * 1024 * 1024))?.conflict);
    for index in 4..37 {
        assert!(push(index, format!("incoming {index}"))?.conflict);
    }
    let first = client.conflict_page(&id, 0)?;
    assert_eq!(first.items.len(), 1);
    assert!(first.more);
    let next = client.conflict_page(&id, first.items[0].cursor)?;
    assert_eq!(next.items.len(), 32);
    assert!(next.more);
    let last = client.conflict_page(&id, next.items.last().unwrap().cursor)?;
    assert_eq!(last.items.len(), 1);
    assert!(!last.more);
    let copy = temp.path().join("download.castle");
    Project::download(&client, &id, &copy)?;
    assert_eq!(Library::open(&copy)?.sync_status()?["conflicts"], 34);
    Ok(())
}

#[test]
fn a_downgraded_editor_can_pull_and_recover_pending_edits() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let db = temp.path().join("store");
    let owner = ticket(&db, "owner")?;
    let editor = ticket(&db, "editor")?;
    let (_service, url) = launch(&db)?;
    let (owner, _) = signin(&url, owner)?;
    let (editor, _) = signin(&url, editor)?;
    let a = temp.path().join("a.castle");
    let b = temp.path().join("b.castle");
    Project::create(&a)?;
    let mut project = Project::open(&a)?;
    project.publish(&owner, "Shared")?;
    let id = project.project_id()?;
    drop(project);
    let ticket = owner.call(&Request::Invite {
        project: id.clone(),
        role: "editor".into(),
    })?;
    editor.call::<bool>(&Request::Accept { ticket })?;
    Project::download(&editor, &id, &b)?;
    edit(&b, "notes/local.md", "local draft")?;
    owner.call::<bool>(&Request::SetRole {
        project: id.clone(),
        account: "editor".into(),
        role: "viewer".into(),
    })?;
    for body in ["update", "second update"] {
        edit(&a, "notes/shared.md", body)?;
        Project::open(&a)?.exchange(&owner)?;
        Project::open(&b)?.exchange(&editor)?;
        assert_eq!(text(&b, "notes/shared.md")?, body);
        assert_eq!(text(&b, "notes/local.md")?, "local draft");
    }
    let archive = temp.path().join("archive.castle");
    let recovered = temp.path().join("recovered.castle");
    let viewer = Library::open(&b)?;
    assert!(viewer.sync_status()?["pending"].as_u64().unwrap() > 0);
    viewer.export_pending(&archive)?;
    castle_project::import_recovery(&archive, &recovered)?;
    assert_eq!(text(&recovered, "notes/local.md")?, "local draft");
    assert!(!Library::open(&a)?.root().join("notes/local.md").exists());
    Ok(())
}

#[test]
fn offline_calendar_edits_and_date_moves_leave_one_valid_event() -> Result<()> {
    use castle_core::{CalendarEventEdit, CalendarEventFields, CastleService, ServiceOptions};
    let temp = tempfile::tempdir()?;
    let db = temp.path().join("store");
    let ticket = ticket(&db, "owner")?;
    let (_service, url) = launch(&db)?;
    let (client, _) = signin(&url, ticket)?;
    let source = temp.path().join("source");
    fs::create_dir_all(source.join("events/2026"))?;
    fs::write(
        source.join("events/2026/2026_12_10_walk.md"),
        "---\ntype: calendar_event\nschema_version: 1\nid: event_walk\ntitle: Walk\ndate: '2026-12-10'\nstart: '09:00'\nend: '11:00'\nkind: work\n---\n\n# Walk\n",
    )?;
    let a = temp.path().join("a.castle");
    let b = temp.path().join("b.castle");
    Project::import(&source, &a)?;
    let mut project = Project::open(&a)?;
    project.publish(&client, "Calendar")?;
    let id = project.project_id()?;
    drop(project);
    Project::download(&client, &id, &b)?;
    let open = |file: &Path| {
        CastleService::open(ServiceOptions {
            library_root: file.to_owned(),
            repository_root: temp.path().to_owned(),
            daemon_cache: None,
        })
    };
    let update = |file: &Path, change: fn(&mut CalendarEventFields)| -> Result<()> {
        let mut service = open(file)?;
        let (event, source) = service.read_calendar_event("event_walk")?;
        let mut fields = CalendarEventFields::from(&event);
        change(&mut fields);
        let edit = CalendarEventEdit {
            note_id: source.note_id,
            expected_revision: source.revision,
        };
        service.commit_write(|service| service.save_calendar_event(fields, Some(edit)))?;
        service.project_library.checkpoint()
    };
    let sync = || -> Result<()> {
        for file in [&a, &b, &a] {
            Project::open(file)?.exchange(&client)?;
        }
        for file in [&a, &b] {
            assert_eq!(
                open(file)?
                    .publication_compilation()
                    .knowledge_base
                    .calendar_events
                    .len(),
                1
            );
        }
        Ok(())
    };
    update(&a, |fields| fields.start_time = "10:00".into())?;
    update(&b, |fields| fields.end_time = "10:00".into())?;
    sync()?;
    let conflicts = client.conflicts(&id)?;
    assert_eq!(conflicts.len(), 1);
    client.resolve(&id, &conflicts[0], false)?;
    sync()?;
    update(&a, |fields| fields.date = "2026-12-11".into())?;
    update(&b, |fields| fields.date = "2026-12-12".into())?;
    sync()?;
    let moves = client.conflicts(&id)?;
    assert_eq!(moves.len(), 1);
    assert_eq!(moves[0].change.identity, conflicts[0].change.identity);
    client.resolve(&id, &moves[0], true)?;
    sync()?;
    for file in [&a, &b] {
        let (event, source) = open(file)?.read_calendar_event("event_walk")?;
        assert_eq!(event.date, "2026-12-12");
        assert_eq!(source.source_file, "events/2026/2026_12_12_walk.md");
        assert_eq!(event.start_time, "10:00");
        assert_eq!(event.end_time.as_deref(), Some("11:00"));
    }
    Ok(())
}

/// Two devices that share a project, and what each draws.
struct Drawers {
    dir: tempfile::TempDir,
    client: Client,
    project: String,
    files: [std::path::PathBuf; 2],
    _service: Service,
}

impl Drawers {
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("store");
        let ticket = ticket(&db, "owner")?;
        let (service, url) = launch(&db)?;
        let (client, _) = signin(&url, ticket)?;
        let source = dir.path().join("source");
        fs::create_dir_all(source.join("notes"))?;
        fs::write(source.join("notes/hello.md"), "# Hello\n")?;
        let files = ["a.castle", "b.castle"].map(|name| dir.path().join(name));
        Project::import(&source, &files[0])?;
        let mut first = Project::open(&files[0])?;
        first.publish(&client, "Drawings")?;
        let project = first.project_id()?;
        drop(first);
        Project::download(&client, &project, &files[1])?;
        Ok(Self {
            dir,
            client,
            project,
            files,
            _service: service,
        })
    }

    fn open(&self, device: usize) -> Result<castle_core::CastleService> {
        castle_core::CastleService::open(castle_core::ServiceOptions {
            library_root: self.files[device].clone(),
            repository_root: self.dir.path().to_owned(),
            daemon_cache: None,
        })
    }

    fn edit<T>(
        &self,
        device: usize,
        edit: impl FnOnce(&mut castle_core::CastleService) -> Result<T>,
    ) -> Result<T> {
        let mut service = self.open(device)?;
        let result = service.commit_write(edit)?;
        service.project_library.checkpoint()?;
        Ok(result)
    }

    fn change(
        &self,
        device: usize,
        page: &DrawingPage,
        put: &[&str],
        erase: &[&str],
    ) -> Result<()> {
        let change = castle_core::DrawingChange {
            put: put
                .iter()
                .map(|id| serde_json::json!({"id": id, "points": "0,0"}))
                .collect(),
            remove: erase.iter().map(|id| (*id).to_owned()).collect(),
        };
        self.edit(device, |service| service.edit_drawings(page, change))?;
        Ok(())
    }

    fn sync(&self) -> Result<()> {
        for device in [0, 1, 0] {
            Project::open(&self.files[device])?.exchange(&self.client)?;
        }
        ensure!(self.client.conflicts(&self.project)?.is_empty(), "Conflict");
        Ok(())
    }

    /// The strokes on a page, which have to be the same on both devices.
    fn ink(&self, page: &DrawingPage) -> Result<Vec<String>> {
        let [a, b] = [0, 1].map(|device| -> Result<Vec<String>> {
            let file = self.open(device)?.drawings(page)?;
            let ids = file.strokes.iter().map(|stroke| stroke["id"].as_str());
            let mut ids: Vec<_> = ids.map(|id| id.unwrap().to_owned()).collect();
            ids.sort();
            Ok(ids)
        });
        let (a, b) = (a?, b?);
        ensure!(a == b, "The devices differ: {a:?} and {b:?}");
        Ok(a)
    }
}

use castle_core::DrawingPage;

#[test]
fn two_devices_can_start_the_same_drawing_file_offline() -> Result<()> {
    let devices = Drawers::new()?;
    let month = DrawingPage::Calendar("2026-12".into());
    let note = DrawingPage::Note("notes/hello".into());
    devices.change(0, &month, &["a"], &[])?;
    devices.change(0, &month, &["b"], &[])?;
    devices.change(0, &note, &["c"], &[])?;
    devices.change(1, &month, &["d"], &[])?;
    devices.change(1, &month, &["e"], &[])?;
    devices.change(1, &note, &["f"], &[])?;
    devices.sync()?;
    assert_eq!(devices.ink(&month)?, ["a", "b", "d", "e"]);
    assert_eq!(devices.ink(&note)?, ["c", "f"]);
    Ok(())
}

#[test]
fn an_erased_stroke_does_not_return_after_sync() -> Result<()> {
    let devices = Drawers::new()?;
    let month = DrawingPage::Calendar("2026-12".into());
    devices.change(0, &month, &["a", "b"], &[])?;
    devices.sync()?;
    devices.change(0, &month, &["c"], &["a"])?;
    devices.change(1, &month, &["d"], &[])?;
    devices.sync()?;
    assert_eq!(devices.ink(&month)?, ["b", "c", "d"]);
    Ok(())
}

#[test]
fn a_drawing_file_can_be_deleted_and_started_again() -> Result<()> {
    let devices = Drawers::new()?;
    let note = DrawingPage::Note("notes/hello".into());
    devices.change(0, &note, &["old"], &[])?;
    devices.sync()?;
    devices.edit(0, |service| {
        let source = service.read_source("notes/hello")?;
        service.delete_source(castle_core::DeleteSourceInput {
            note_id: source.note_id,
            source_file: source.source_file,
            expected_revision: source.revision,
        })
    })?;
    devices.sync()?;
    assert!(devices.ink(&note)?.is_empty());
    devices.edit(1, |service| {
        service.create_source(castle_core::CreateSourceInput {
            note_id: "notes/hello".into(),
            source_file: "notes/hello.md".into(),
            markdown: "# Hello again\n".into(),
        })
    })?;
    devices.change(1, &note, &["new"], &[])?;
    devices.sync()?;
    assert_eq!(devices.ink(&note)?, ["new"]);
    Ok(())
}

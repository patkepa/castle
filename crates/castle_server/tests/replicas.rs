use anyhow::{Result, ensure};
use castle_project::{Library, Project};
use castle_sync::{Client, Request};
use iroh::{
    Endpoint, EndpointAddr, RelayMode, address_lookup::memory::MemoryLookup, endpoint::presets,
};
use serde_json::Value;
use std::{fs, path::Path, process::Command, sync::OnceLock, thread};
use tokio::{
    runtime::{Builder, Runtime},
    sync::oneshot,
};

struct Service(Option<oneshot::Sender<()>>, Option<thread::JoinHandle<()>>);
impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.take().unwrap().send(());
        self.1.take().unwrap().join().unwrap();
    }
}

// One client endpoint for all tests. All discovery and QUIC traffic stays on loopback.
fn network() -> &'static (Runtime, MemoryLookup) {
    static NETWORK: OnceLock<(Runtime, MemoryLookup)> = OnceLock::new();
    NETWORK.get_or_init(|| {
        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let lookup = MemoryLookup::new();
        let client = runtime
            .block_on(async {
                Endpoint::builder(presets::Minimal)
                    .clear_ip_transports()
                    .bind_addr("127.0.0.1:0")
                    .unwrap()
                    .relay_mode(RelayMode::Disabled)
                    .address_lookup(lookup.clone())
                    .bind()
                    .await
            })
            .unwrap();
        Client::use_iroh_endpoint(client).unwrap();
        (runtime, lookup)
    })
}

// Seed a paired device directly in the disposable store, before starting its host.
fn register(path: &Path, account: &str) -> Result<(String, String)> {
    network().0.block_on(async {
        let db = castle_server::open_store(path).await?;
        let mut bytes = [0; 64];
        getrandom::fill(&mut bytes)?;
        let token = castle_sync::digest(&bytes[..32]);
        let id = castle_sync::digest(&bytes[32..]);
        db.execute(
            "INSERT INTO device VALUES(?,?,?,?)",
            turso::params![
                id.as_str(),
                account,
                "test",
                castle_sync::digest(token.as_bytes())
            ],
        )
        .await?;
        Ok((token, id))
    })
}
fn launch(path: &Path) -> Result<(Service, String)> {
    let path = path.to_owned();
    let (ready, address) = std::sync::mpsc::channel();
    let (stop, closed) = oneshot::channel();
    let thread = thread::spawn(move || {
        let (rt, lookup) = network();
        rt.block_on(async {
            let db = castle_server::open_store(&path).await.unwrap();
            let host = Endpoint::builder(presets::Minimal)
                .clear_ip_transports()
                .bind_addr("127.0.0.1:0")
                .unwrap()
                .relay_mode(RelayMode::Disabled)
                .alpns(vec![castle_sync::IROH_ALPN.to_vec()])
                .bind()
                .await
                .unwrap();
            lookup.set_endpoint_info(
                EndpointAddr::new(host.id()).with_ip_addr(host.bound_sockets()[0]),
            );
            ready.send(format!("iroh://{}", host.id())).unwrap();
            tokio::select! {
                _ = castle_server::serve_iroh(host, db, None) => (),
                _ = closed => (),
            }
        });
    });
    Ok((Service(Some(stop), Some(thread)), address.recv()?))
}
fn connect(endpoint: &str, (token, device): (String, String)) -> Result<(Client, String)> {
    Ok((Client::new(endpoint, token)?, device))
}

#[test]
fn tablet_reopens_a_legacy_replica_and_syncs_both_directions() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let server = dir.path().join("host.db");
    let first = register(&server, "owner")?;
    let second = register(&server, "owner")?;
    let (_service, endpoint) = launch(&server)?;
    let (desktop, _) = connect(&endpoint, first)?;
    let (tablet, _) = connect(&endpoint, second)?;
    let original = dir.path().join("desktop.castle");
    Project::create(&original)?;
    let mut project = Project::open(&original)?;
    project.publish(&desktop, "Fieldwork")?;
    let id = project.project_id()?;
    drop(project);
    let cache = dir.path().join(format!("{id}.castle"));
    assert_eq!(Project::prepare_replica(&tablet, &id, &cache)?, cache);
    let edit = |path: &Path, name: &str| -> Result<()> {
        let mut library = Library::open(path)?;
        fs::write(library.root().join(name), name)?;
        library.commit()
    };
    edit(&cache, "notes/tablet.md")?;
    let status = Library::open(&cache)?.sync_status()?;
    assert_eq!(status["pending"], 1);
    // Reproduce the format 2 header and separate sync state on an upgraded iPad.
    network().0.block_on(async {
        let database = turso::Builder::new_local(cache.to_str().unwrap()).build().await?;
        let db = database.connect()?;
        db.execute_batch(
            "CREATE TABLE sync_state(singleton INTEGER PRIMARY KEY, endpoint TEXT NOT NULL, cursor INTEGER NOT NULL);
             INSERT INTO sync_state SELECT 1,endpoint,cursor FROM project;
             ALTER TABLE project RENAME TO current_project;
             CREATE TABLE project(format TEXT PRIMARY KEY, version INTEGER NOT NULL, uuid TEXT NOT NULL, revision INTEGER NOT NULL);
             INSERT INTO project SELECT format,2,uuid,revision FROM current_project;
             DROP TABLE current_project;"
        ).await?;
        let mut rows = db.query("PRAGMA wal_checkpoint(TRUNCATE)", ()).await?;
        assert_eq!(rows.next().await?.unwrap().get::<i64>(0)?, 0);
        Ok::<_, anyhow::Error>(())
    })?;
    let before = fs::read(&cache)?;
    assert!(Project::open(&cache).is_err());
    assert!(Project::prepare_replica(&tablet, &"0".repeat(32), &cache).is_err());
    edit(&original, "notes/desktop.md")?;
    Project::open(&original)?.exchange(&desktop)?;
    let upgraded = Project::prepare_replica(&tablet, &id, &cache)?;
    assert_ne!(upgraded, cache);
    assert_eq!(Library::open(&upgraded)?.sync_status()?, status);
    Project::open(&upgraded)?.exchange(&tablet)?;
    Project::open(&original)?.exchange(&desktop)?;
    assert_eq!(Project::prepare_replica(&tablet, &id, &cache)?, upgraded);
    for path in [&original, &upgraded] {
        let library = Library::open(path)?;
        for name in ["notes/tablet.md", "notes/desktop.md"] {
            assert_eq!(fs::read_to_string(library.root().join(name))?, name);
        }
        assert_eq!(library.sync_status()?["pending"], 0);
    }
    assert_eq!(fs::read(cache)?, before);
    Ok(())
}

#[test]
fn desktop_and_phone_reconcile_offline_with_revocation_and_restore() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let server = dir.path().join("cloud.db");
    let desktop_device = register(&server, "owner")?;
    let phone_device = register(&server, "owner")?;
    let guest_device = register(&server, "reader")?;
    let (service, endpoint) = launch(&server)?;
    let (desktop, _) = connect(&endpoint, desktop_device)?;
    let (phone, device) = connect(&endpoint, phone_device)?;
    let (guest, _) = connect(&endpoint, guest_device)?;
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
    assert!(
        guest
            .call::<bool>(&Request::Revoke {
                device: device.clone()
            })
            .is_err()
    );
    assert!(phone.projects().is_ok());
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
    let exported = dir.path().join("exported.castle");
    ensure!(
        Command::new(env!("CARGO_BIN_EXE_castle-server"))
            .arg("--database")
            .arg(&backup)
            .arg("export")
            .arg(&id)
            .arg(&exported)
            .status()?
            .success(),
        "Project export failed"
    );
    assert_eq!(text(&exported, "task.md")?, text(&a, "task.md")?);
    assert_eq!(
        fs::read(Library::open(&exported)?.root().join("recording.mp4"))?,
        vec![42; 1024 * 1024 + 1]
    );
    let check = register(&backup, "owner")?;
    let (_restored, url) = launch(&backup)?;
    let (restored, _) = connect(&url, check)?;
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
    let registered = register(&db, "owner")?;
    let (_service, endpoint) = launch(&db)?;
    let (client, _) = connect(&endpoint, registered)?;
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
    let registered = register(&db, "person")?;
    let (_service, endpoint) = launch(&db)?;
    let (client, device) = connect(&endpoint, registered)?;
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
    let writer_device = register(&db, "owner")?;
    let reader_device = register(&db, "owner")?;
    let guest_device = register(&db, "guest")?;
    let (_server, endpoint) = launch(&db)?;
    let (writer, _) = connect(&endpoint, writer_device)?;
    let (reader, _) = connect(&endpoint, reader_device)?;
    let (guest, _) = connect(&endpoint, guest_device)?;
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
fn only_paired_iroh_devices_can_sync_and_update_their_display_name() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let db = temp.path().join("service.db");
    let me = register(&db, "user")?;
    let them = register(&db, "user")?;
    let (_service, endpoint) = launch(&db)?;
    let (client, own) = connect(&endpoint, me)?;
    let (other, second) = connect(&endpoint, them)?;
    for invalid in ["http://127.0.0.1:8941", "https://castle.example"] {
        assert!(Client::new(invalid, String::new()).is_err());
    }
    let unknown = Client::new(&endpoint, "b".repeat(64))?;
    assert!(castle_sync::is_unauthorized(
        &unknown.projects().unwrap_err()
    ));
    let devices = || client.call::<Vec<castle_sync::DeviceInfo>>(&Request::Devices);
    let before = devices()?;
    assert_eq!(before.len(), 2);
    assert!(before.iter().any(|d| d.current && d.id == own && d.online));
    assert!(before.iter().any(|d| d.id == second && !d.online));
    other.call::<bool>(&Request::RenameDevice {
        name: "Library iPad".into(),
    })?;
    assert!(
        devices()?
            .iter()
            .any(|d| d.label == "Library iPad" && d.online && !d.current)
    );
    assert!(
        other
            .call::<bool>(&Request::RenameDevice { name: "\n".into() })
            .is_err()
    );
    client.call::<bool>(&Request::Revoke { device: second })?;
    assert_eq!(devices()?.len(), 1);
    assert!(castle_sync::is_unauthorized(&other.projects().unwrap_err()));
    Ok(())
}

#[test]
fn owners_manage_members_and_history_pages_contain_only_change_metadata() -> Result<()> {
    use castle_sync::{Change, Content, Entry, HistoryPage, MemberInfo};

    let dir = tempfile::tempdir()?;
    let db = dir.path().join("service.db");
    let owner = register(&db, "owner")?;
    let guest = register(&db, "guest")?;
    let (_service, url) = launch(&db)?;
    let (owner, _) = connect(&url, owner)?;
    let (guest, _) = connect(&url, guest)?;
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
    let desktop_device = register(&db, "owner")?;
    let phone_device = register(&db, "owner")?;
    let (_service, endpoint) = launch(&db)?;
    let (desktop, _) = connect(&endpoint, desktop_device)?;
    let (phone, _) = connect(&endpoint, phone_device)?;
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
    let registered = register(&db, "owner")?;
    let (_service, endpoint) = launch(&db)?;
    let (client, _) = connect(&endpoint, registered)?;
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
    let owner = register(&db, "owner")?;
    let editor = register(&db, "editor")?;
    let (_service, url) = launch(&db)?;
    let (owner, _) = connect(&url, owner)?;
    let (editor, _) = connect(&url, editor)?;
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
fn new_calendar_events_reach_an_open_phone_without_polling() -> Result<()> {
    sync_calendar_events(1)
}

#[test]
#[ignore = "publishes a 1,000-note library to a local Iroh host"]
fn measure_live_calendar_sync() -> Result<()> {
    sync_calendar_events(1000)
}

fn sync_calendar_events(notes: usize) -> Result<()> {
    use castle_core::{CalendarEventFields, CastleService, ServiceOptions};
    use castle_project::CloudPoller;
    use std::{
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    };

    let temp = tempfile::tempdir()?;
    let db = temp.path().join("store");
    let desktop = register(&db, "owner")?;
    let tablet = register(&db, "owner")?;
    let phone = register(&db, "owner")?;
    let (_service, url) = launch(&db)?;
    let (desktop, _) = connect(&url, desktop)?;
    let source = temp.path().join("source");
    fs::create_dir_all(source.join("events/2026"))?;
    fs::create_dir_all(source.join("notes"))?;
    for i in 0..notes {
        fs::write(
            source.join(format!("notes/n-{i}.md")),
            format!("# Note {i}\n"),
        )?;
    }
    let original = temp.path().join("desktop.castle");
    Project::import(&source, &original)?;
    let mut origin = Project::open(&original)?;
    origin.publish(&desktop, "Calendar")?;
    let id = origin.project_id()?;
    let (wake, events) = mpsc::channel();
    let mut devices = Vec::new();
    for (index, registration) in [tablet, phone].into_iter().enumerate() {
        let (client, _) = connect(&url, registration)?;
        let path = temp.path().join(format!("{index}.castle"));
        Project::download(&client, &id, &path)?;
        let mut service = CastleService::open_app(
            ServiceOptions {
                library_root: path,
                repository_root: temp.path().to_owned(),
                daemon_cache: None,
            },
            &temp.path().join(format!("cache-{index}")),
        )?;
        let send = wake.clone();
        let mut poller = CloudPoller::new(move || {
            let _ = send.send(index);
        })
        .with_client(Arc::new(client));
        poller.tick(&mut service.project_library)?;
        devices.push((service, poller));
    }
    let receive = |devices: &mut [(CastleService, CloudPoller)]| -> Result<usize> {
        let index = events.recv_timeout(Duration::from_secs(5))?;
        let (service, poller) = &mut devices[index];
        let update = poller.tick_update(&mut service.project_library)?;
        ensure!(poller.error.is_none(), "{:?}", poller.error);
        service.refresh_after_sync(update)?;
        Ok(index)
    };
    // Both initial pulls finish and arm their watches before the edit.
    for _ in 0..2 {
        receive(&mut devices)?;
    }
    for (title, date) in [
        ("Walk", "2026-12-10"),
        ("Lunch", "2026-12-10"),
        ("Dinner", "2026-12-10"),
        ("Breakfast", "2027-01-01"),
    ] {
        let fields = CalendarEventFields {
            title: title.into(),
            description: String::new(),
            date: date.into(),
            start_time: "09:00".into(),
            end_time: "10:00".into(),
            end_date: String::new(),
            recurrence: None,
            repeat_until: String::new(),
            kind: castle_contracts::CalendarEventKind::Work,
            color: None,
            people_ids: Vec::new(),
        };
        let (ipad, poller) = &mut devices[0];
        let start = Instant::now();
        let saved = ipad.commit_calendar_event(fields, None)?;
        let committed = start.elapsed();
        let update = poller.tick_update(&mut ipad.project_library)?;
        ipad.refresh_after_sync(update)?;
        loop {
            if receive(&mut devices)? == 1
                && devices[1]
                    .0
                    .publication_compilation()
                    .knowledge_base
                    .calendar_events
                    .iter()
                    .any(|e| e.note_id == saved.note_id && e.title == title && e.date == date)
            {
                break;
            }
        }
        if notes >= 512 {
            eprintln!(
                "{notes} notes, {title}, save {committed:?}, through phone publication {:?}",
                start.elapsed()
            );
            for (device, _) in &devices {
                assert!(device.project_library.has_deferred_notes());
                assert!(!device.library_changed_since_publication()?);
            }
        }
    }
    Ok(())
}

#[test]
fn offline_calendar_edits_and_date_moves_leave_one_valid_event() -> Result<()> {
    use castle_core::{CalendarEventEdit, CalendarEventFields, CastleService, ServiceOptions};
    let temp = tempfile::tempdir()?;
    let db = temp.path().join("store");
    let registered = register(&db, "owner")?;
    let (_service, url) = launch(&db)?;
    let (client, _) = connect(&url, registered)?;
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
        let registered = register(&db, "owner")?;
        let (service, url) = launch(&db)?;
        let (client, _) = connect(&url, registered)?;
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

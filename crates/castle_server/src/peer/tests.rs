use super::*;
use castle_sync::{Client, DeviceInfo, PairingLink, PairingStatus, Request as Rpc};
use iroh::{EndpointAddr, RelayMode, address_lookup::memory::MemoryLookup};

#[test]
fn existing_identity_is_preserved_and_invalid_files_are_never_replaced() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("test.db");
    let file = dir.path().join("test.db.iroh-key");
    let first = identity(&db)?.public();
    assert_eq!(first, identity(&db)?.public());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644))?;
        assert!(identity(&db).is_err());
    }
    std::fs::write(&file, "invalid")?;
    assert!(identity(&db).is_err());
    assert_eq!(std::fs::read(&file)?, b"invalid");
    Ok(())
}

async fn local_server(db: &Path, lookup: &MemoryLookup) -> Result<Endpoint> {
    let server = Endpoint::builder(presets::Minimal)
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0")?
        .relay_mode(RelayMode::Disabled)
        .secret_key(identity(db)?)
        .alpns(vec![castle_sync::IROH_ALPN.to_vec()])
        .bind()
        .await?;
    lookup
        .set_endpoint_info(EndpointAddr::new(server.id()).with_ip_addr(server.bound_sockets()[0]));
    Ok(server)
}

async fn desktop(
    db: Rc<Mutex<Connection>>,
    id: iroh::EndpointId,
    changes: Changes,
) -> Result<Client> {
    let mut store = db.lock().await;
    store::init(&store).await?;
    let ticket = store::login_ticket(&store, "owner").await?;
    let account = store::handle(
        &mut store,
        "",
        Rpc::SignIn {
            ticket,
            device: "Computer".into(),
        },
    )
    .await?;
    drop(store);
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let host = Client::new(
        &format!("http://{}", listener.local_addr()?),
        account["token"].as_str().unwrap().into(),
    )?;
    tokio::task::spawn_local(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let (db, changes) = (db.clone(), changes.clone());
            tokio::task::spawn_local(async move {
                let _ = http1::Builder::new()
                    .serve_connection(
                        TokioIo::new(socket),
                        service_fn(move |request| {
                            route(db.clone(), changes.clone(), Access::Http(Some(id)), request)
                        }),
                    )
                    .await;
            });
        }
    });
    Ok(host)
}

fn enroll(host: &Client, id: iroh::EndpointId) -> Result<Client> {
    let qr = host.start_pairing()?.url();
    let link = PairingLink::parse(&qr).unwrap();
    assert_eq!(link.endpoint(), format!("iroh://{id}"));
    // Use a disposable token instead of writing to the user's keychain.
    let phone = Client::new(link.endpoint(), "1".repeat(64))?;
    let claim = Rpc::PairDevice {
        id: link.id().into(),
        device: "iPhone".into(),
    };
    let status: PairingStatus = phone.call(&claim)?;
    assert!(castle_sync::is_unauthorized(&phone.projects().unwrap_err()));
    let review: PairingStatus = host.call(&Rpc::CheckPairing {
        id: link.id().into(),
    })?;
    assert_eq!(status, review);
    let PairingStatus::Confirm { code, .. } = review else {
        anyhow::bail!("No code")
    };
    assert!(host.call::<bool>(&Rpc::ApprovePairing {
        id: link.id().into(),
        code
    })?);
    assert_eq!(phone.call::<PairingStatus>(&claim)?, PairingStatus::Paired);
    Ok(phone)
}

#[tokio::test]
async fn pair_from_loopback_sync_over_iroh_reconnect_and_revoke() -> Result<()> {
    tokio::task::LocalSet::new()
        .run_until(async {
            let dir = tempfile::tempdir()?;
            let path = dir.path().join("test.db");
            let lookup = MemoryLookup::new();
            let server = local_server(&path, &lookup).await?;
            let id = server.id();
            // The test relay binds only loopback and generates a temporary certificate.
            let (map, url, _relay) = iroh::test_utils::run_relay_server_with(false).await?;
            let endpoint = Endpoint::builder(presets::Minimal)
                .ca_tls_config(iroh::tls::CaTlsConfig::insecure_skip_verify())
                .clear_ip_transports()
                .bind_addr("127.0.0.1:0")?
                .relay_mode(RelayMode::Custom(map.clone()))
                .address_lookup(lookup.clone())
                .bind()
                .await?;
            Client::use_iroh_endpoint(endpoint.clone())?;
            let storage = Builder::new_local(":memory:").build().await?;
            let db = Rc::new(Mutex::new(storage.connect()?));
            let changes = Changes::default();
            let host = desktop(db.clone(), id, changes.clone()).await?;
            tokio::task::spawn_local(serve(server.clone(), db.clone(), changes.clone()));
            let (host, phone) = tokio::task::spawn_blocking(move || -> Result<_> {
                let phone = enroll(&host, id)?;
                phone.call::<serde_json::Value>(&Rpc::Create {
                    project: "a".repeat(32),
                    name: "Shared".into(),
                })?;
                assert_eq!(host.projects()?[0].name, "Shared");
                Ok((host, phone))
            })
            .await??;
            server.close().await;
            // Simulate losing the direct route. The restarted server has no IP
            // transport at all, so the next request must use the relay.
            let restarted = Endpoint::builder(presets::Minimal)
                .clear_ip_transports()
                .relay_mode(RelayMode::Custom(map))
                .ca_tls_config(iroh::tls::CaTlsConfig::insecure_skip_verify())
                .secret_key(identity(&path)?)
                .alpns(vec![castle_sync::IROH_ALPN.to_vec()])
                .bind()
                .await?;
            tokio::time::timeout(Duration::from_secs(10), restarted.online()).await?;
            lookup.set_endpoint_info(EndpointAddr::new(id).with_relay_url(url));
            assert_eq!(restarted.id(), id);
            tokio::task::spawn_local(serve(restarted.clone(), db, changes));
            Client::network_change();
            tokio::task::spawn_blocking(move || -> Result<()> {
                assert_eq!(phone.projects()?[0].name, "Shared");
                let change = castle_sync::Change {
                    operation: "b".repeat(32),
                    identity: "c".repeat(32),
                    parent: None,
                    parent_pending: false,
                    resolves: None,
                    entry: Some(castle_sync::Entry {
                        path: "notes/mobile.md".into(),
                        content: castle_sync::Content::Text {
                            source: "Back online".into(),
                        },
                    }),
                };
                let push = Rpc::Push {
                    project: "a".repeat(32),
                    change: change.clone(),
                };
                phone.call::<castle_sync::Revision>(&push)?;
                phone.call::<castle_sync::Revision>(&push)?;
                let page: Vec<castle_sync::Revision> = host.call(&Rpc::Pull {
                    project: "a".repeat(32),
                    after: 0,
                })?;
                assert_eq!(page.len(), 1);
                assert_eq!(page[0].change, change);
                let host = Arc::new(host);
                let phone = Arc::new(phone);
                live_pair(host.clone(), phone.clone())?;
                let devices: Vec<DeviceInfo> = phone.call(&Rpc::Devices)?;
                let device = devices.into_iter().find(|d| d.current).unwrap().id;
                host.call::<bool>(&Rpc::Revoke { device })?;
                assert!(castle_sync::is_unauthorized(&phone.projects().unwrap_err()));
                let watch = Rpc::WatchPresence {
                    project: "a".repeat(32),
                    after: None,
                };
                assert!(castle_sync::is_unauthorized(
                    &phone.call::<castle_sync::PresencePage>(&watch).unwrap_err()
                ));
                assert!(
                    host.call::<castle_sync::PresencePage>(&watch)?
                        .peers
                        .is_empty()
                );
                Ok(())
            })
            .await??;
            endpoint.close().await;
            restarted.close().await;
            Ok(())
        })
        .await
}

/// Exercise the same watch + owner wake loop that drives the two open apps.
/// These disposable clients never touch the user's Keychain.
fn live_pair(host: Arc<Client>, ipad: Arc<Client>) -> Result<()> {
    use castle_project::{CloudPoller, Library, Project, SyncUpdate};
    use castle_sync::{LiveView, NoteCaret, PresencePage};
    use std::{fs, sync::mpsc};

    let project = "a".repeat(32);
    let watch = |after| Rpc::WatchPresence {
        project: project.clone(),
        after,
    };
    let initial: PresencePage = host.call(&watch(None))?;
    assert!(initial.peers.is_empty());
    let first = serde_json::json!({"id":"stroke","kind":"pen","points":"10,20 30,40","color":"#55bbff","version":1,"width":2});
    let drawing = LiveView::Canvas {
        path: "test.canvas".into(),
        cursor: Some((30., 40.)),
        ink: vec![first.clone()],
    };
    let present = |session: &str, view| Rpc::Present {
        project: project.clone(),
        session: session.repeat(32),
        view,
    };
    // A watch woken by a peer has no dependency on the durable cursor.
    let pending = watch(Some(initial.version));
    let reader = host.clone();
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(reader.call::<PresencePage>(&pending));
    });
    ipad.call::<bool>(&present("1", Some(drawing.clone())))?;
    let preview = receive.recv_timeout(Duration::from_secs(2))??;
    assert_eq!(preview.peers.len(), 1);
    assert_eq!(preview.peers[0].view, drawing);
    assert_eq!(preview.peers[0].label, "iPhone");
    assert!(ipad.call::<PresencePage>(&watch(None))?.peers.is_empty());
    let note = LiveView::Note {
        id: "notes/mobile".into(),
        caret: Some(NoteCaret {
            block: 1,
            cell: None,
            offset: 2,
            upstream: false,
        }),
    };
    host.call::<bool>(&present("2", Some(note.clone())))?;
    assert_eq!(ipad.call::<PresencePage>(&watch(None))?.peers[0].view, note);
    let history: Vec<castle_sync::Revision> = ipad.call(&Rpc::Pull {
        project: project.clone(),
        after: 0,
    })?;
    assert_eq!(history.len(), 1, "presence must not create revisions");

    let dir = tempfile::tempdir()?;
    let (desktop, tablet) = (
        dir.path().join("Mac.castle"),
        dir.path().join("iPad.castle"),
    );
    let root = dir.path().join("source");
    fs::create_dir_all(root.join("canvas"))?;
    fs::create_dir_all(root.join("notes"))?;
    fs::write(
        root.join("canvas/test.canvas"),
        r#"{"nodes":[],"edges":[]}"#,
    )?;
    fs::write(root.join("notes/a.md"), "Before\n")?;
    Project::import(&root, &desktop)?;
    let mut origin = Project::open(&desktop)?;
    origin.publish(&host, "Whiteboard")?;
    Project::download(&ipad, &origin.project_id()?, &tablet)?;
    drop(origin);
    let mut libraries = [Library::open(&desktop)?, Library::open(&tablet)?];
    let (wake, events) = mpsc::channel();
    let mut pollers = [host, ipad]
        .into_iter()
        .enumerate()
        .map(|(index, client)| {
            let sender = wake.clone();
            CloudPoller::new(move || {
                let _ = sender.send(index);
            })
            .with_client(client)
        })
        .collect::<Vec<_>>();
    for (poller, library) in pollers.iter_mut().zip(&mut libraries) {
        poller.tick(library)?;
    }
    for _ in 0..2 {
        let device = events.recv_timeout(Duration::from_secs(3))?;
        pollers[device].tick(&mut libraries[device])?;
        assert!(pollers[device].error.is_none());
    }
    let board = serde_json::json!({"nodes":[],"edges":[],"castleDrawings":[first]}).to_string();
    for (writer, path, source) in [
        (1, "canvas/test.canvas", board.as_str()),
        (0, "notes/a.md", "Live\n"),
    ] {
        let reader = 1 - writer;
        let file = libraries[reader].root().join(path);
        fs::write(libraries[writer].root().join(path), source)?;
        libraries[writer].commit_live_edit()?;
        pollers[writer].tick(&mut libraries[writer])?;
        // No reconnect or periodic fallback. Only worker notifications.
        loop {
            let device = events.recv_timeout(Duration::from_secs(3))?;
            let update = pollers[device].tick_update(&mut libraries[device])?;
            ensure!(
                pollers[device].error.is_none(),
                "{:?}",
                pollers[device].error
            );
            if device == reader && update == SyncUpdate::ReplacedFile(path.into()) {
                break;
            }
        }
        assert_eq!(fs::read_to_string(file)?, source);
    }
    Ok(())
}

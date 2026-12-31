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

async fn desktop(db: Rc<Mutex<Connection>>, id: iroh::EndpointId) -> Result<Client> {
    let store = db.lock().await;
    store::init(&store).await?;
    let (secret, _) = store::enroll_local(&store, "owner", "Computer").await?;
    Client::new(&format!("iroh://{id}"), secret)
}

fn enroll(host: &Client, id: iroh::EndpointId) -> Result<Client> {
    let target = "a".repeat(32);
    for project in ["b".repeat(32), target.clone()] {
        host.call::<bool>(&Rpc::Create {
            project,
            name: "Library".into(),
        })?;
    }
    let qr = host.start_pairing_for(Some(target.clone()))?.url();
    assert!(!qr.contains(&target));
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
    assert!(castle_sync::is_unauthorized(
        &phone.pairing_project(link.id()).unwrap_err()
    ));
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
    assert_eq!(phone.pairing_project(link.id())?, Some(target.clone()));
    assert_eq!(phone.pairing_project(link.id())?, Some(target));
    let rescan = host.start_pairing_for(Some("b".repeat(32)))?;
    assert_eq!(phone.pairing_project(rescan.id())?, Some("b".repeat(32)));
    host.call::<bool>(&Rpc::CancelPairing {
        id: rescan.id().into(),
    })?;
    assert_eq!(phone.pairing_project(rescan.id())?, None);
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
            let bridge = DesktopHost::new(dir.path().to_owned());
            bridge.agents.load_limits(dir.path());
            let changes = Changes {
                agents: Some(bridge.agents.clone()),
                ..Changes::default()
            };
            let host = desktop(db.clone(), id).await?;
            tokio::task::spawn_local(serve(server.clone(), db.clone(), changes.clone()));
            let (host, phone, (bridge, session), revision) =
                tokio::task::spawn_blocking(move || -> Result<_> {
                    let host = Arc::new(host);
                    let phone = Arc::new(enroll(&host, id)?);
                    assert_eq!(phone.projects()?.len(), 2);
                    stream_pair(host.clone(), phone.clone())?;
                    let (revision, session) = watch_agents(&phone, &bridge, None, None)?;
                    Ok((host, phone, (bridge, session), revision))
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
                assert_eq!(phone.projects()?[0].name, "Library");
                // Resume the same view after the direct connection goes away.
                let (current, mut session) =
                    watch_agents(&phone, &bridge, Some(session), Some(revision))?;
                assert_ne!(current, revision);
                queue_followup(&phone, &mut session.calls)?;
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
                stream_pair(host.clone(), phone.clone())?;
                live_pair(host.clone(), phone.clone())?;
                let devices: Vec<DeviceInfo> = phone.call(&Rpc::Devices)?;
                let device = devices.into_iter().find(|d| d.current).unwrap().id;
                let reader = phone.clone();
                let (ready, listening) = std::sync::mpsc::channel();
                let subscription = std::thread::spawn(move || {
                    reader.subscribe_presence(&"a".repeat(32), |_| ready.send(()).is_ok())
                });
                listening.recv_timeout(Duration::from_secs(3))?;
                drop(listening);
                host.call::<bool>(&Rpc::Revoke { device })?;
                assert!(!session.lease.active());
                // Revocation closes an already-authorized reader before it
                // can receive another snapshot, even an empty one.
                assert!(subscription.join().unwrap().is_err());
                assert!(castle_sync::is_unauthorized(&phone.projects().unwrap_err()));
                let project = "a".repeat(32);
                assert!(castle_sync::is_unauthorized(
                    &first_page(&phone, &project).unwrap_err()
                ));
                assert!(first_page(&host, &project)?.peers.is_empty());
                Ok(())
            })
            .await??;
            endpoint.close().await;
            restarted.close().await;
            Ok(())
        })
        .await
}

fn watch_agents(
    phone: &Client,
    bridge: &DesktopHost,
    session: Option<AgentSession>,
    after: Option<u64>,
) -> Result<(u64, AgentSession)> {
    use castle_sync::agents::{Access, Reply, Request, Snapshot};
    std::thread::scope(|scope| {
        let mut incoming = bridge.listen_for_agents();
        let view = scope.spawn(|| {
            phone.call::<Reply>(&Rpc::AgentsV1 {
                request: Request::Watch {
                    changes: false,
                    thread: None,
                    after,
                },
            })
        });
        if after.is_some() {
            bridge.agents_changed();
        }
        let runtime = tokio::runtime::Handle::current();
        let mut session = match session {
            Some(session) => session,
            None => runtime
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(5), incoming.recv()).await
                })?
                .context("missing automatic Agents session")?,
        };
        assert_eq!(session.access, Access::Approve);
        let call = runtime
            .block_on(async {
                tokio::time::timeout(Duration::from_secs(5), session.calls.recv()).await
            })?
            .context("missing Agents request")?;
        call.respond(|_, revision| {
            Reply::Snapshot(Box::new(Snapshot {
                accepts_context: true,
                catalog: Some(vec![]),
                revision,
                access: session.access,
                grant: "one".into(),
                folder: "Example".into(),
                ticket: "ticket".into(),
                accepted: None,
                agents: vec![],
                threads: vec![],
                selected: None,
            }))
        });
        let Reply::Snapshot(view) = view.join().unwrap()? else {
            anyhow::bail!("missing view")
        };
        assert!(view.catalog.is_some() && view.accepts_context);
        Ok((view.revision, session))
    })
}

/// Exercise a model-specific follow-up on the relay path. The revision
/// assertion in the caller also verifies that only the note entered sync.
fn queue_followup(
    phone: &Client,
    inbox: &mut tokio::sync::mpsc::Receiver<AgentCall>,
) -> Result<()> {
    use castle_sync::agents::{Action, ChatAction, Choice, ContextKind, Record, Reply, Request};
    std::thread::scope(|scope| {
        let response = scope.spawn(|| {
            phone.call::<Reply>(&Rpc::AgentsV1 {
                request: Request::Act {
                    ticket: "ticket".into(),
                    action: Action::Chat {
                        thread: "work".into(),
                        turn: "current".into(),
                        command: ChatAction::Queue {
                            prompt: "Check changes".into(),
                            records: vec![Record {
                                kind: ContextKind::Task,
                                title: "Check sidebar".into(),
                                text: "Verify filtering".into(),
                            }],
                            choice: Some(Choice {
                                model: "test".into(),
                                effort: Some("high".into()),
                            }),
                        },
                    },
                },
            })
        });
        let call = tokio::runtime::Handle::current()
            .block_on(async { tokio::time::timeout(Duration::from_secs(5), inbox.recv()).await })?
            .context("missing Agents follow-up")?;
        call.respond(|request, _| {
            let Request::Act {
                ticket,
                action:
                    Action::Chat {
                        thread,
                        turn,
                        command:
                            ChatAction::Queue {
                                prompt,
                                choice: Some(choice),
                                records,
                            },
                    },
            } = request
            else {
                panic!("unexpected command")
            };
            assert_eq!(ticket, "ticket");
            assert_eq!(turn, "current");
            assert_eq!(prompt, "Check changes");
            assert!(matches!(records.as_slice(), [Record {kind:ContextKind::Task, title, text}] if title == "Check sidebar" && text == "Verify filtering"));
            assert_eq!(choice.model, "test");
            assert_eq!(choice.effort.as_deref(), Some("high"));
            Reply::Accepted { thread }
        });
        assert!(matches!(response.join().unwrap()?,Reply::Accepted{thread} if thread=="work"));
        Ok(())
    })
}

/// Send more than a window of stroke samples without issuing
/// another watch. A busy peer can skip samples but must get the final tip.
fn stream_pair(host: Arc<Client>, phone: Arc<Client>) -> Result<()> {
    use castle_sync::{InkKind, LiveStroke, LiveView};
    let (updates, mut source) = tokio::sync::mpsc::unbounded_channel();
    let (pages, observed) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut started = false;
        host.subscribe_presence(&"b".repeat(32), |page| {
            let done = started && page.peers.is_empty();
            started |= !page.peers.is_empty();
            pages.send(page.peers).is_ok() && !done
        })
    });
    let next = || observed.recv_timeout(Duration::from_secs(3));
    assert!(next()?.is_empty());
    let writer = std::thread::spawn(move || {
        phone.publish_presence(&"b".repeat(32), async || source.recv().await)
    });
    let drawing = |x: i32| LiveView::Canvas {
        path: "a.canvas".into(),
        cursor: Some((f64::from(x), 2.)),
        ink: vec![Arc::new(LiveStroke {
            id: "stroke".into(),
            kind: InkKind::Pen,
            color: 0x55bbff,
            width: 2.,
            points: (0..200)
                .map(|i| (f64::from(i), 1.))
                .chain((1..=x).map(|i| (f64::from(i), 2.)))
                .collect(),
            nibs: vec![[95, 0]; 200 + x as usize],
        })],
    };
    for x in 1..=16 {
        updates.send(Some(drawing(x)))?;
    }
    let mut last = 0;
    while last < 16 {
        let peers = next()?;
        assert_eq!(peers.len(), 1);
        let LiveView::Canvas {
            cursor: Some((x, _)),
            ..
        } = peers[0].view
        else {
            anyhow::bail!("Missing drawing")
        };
        assert!(x > f64::from(last));
        last = x as i32;
        assert_eq!(peers[0].view, drawing(last));
    }
    drop(updates);
    writer.join().unwrap()?;
    assert!(next()?.is_empty());
    reader.join().unwrap()?;
    Ok(())
}

fn first_page(client: &Client, project: &str) -> Result<castle_sync::PresencePage> {
    let mut snapshot = None;
    client.subscribe_presence(project, |page| {
        snapshot = Some(page);
        false
    })?;
    snapshot.context("Missing presence page")
}

/// Exercise the same stream and owner wake loop that drive the two open apps.
/// These disposable clients never touch the user's Keychain.
fn live_pair(host: Arc<Client>, ipad: Arc<Client>) -> Result<()> {
    use castle_project::{CloudPoller, Library, Project, SyncUpdate};
    use castle_sync::{InkKind, LiveStroke, LiveView, NoteCaret};
    use std::{fs, sync::mpsc};

    let project = "a".repeat(32);
    let subscribe = |client: Arc<Client>| {
        let project = project.clone();
        let (send, receive) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            client.subscribe_presence(&project, |page| {
                let renamed = page.peers.iter().any(|peer| peer.label == "Sam");
                send.send(page).is_ok() && !renamed
            })
        });
        (reader, receive)
    };
    let publish = |client: Arc<Client>| {
        let project = project.clone();
        let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
        let writer = std::thread::spawn(move || {
            client.publish_presence(&project, async || receive.recv().await)
        });
        (writer, send)
    };
    let (reader, pages) = subscribe(host.clone());
    let next = || pages.recv_timeout(Duration::from_secs(3));
    assert!(next()?.peers.is_empty());
    let drawing = LiveView::Canvas {
        path: "test.canvas".into(),
        cursor: Some((30., 40.)),
        ink: vec![Arc::new(LiveStroke {
            id: "stroke".into(),
            kind: InkKind::Pen,
            width: 2.,
            color: 0x55bbff,
            points: vec![(10., 20.), (30., 40.)],
            nibs: Vec::new(),
        })],
    };
    let (writer, updates) = publish(ipad.clone());
    updates.send(Some(drawing.clone()))?;
    let preview = next()?;
    assert_eq!(preview.peers.len(), 1);
    assert_eq!(preview.peers[0].view, drawing);
    assert_eq!(preview.peers[0].label, "iPhone");
    let devices: Vec<DeviceInfo> = host.call(&Rpc::Devices)?;
    let phone = devices.iter().find(|d| d.label == "iPhone").unwrap();
    assert!(phone.online);
    assert_eq!(phone.peer_id(&project), preview.peers[0].id);
    ipad.call::<bool>(&Rpc::RenameDevice { name: "Sam".into() })?;
    updates.send(Some(drawing))?;
    let renamed = next()?;
    assert_ne!(renamed.version, preview.version);
    assert_eq!(renamed.peers[0].id, preview.peers[0].id);
    assert_eq!(renamed.peers[0].label, "Sam");
    assert_eq!(renamed.peers[0].device.as_deref(), Some("iPhone"));
    reader.join().unwrap()?;
    assert!(first_page(&ipad, &project)?.peers.is_empty());
    let note = LiveView::Note {
        id: "notes/mobile".into(),
        caret: Some(NoteCaret {
            block: 1,
            cell: None,
            offset: 2,
            upstream: false,
        }),
    };
    let (desktop_writer, notes) = publish(host.clone());
    notes.send(Some(note.clone()))?;
    let mut seen = None;
    ipad.subscribe_presence(&project, |page| {
        seen = page.peers.into_iter().next();
        seen.is_none()
    })?;
    assert_eq!(seen.context("Missing note")?.view, note);
    drop((updates, notes));
    writer.join().unwrap()?;
    desktop_writer.join().unwrap()?;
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
    origin.publish(&host, "Library")?;
    let code = host.start_pairing_for(Some(origin.project_id()?))?;
    let selected = ipad
        .pairing_project(code.id())?
        .context("Missing paired project")?;
    assert_eq!(selected, origin.project_id()?);
    Project::download(&ipad, &selected, &tablet)?;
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
        assert!(
            poller.deadline(library).is_none(),
            "transfer will signal completion"
        );
    }
    for _ in 0..2 {
        let device = events.recv_timeout(Duration::from_secs(3))?;
        pollers[device].tick(&mut libraries[device])?;
        assert!(pollers[device].error.is_none());
        let deadline = pollers[device].deadline(&libraries[device]).unwrap();
        assert!(deadline > std::time::Instant::now() + Duration::from_secs(25));
    }
    let first = serde_json::json!({"id":"stroke","kind":"pen","points":"10,20 30,40","color":"#55bbff","version":1,"width":2});
    let board = serde_json::json!({"nodes":[],"edges":[],"castleDrawings":[first]}).to_string();
    for (writer, path, source) in [
        (0, "canvas/fresh.canvas", r#"{"nodes":[],"edges":[]}"#),
        (1, "canvas/test.canvas", board.as_str()),
        (0, "notes/a.md", "Live\n"),
    ] {
        let reader = 1 - writer;
        let file = libraries[reader].root().join(path);
        let destination = libraries[writer].root().join(path);
        let creating = !destination.exists();
        fs::write(destination, source)?;
        let expected = if creating {
            libraries[writer].commit_created_file(path)?;
            SyncUpdate::Rebuilt
        } else {
            libraries[writer].commit_live_edit()?;
            SyncUpdate::ReplacedFile(path.into())
        };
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
            if device == reader && update == expected {
                break;
            }
        }
        assert_eq!(fs::read_to_string(file)?, source);
    }
    Ok(())
}

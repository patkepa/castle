//! One transient view per authenticated device and project. The hub lives
//! alongside the Iroh host, including the desktop app’s local stream.
use super::*;
use castle_sync::{LivePeer, LiveView, PresencePage, digest, presence_stream, valid_id};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    sync::Arc,
    time::Instant,
};
use tokio::sync::{Semaphore, broadcast};

const TTL: Duration = Duration::from_secs(10);

struct Device {
    account_device: String,
    id: String,
    label: String,
    kind: Option<String>,
    can_draw: bool,
}

async fn access(db: &Mutex<Connection>, credential: &str, project: &str) -> Result<Device> {
    ensure!(valid_id(project, 32), "Invalid project");
    let db = db.lock().await;
    let row = db.query(
        "SELECT d.id,COALESCE(n.name,d.label),m.role,d.label FROM device d LEFT JOIN device_name n ON n.device=d.id LEFT JOIN member m ON m.account=d.account AND m.project=? WHERE d.credential=?",
        turso::params![project, digest(credential.as_bytes())],
    ).await?.next().await?.context("Sign in required")?;
    let role = row
        .get::<Option<String>>(2)?
        .context("Project access denied")?;
    let id = row.get::<String>(0)?;
    let label = row.get::<String>(1)?;
    let kind = row.get::<String>(3)?;
    Ok(Device {
        id: castle_sync::project_peer_id(project, &id),
        account_device: id,
        kind: (label != kind
            && matches!(
                kind.as_str(),
                "iPhone" | "iPad" | "Mac" | "Computer" | "Host computer"
            ))
        .then_some(kind),
        label: label
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(48)
            .collect(),
        can_draw: role != "viewer",
    })
}

struct Entry {
    session: String,
    peer: LivePeer,
    expires: Instant,
}

#[derive(Default)]
struct Room {
    entries: BTreeMap<String, Entry>,
    version: u64,
}

#[derive(Default)]
struct State {
    rooms: BTreeMap<String, Room>,
    sequence: u64,
}

pub(super) struct Presence {
    state: RefCell<State>,
    // Keep long-lived streams out of the pool used by file transfers.
    streams: Arc<Semaphore>,
    access_version: Cell<u64>,
    // Device availability is account scoped. Project cursors are separately
    // authorized, and disappear when the user leaves that project.
    connected: RefCell<BTreeMap<String, Instant>>,
    // No frames in the queue. A lagging watcher just gets the latest snapshot.
    changed: broadcast::Sender<(String, String)>,
}

impl Default for Presence {
    fn default() -> Self {
        Self {
            state: RefCell::default(),
            streams: Arc::new(Semaphore::new(2 * PresencePage::MAX_PEERS)),
            access_version: Cell::new(0),
            connected: RefCell::default(),
            changed: broadcast::channel(128).0,
        }
    }
}

impl Presence {
    pub fn seen(&self, device: String) {
        let now = Instant::now();
        let mut connected = self.connected.borrow_mut();
        connected.retain(|_, expires| *expires > now);
        connected.insert(device, now + Duration::from_secs(15));
    }

    pub fn online(&self, device: &str) -> bool {
        self.connected
            .borrow()
            .get(device)
            .is_some_and(|expires| *expires > Instant::now())
    }

    pub fn device_changed(&self) {
        self.access_version.set(self.access_version.get() + 1);
    }

    pub fn membership_changed(&self, project: String) {
        self.device_changed();
        // Recheck viewers and writers on the next heartbeat.
        self.state.borrow_mut().rooms.remove(&project);
        let _ = self.changed.send((project, String::new()));
    }

    pub fn revoke(&self, device: &str) {
        self.device_changed();
        self.connected.borrow_mut().remove(device);
        let State { rooms, sequence } = &mut *self.state.borrow_mut();
        for (project, room) in rooms {
            if room
                .entries
                .remove(&castle_sync::project_peer_id(project, device))
                .is_some()
            {
                *sequence += 1;
                room.version = *sequence;
            }
        }
        // A sleeping reader may have no published view. Wake it to
        // recheck authorization before returning any more data.
        let _ = self.changed.send(Default::default());
    }

    fn expire(&self, now: Instant) {
        let State { rooms, sequence } = &mut *self.state.borrow_mut();
        rooms.retain(|project, room| {
            let count = room.entries.len();
            room.entries.retain(|_, entry| entry.expires > now);
            if count != room.entries.len() {
                *sequence += 1;
                room.version = *sequence;
                let _ = self.changed.send((project.clone(), String::new()));
            }
            !room.entries.is_empty()
        });
    }

    pub async fn present(
        &self,
        db: &Mutex<Connection>,
        credential: &str,
        project: String,
        session: String,
        view: Option<LiveView>,
    ) -> Result<Value> {
        ensure!(valid_id(&session, 32), "Invalid presence session");
        let device = access(db, credential, &project).await?;
        self.update(&device, &project, &session, view)?;
        Ok(json!(true))
    }

    fn update(
        &self,
        device: &Device,
        project: &str,
        session: &str,
        view: Option<LiveView>,
    ) -> Result<()> {
        let now = Instant::now();
        self.expire(now);
        let State { rooms, sequence } = &mut *self.state.borrow_mut();
        if let Some(mut view) = view {
            ensure!(view.valid(), "Invalid presence");
            if let LiveView::Canvas { ink, .. } = &mut view
                && !device.can_draw
            {
                ink.clear();
            }
            ensure!(
                rooms.len() < 128 || rooms.contains_key(project),
                "Presence busy"
            );
            let room = rooms.entry(project.to_owned()).or_default();
            if let Some(entry) = room.entries.get_mut(&device.id) {
                if entry.peer.view == view && entry.peer.label == device.label {
                    session.clone_into(&mut entry.session);
                    entry.expires = now + TTL;
                    return Ok(());
                }
            } else {
                ensure!(
                    room.entries.len() < PresencePage::MAX_PEERS,
                    "Presence busy"
                );
            }
            room.entries.insert(
                device.id.clone(),
                Entry {
                    session: session.to_owned(),
                    expires: now + TTL,
                    peer: LivePeer {
                        id: device.id.clone(),
                        label: device.label.clone(),
                        device: device.kind.clone(),
                        view,
                    },
                },
            );
        } else {
            // A late close from a previous project window must not evict a new one.
            let Some(room) = rooms.get_mut(project) else {
                return Ok(());
            };
            if room
                .entries
                .get(&device.id)
                .is_none_or(|entry| entry.session != session)
            {
                return Ok(());
            }
            room.entries.remove(&device.id);
        }
        *sequence += 1;
        rooms.get_mut(project).unwrap().version = *sequence;
        let _ = self.changed.send((project.to_owned(), device.id.clone()));
        Ok(())
    }

    fn version(&self, project: &str) -> u64 {
        self.state
            .borrow()
            .rooms
            .get(project)
            .map_or(0, |room| room.version)
    }

    pub async fn watch(
        &self,
        db: &Mutex<Connection>,
        credential: &str,
        project: String,
        after: Option<u64>,
    ) -> Result<Value> {
        let mut events = self.changed.subscribe();
        let mut reader = access(db, credential, &project).await?;
        self.expire(Instant::now());
        if after == Some(self.version(&project)) {
            wait_for_peer(&mut events, &project, &reader.id).await;
            reader = access(db, credential, &project).await?;
            self.expire(Instant::now());
        }
        Ok(serde_json::to_value(self.page(&project, &reader))?)
    }

    fn page(&self, project: &str, reader: &Device) -> PresencePage {
        let peers = self
            .state
            .borrow()
            .rooms
            .get(project)
            .into_iter()
            .flat_map(|room| room.entries.values())
            .filter(|entry| entry.peer.id != reader.id)
            .map(|entry| entry.peer.clone())
            .collect();
        PresencePage {
            version: self.version(project),
            peers,
        }
    }
}

async fn wait_for_peer(
    events: &mut broadcast::Receiver<(String, String)>,
    project: &str,
    reader: &str,
) {
    let _ = tokio::time::timeout(Duration::from_secs(5), async {
        while let Ok((room, sender)) = events.recv().await {
            if room.is_empty() || room == project && sender != reader {
                break;
            }
        }
    })
    .await;
}

/// Check access before switching protocols. Reuse that decision only until
/// the host changes a membership, revokes a device or changes a display name.
pub(super) async fn upgrade(
    db: Rc<Mutex<Connection>>,
    hub: Rc<Presence>,
    credential: String,
    request: castle_sync::Request,
    (protocol, upgrade): (presence_stream::Protocol, hyper::upgrade::OnUpgrade),
) -> Result<Response<HttpBody>> {
    use castle_sync::Request as Rpc;
    let (project, session) = match request {
        Rpc::Present {
            project,
            session,
            view: None,
        } if valid_id(&session, 32) => (project, Some(session)),
        Rpc::WatchPresence {
            project,
            after: None,
        } => (project, None),
        _ => anyhow::bail!("Invalid presence handshake"),
    };
    let mut device = access(&db, &credential, &project).await?;
    let mut version = hub.access_version.get();
    let permit = hub
        .streams
        .clone()
        .try_acquire_owned()
        .context("Presence busy")?;
    tokio::task::spawn_local(async move {
        let _permit = permit;
        let Ok(stream) = upgrade.await else { return };
        let stream = TokioIo::new(stream);
        let mut refresh = async |device: &mut Device| -> Result<()> {
            if version != hub.access_version.get() {
                *device = access(&db, &credential, &project).await?;
                version = hub.access_version.get();
            }
            Ok(())
        };
        if let Some(session) = session {
            let _ = protocol
                .receive_views(stream, async |view| {
                    refresh(&mut device).await?;
                    hub.update(&device, &project, &session, view)?;
                    hub.seen(device.account_device.clone());
                    Ok(true)
                })
                .await;
            // Withdraw on close without removing a replacement connection.
            let _ = hub.update(&device, &project, &session, None);
        } else {
            let mut events = None;
            let _ = protocol
                .send_pages(stream, async || {
                    if let Some(events) = &mut events {
                        wait_for_peer(events, &project, &device.id).await;
                    }
                    refresh(&mut device).await?;
                    hub.expire(Instant::now());
                    // Every change while waiting for credit is in this snapshot.
                    events = Some(hub.changed.subscribe());
                    Ok(Some(hub.page(&project, &device)))
                })
                .await;
        }
    });
    Ok(Response::builder()
        .status(StatusCode::SWITCHING_PROTOCOLS)
        .header("connection", "upgrade")
        .header("upgrade", protocol.name())
        .body(full(Bytes::new()))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use castle_sync::Request;

    #[test]
    fn availability_expires_without_a_project_and_revocation_clears_it_immediately() {
        let hub = Presence::default();
        hub.seen("phone".into());
        assert!(hub.online("phone"));
        hub.connected
            .borrow_mut()
            .insert("phone".into(), Instant::now());
        assert!(!hub.online("phone"));
        hub.seen("phone".into());
        hub.revoke("phone");
        assert!(!hub.online("phone"));
    }

    #[tokio::test]
    async fn private_presence_expires_and_late_departures_do_not_remove_a_new_session() -> Result<()>
    {
        let storage = Builder::new_local(":memory:").build().await?;
        let mut connection = storage.connect()?;
        store::init(&connection).await?;
        let mut tokens = Vec::new();
        for user in ["writer", "writer", "stranger"] {
            tokens.push(store::enroll_local(&connection, user, user).await?.0);
        }
        let project = "b".repeat(32);
        let other = "c".repeat(32);
        for id in [&project, &other] {
            store::handle(
                &mut connection,
                &tokens[0],
                Request::Create {
                    project: id.clone(),
                    name: "Private".into(),
                },
            )
            .await?;
        }
        let db = Mutex::new(connection);
        let hub = Presence::default();
        let show = |user: usize, session: &str, view| {
            hub.present(
                &db,
                &tokens[user],
                project.clone(),
                session.repeat(32),
                view,
            )
        };
        let peers = |user: usize, project: String| hub.watch(&db, &tokens[user], project, None);
        assert!(show(2, "c", Some(LiveView::Calendar)).await.is_err());
        assert!(peers(2, project.clone()).await.is_err());
        show(0, "a", Some(LiveView::Library)).await?;
        show(0, "b", Some(LiveView::Tasks)).await?;
        show(0, "a", None).await?;
        assert_eq!(
            peers(1, project.clone()).await?["peers"][0]["view"]["kind"],
            "tasks"
        );
        assert_eq!(peers(0, project.clone()).await?["peers"], json!([]));
        assert_eq!(peers(1, other).await?["peers"], json!([]));
        hub.expire(Instant::now() + TTL);
        assert_eq!(peers(1, project.clone()).await?["peers"], json!([]));
        show(0, "b", Some(LiveView::Tasks)).await?;
        show(0, "b", None).await?;
        assert_eq!(peers(1, project.clone()).await?["peers"], json!([]));

        let invite = store::handle(
            &mut *db.lock().await,
            &tokens[0],
            Request::Invite {
                project: project.clone(),
                role: "viewer".into(),
            },
        )
        .await?;
        store::handle(
            &mut *db.lock().await,
            &tokens[2],
            Request::Accept {
                ticket: invite.as_str().unwrap().into(),
            },
        )
        .await?;
        let canvas = |ink| LiveView::Canvas {
            path: "test.canvas".into(),
            cursor: Some((4., 7.)),
            ink,
        };
        let preview = |id: &str| {
            serde_json::from_value(json!({
                "version":1,"id":id,"kind":"pen","width":2,"color":"#55bbff","points":"4,7"
            }))
            .unwrap()
        };
        show(2, "c", Some(canvas(vec![preview("preview")]))).await?;
        assert_eq!(
            peers(0, project.clone()).await?["peers"][0]["view"],
            serde_json::to_value(canvas(Vec::new()))?
        );
        assert!(
            show(0, "b", Some(canvas(vec![preview(&"x".repeat(32768))])))
                .await
                .is_err()
        );
        Ok(())
    }
}

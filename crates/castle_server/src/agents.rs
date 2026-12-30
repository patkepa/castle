//! Requests from the host owner's paired devices are routed to the Mac window.
//! Only a watch can start a session. The sync worker never touches a checkout.
use super::*;
use castle_sync::agents::{Access, Reply, Request};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex as StateLock},
};
use tokio::sync::{mpsc, oneshot, watch};

#[derive(Clone, Debug, Default)]
pub(super) struct Agents(Arc<StateLock<Registry>>);

type Limits = HashMap<String, Option<Access>>;
const LIMITS: &str = "agent-access.json";

#[derive(Default, Debug)]
struct Registry {
    grants: HashMap<String, Arc<Grant>>,
    listener: Option<mpsc::Sender<AgentSession>>,
    // Missing file means default access. Unreadable limits disable Agents only.
    limits: Option<Limits>,
}

/// Delivered to the desktop window on a paired device's first watch.
pub struct AgentSession {
    pub device: String,
    pub access: Access,
    pub calls: mpsc::Receiver<AgentCall>,
    pub lease: AgentLease,
}

#[derive(Debug)]
struct Grant {
    calls: mpsc::Sender<AgentCall>,
    revision: watch::Sender<u64>,
    revoked: watch::Sender<bool>,
}

pub struct AgentCall {
    request: Request,
    reply: oneshot::Sender<Reply>,
    revoked: watch::Receiver<bool>,
    revision: u64,
}

/// A follow-up can outlive the request that queued it. Never authorize it
/// with a later grant, even one issued to the same device.
pub struct AgentLease(watch::Receiver<bool>);

impl AgentLease {
    pub fn active(&self) -> bool {
        !*self.0.borrow() && self.0.has_changed().is_ok()
    }
}

impl AgentCall {
    pub fn request(&self) -> &Request {
        &self.request
    }

    /// A queued command must not run after a timeout, stop or revocation.
    pub fn respond(self, handle: impl FnOnce(Request, u64) -> Reply) {
        if !self.reply.is_closed() && !*self.revoked.borrow() {
            let _ = self.reply.send(handle(self.request, self.revision));
        }
    }
}

impl Registry {
    fn access(&self, device: &str) -> Option<Access> {
        self.limits
            .as_ref()?
            .get(device)
            .copied()
            .unwrap_or(Some(Access::Approve))
    }

    fn revoke(&mut self, device: &str) {
        if let Some(grant) = self.grants.remove(device) {
            grant.revoked.send_replace(true);
        }
    }

    fn open(&mut self, device: String, access: Access) -> AgentSession {
        let (calls, inbox) = mpsc::channel(4);
        let (revoked, lease) = watch::channel(false);
        let grant = Arc::new(Grant {
            calls,
            // An old watch cursor must not match after access is replaced.
            revision: watch::channel(getrandom::u64().unwrap_or_default()).0,
            revoked,
        });
        self.revoke(&device);
        self.grants.insert(device.clone(), grant);
        AgentSession {
            device,
            access,
            calls: inbox,
            lease: AgentLease(lease),
        }
    }

    fn resolve(&mut self, device: &str, request: &Request) -> Option<Arc<Grant>> {
        let access = self.access(device)?;
        if let Some(grant) = self.grants.get(device)
            && !grant.calls.is_closed()
        {
            return Some(grant.clone());
        }
        if !matches!(request, Request::Watch { .. }) {
            return None;
        }
        let listener = self.listener.as_ref()?.clone();
        let slot = listener.try_reserve().ok()?;
        slot.send(self.open(device.to_owned(), access));
        self.grants.get(device).cloned()
    }
}

impl DesktopHost {
    /// Keep the window's listener across host stops. Each restart and each
    /// access change still requires a fresh session and fresh action tickets.
    pub fn listen_for_agents(&self) -> mpsc::Receiver<AgentSession> {
        let (listener, incoming) = mpsc::channel(16);
        self.agents.0.lock().unwrap().listener = Some(listener);
        incoming
    }

    pub fn agent_access(&self, device: &str) -> Option<Access> {
        self.agents.0.lock().unwrap().access(device)
    }

    /// The local Mac can restrict a device without revoking library sync.
    pub fn set_agent_access(&self, device: &str, access: Option<Access>) -> Result<()> {
        let mut registry = self.agents.0.lock().unwrap();
        let mut limits = registry
            .limits
            .clone()
            .context("Could not read agent access settings")?;
        if access == Some(Access::Approve) {
            limits.remove(device);
        } else {
            limits.insert(device.to_owned(), access);
        }
        let mut tmp = tempfile::NamedTempFile::new_in(&self.directory)?;
        serde_json::to_writer(&mut tmp, &limits)?;
        tmp.as_file().sync_all()?;
        tmp.persist(self.directory.join(LIMITS))?;
        registry.limits = Some(limits);
        registry.revoke(device);
        Ok(())
    }

    pub fn share_agents(&self, device: String) -> mpsc::Receiver<AgentCall> {
        self.share_agents_with_lease(device).0
    }

    pub fn share_agents_with_lease(
        &self,
        device: String,
    ) -> (mpsc::Receiver<AgentCall>, AgentLease) {
        let session = self.agents.0.lock().unwrap().open(device, Access::Approve);
        (session.calls, session.lease)
    }

    pub fn unshare_agents(&self, device: &str) {
        self.agents.revoke(device);
    }

    pub fn agents_changed(&self) {
        for grant in self.agents.0.lock().unwrap().grants.values() {
            grant.revision.send_modify(|n| *n = n.wrapping_add(1));
        }
    }
}

impl Agents {
    pub(super) fn load_limits(&self, root: &Path) {
        let limits = match std::fs::read(root.join(LIMITS)) {
            Ok(bytes) => serde_json::from_slice(&bytes).ok(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Limits::new()),
            Err(_) => None,
        };
        self.0.lock().unwrap().limits = limits;
    }

    pub(super) fn clear(&self) {
        let mut registry = self.0.lock().unwrap();
        registry.limits = None;
        for (_, grant) in registry.grants.drain() {
            grant.revoked.send_replace(true);
        }
    }

    pub(super) fn revoke(&self, device: &str) {
        self.0.lock().unwrap().revoke(device);
    }

    pub(super) async fn handle(
        &self,
        db: &Mutex<Connection>,
        credential: &str,
        request: Request,
    ) -> Result<serde_json::Value> {
        // Resolve the session while holding the same database lock as
        // revocation. A removed device can never recreate its own grant.
        let (device, grant) = {
            let db = db.lock().await;
            let Some(device) = store::paired_owner(&db, credential).await? else {
                return Ok(json!(Reply::NoAccess));
            };
            let Some(grant) = self.0.lock().unwrap().resolve(&device, &request) else {
                return Ok(json!(Reply::NoAccess));
            };
            (device, grant)
        };
        let mut revoked = grant.revoked.subscribe();
        let reply = tokio::select! {
            biased;
            _ = revoked.wait_for(|removed| *removed) => Reply::NoAccess,
            reply = grant.call(request) => reply,
        };
        ensure!(
            store::device_id(&*db.lock().await, credential).await? == Some(device),
            "Sign in required"
        );
        if *revoked.borrow() {
            return Ok(json!(Reply::NoAccess));
        }
        Ok(serde_json::to_value(reply)?)
    }
}

impl Grant {
    async fn call(&self, request: Request) -> Reply {
        let mut updates = self.revision.subscribe();
        if let Request::Watch {
            after: Some(after), ..
        } = &request
            && *after == *updates.borrow_and_update()
            && tokio::time::timeout(Duration::from_secs(5), updates.changed())
                .await
                .is_err()
        {
            return Reply::Unchanged;
        }
        let (reply, result) = oneshot::channel();
        let call = AgentCall {
            request,
            reply,
            revoked: self.revoked.subscribe(),
            revision: *updates.borrow(),
        };
        if self.calls.try_send(call).is_err() {
            return Reply::Unavailable;
        }
        match tokio::time::timeout(Duration::from_secs(4), result).await {
            Ok(Ok(reply)) => reply,
            _ => Reply::Unavailable,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_a_paired_owner_watch_can_open_an_agent_session() -> Result<()> {
        let storage = Builder::new_local(":memory:").build().await?;
        let db = storage.connect()?;
        store::init(&db).await?;
        let (guest, _) = store::enroll_local(&db, "guest", "iPhone").await?;
        let (owner, device) = store::enroll_local(&db, desktop::OWNER, "iPhone").await?;
        let db = Mutex::new(db);
        let root = tempfile::tempdir()?;
        let host = DesktopHost::new(root.path().to_owned());
        host.agents.load_limits(root.path());
        let mut incoming = host.listen_for_agents();
        let watch = Request::Watch {
            thread: None,
            after: None,
            changes: false,
        };
        assert!(
            host.agents
                .handle(&db, "unknown", watch.clone())
                .await
                .is_err()
        );
        let denied = json!(Reply::NoAccess);
        assert_eq!(
            host.agents.handle(&db, &guest, watch.clone()).await?,
            denied
        );
        let stale = Request::Act {
            ticket: "old".into(),
            action: castle_sync::agents::Action::Stop {
                thread: "thread".into(),
                turn: "old".into(),
            },
        };
        assert_eq!(host.agents.handle(&db, &owner, stale).await?, denied);
        assert!(incoming.try_recv().is_err());
        // A corrupt local preference must never silently restore full access.
        std::fs::write(root.path().join(LIMITS), "corrupt")?;
        host.agents.load_limits(root.path());
        assert_eq!(host.agents.handle(&db, &owner, watch).await?, denied);
        assert!(
            host.set_agent_access(&device, Some(Access::Approve))
                .is_err()
        );
        assert!(incoming.try_recv().is_err());
        Ok(())
    }

    #[test]
    fn replacing_or_revoking_a_device_permanently_invalidates_its_queue_lease() {
        let host = DesktopHost::new(std::path::PathBuf::new());
        let (_calls, first) = host.share_agents_with_lease("phone".into());
        let (_other, tablet) = host.share_agents_with_lease("tablet".into());
        assert!(first.active());
        let (_new, second) = host.share_agents_with_lease("phone".into());
        assert!(!first.active() && second.active());
        host.unshare_agents("phone");
        assert!(!second.active() && tablet.active());
        host.agents.clear();
        assert!(!tablet.active());
    }
}

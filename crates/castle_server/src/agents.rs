//! Only a desktop window can register a handler, and only for an explicitly
//! selected device. The sync worker never touches a checkout or starts a CLI.
use super::*;
use castle_sync::agents::{Reply, Request};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex as Registry},
};
use tokio::sync::{mpsc, oneshot, watch};

#[derive(Clone, Debug, Default)]
pub(super) struct Agents(Arc<Registry<HashMap<String, Arc<Grant>>>>);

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

impl DesktopHost {
    pub fn share_agents(&self, device: String) -> mpsc::Receiver<AgentCall> {
        self.share_agents_with_lease(device).0
    }

    pub fn share_agents_with_lease(
        &self,
        device: String,
    ) -> (mpsc::Receiver<AgentCall>, AgentLease) {
        let (calls, inbox) = mpsc::channel(4);
        let (revoked, lease) = watch::channel(false);
        let grant = Arc::new(Grant {
            calls,
            // An old watch cursor must not match after access is replaced.
            revision: watch::channel(getrandom::u64().unwrap_or_default()).0,
            revoked,
        });
        if let Some(old) = self.agents.0.lock().unwrap().insert(device, grant) {
            old.revoked.send_replace(true);
        }
        (inbox, AgentLease(lease))
    }

    pub fn unshare_agents(&self, device: &str) {
        self.agents.revoke(device);
    }

    pub fn agents_changed(&self) {
        for grant in self.agents.0.lock().unwrap().values() {
            grant.revision.send_modify(|n| *n = n.wrapping_add(1));
        }
    }
}

impl Agents {
    pub(super) fn clear(&self) {
        for (_, grant) in self.0.lock().unwrap().drain() {
            grant.revoked.send_replace(true);
        }
    }

    pub(super) fn revoke(&self, device: &str) {
        if let Some(grant) = self.0.lock().unwrap().remove(device) {
            grant.revoked.send_replace(true);
        }
    }

    pub(super) async fn handle(
        &self,
        db: &Mutex<Connection>,
        credential: &str,
        request: Request,
    ) -> Result<serde_json::Value> {
        let device = store::device_id(&*db.lock().await, credential)
            .await?
            .context("Sign in required")?;
        let Some(grant) = self.0.lock().unwrap().get(&device).cloned() else {
            return Ok(json!(Reply::NoAccess));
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

//! App-owned Iroh server. A single worker owns the database and dies with
//! the desktop process. Only the local control channel can enroll the host.
use super::*;
use castle_sync::{Client, Request as Rpc};
use std::{
    fs::{self, File},
    path::Path,
    sync::{Arc, Mutex as StateLock, mpsc as blocking},
    thread,
};
use tokio::sync::mpsc;

pub(super) const OWNER: &str = "owner";

#[derive(Clone, Debug)]
pub struct DesktopHost {
    pub(super) agents: agents::Agents,
    pub(super) directory: PathBuf,
    state: Arc<StateLock<State>>,
}

#[derive(Default, Debug)]
struct State {
    worker: Option<Worker>,
    error: Option<String>,
}

#[derive(Debug)]
struct Worker {
    address: String,
    control: mpsc::Sender<Command>,
    thread: thread::JoinHandle<Result<()>>,
}

#[derive(Debug)]
enum Command {
    Enroll(blocking::Sender<Result<Client>>),
    Stop,
}

#[derive(Debug)]
pub enum HostStatus {
    Stopped,
    Busy,
    Running(String),
    Failed(String),
}

impl DesktopHost {
    pub fn new(directory: PathBuf) -> Self {
        Self {
            agents: Default::default(),
            directory,
            state: Default::default(),
        }
    }

    /// Called before opening the first project. A stopped local server should
    /// return offline immediately instead of sending discovery traffic.
    pub fn reserve_local_route(&self) {
        if let Ok(address) = fs::read_to_string(self.directory.join("address"))
            && let Some(id) = address.strip_prefix("iroh://")
            && castle_sync::valid_id(id, 64)
            && let Ok(id) = id.parse()
        {
            let (closed, _) = mpsc::channel(1);
            let _ = Client::register_host(id, closed);
        }
    }

    pub fn status(&self) -> HostStatus {
        let Ok(state) = self.state.try_lock() else {
            return HostStatus::Busy;
        };
        if let Some(worker) = &state.worker {
            if worker.thread.is_finished() {
                return HostStatus::Failed(
                    "Hosting stopped unexpectedly. Try starting it again.".into(),
                );
            }
            return HostStatus::Running(worker.address.clone());
        }
        state
            .error
            .clone()
            .map_or(HostStatus::Stopped, HostStatus::Failed)
    }

    /// The launch preference is private to this host. Never enroll a new
    /// device automatically, even when the previous sign-in was revoked.
    pub fn resume(&self) {
        let mut state = self.state.lock().unwrap();
        if self.directory.join("enabled").is_file()
            && state.worker.is_none()
            && let Err(error) = self.start(&mut state, true)
        {
            state.error = Some(format!("{error:#}"));
        }
    }

    /// Called only on an explicit hosting action, from a background worker.
    pub fn connect(&self) -> Result<Client> {
        self.connect_with(Client::existing, Client::save_device)
    }

    fn connect_with(
        &self,
        lookup: impl FnOnce(&str) -> Result<Option<Client>>,
        save: impl FnOnce(&Client) -> Result<()>,
    ) -> Result<Client> {
        let mut state = self.state.lock().unwrap();
        let was_running = state
            .worker
            .as_ref()
            .is_some_and(|w| !w.thread.is_finished());
        if !was_running {
            self.start(&mut state, false)?;
        }
        let worker = state.worker.as_ref().unwrap();
        let result = (|| {
            let client = match lookup(&worker.address)? {
                Some(client) => client,
                None => {
                    let client = worker.enroll()?;
                    if let Err(e) = save(&client) {
                        // Never leave a new usable device behind on keyring failure.
                        if let Ok(devices) =
                            client.call::<Vec<castle_sync::DeviceInfo>>(&Rpc::Devices)
                            && let Some(me) = devices.into_iter().find(|d| d.current)
                        {
                            let _ = client.call::<bool>(&Rpc::Revoke { device: me.id });
                        }
                        return Err(e.context("Could not save this computer's sign-in"));
                    }
                    client
                }
            };
            let address = self.directory.join("address");
            if !address.try_exists()? {
                fs::write(address, &worker.address)?;
            }
            let marker = self.directory.join("enabled");
            if !marker.try_exists()? {
                File::create_new(marker)?.sync_all()?;
            }
            Ok(client)
        })();
        if result.is_err() && !was_running {
            state.shutdown()?;
        }
        result
    }

    /// Avoid dialing our own offline ID when the user has stopped hosting.
    pub fn owns(&self, address: &str) -> bool {
        address.starts_with("iroh://")
            && fs::read_to_string(self.directory.join("address")).is_ok_and(|s| s == address)
    }

    /// Closing the application preserves the user's startup preference.
    pub fn shutdown(&self) -> Result<()> {
        self.agents.clear();
        self.state.lock().unwrap().shutdown()
    }

    pub fn stop(&self) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        // Another instance may own the server if our startup failed.
        let _lock = if state.worker.as_ref().is_none_or(|w| w.thread.is_finished()) {
            Some(prepare(&self.directory)?)
        } else {
            None
        };
        let marker = self.directory.join("enabled");
        let removed = match fs::remove_file(marker) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        };
        self.agents.clear();
        state.shutdown()?;
        removed.context("Hosting stopped, but could not disable launch at startup")
    }

    fn start(&self, state: &mut State, resume: bool) -> Result<()> {
        if let Some(worker) = state.worker.take() {
            let _ = join(worker.thread);
        }
        self.agents.clear();
        let agents = self.agents.clone();
        let root = self.directory.clone();
        let (ready, wait) = blocking::channel();
        let (control, commands) = mpsc::channel(4);
        let thread = thread::Builder::new()
            .name("castle-host".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                rt.block_on(
                    tokio::task::LocalSet::new()
                        .run_until(run(&root, resume, ready, commands, agents)),
                )
            })?;
        let address = match wait.recv_timeout(Duration::from_secs(20)) {
            Ok(address) => address,
            Err(blocking::RecvTimeoutError::Disconnected) => {
                join(thread)?;
                anyhow::bail!("Castle Server stopped during launch");
            }
            Err(blocking::RecvTimeoutError::Timeout) => {
                anyhow::bail!("Castle Server did not start in time")
            }
        };
        state.worker = Some(Worker {
            address,
            control,
            thread,
        });
        state.error = None;
        Ok(())
    }
}

impl State {
    fn shutdown(&mut self) -> Result<()> {
        self.error = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.control.try_send(Command::Stop);
            drop(worker.control);
            join(worker.thread)?;
        }
        Ok(())
    }
}

fn join(thread: thread::JoinHandle<Result<()>>) -> Result<()> {
    thread
        .join()
        .map_err(|_| anyhow::anyhow!("Castle Server stopped unexpectedly"))?
}

impl Worker {
    fn enroll(&self) -> Result<Client> {
        let (reply, result) = blocking::channel();
        self.control
            .try_send(Command::Enroll(reply))
            .context("Server busy")?;
        result
            .recv_timeout(Duration::from_secs(10))
            .context("Local sign-in failed")?
    }
}

fn prepare(root: &Path) -> Result<File> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(root)?;
    let meta = fs::symlink_metadata(root)?;
    ensure!(meta.is_dir(), "Expected a private Castle Server folder");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            meta.permissions().mode() & 0o077 == 0,
            "Castle Server folder must be private"
        );
    }
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("host.lock"))?;
    file.try_lock()
        .context("Another Castle instance is hosting this workspace")?;
    Ok(file)
}

async fn enroll(db: &mut Connection, address: &str) -> Result<Client> {
    let label = if cfg!(target_os = "macos") {
        "Mac"
    } else {
        "Host computer"
    };
    let (secret, _) = store::enroll_local(db, OWNER, label).await?;
    Client::new(address, secret)
}

async fn run(
    root: &Path,
    resume: bool,
    ready: blocking::Sender<String>,
    mut commands: mpsc::Receiver<Command>,
    agents: agents::Agents,
) -> Result<()> {
    let _lock = prepare(root)?;
    let path = root.join("workspace.db");
    let key = root.join("workspace.db.iroh-key");
    let saved = root.join("address");
    let existing = resume || saved.try_exists()? || root.join("enabled").try_exists()?;
    ensure!(
        !existing || path.is_file(),
        "Missing hosted database. Restore it from backup."
    );
    ensure!(
        !path.try_exists()? || key.is_file(),
        "Missing server identity. Restore workspace.db.iroh-key from backup."
    );
    if saved.try_exists()? {
        let address = fs::read_to_string(saved)?;
        ensure!(
            format!("iroh://{}", peer::identity(&path)?.public()) == address,
            "The hosted server identity changed. Restore the matching key from backup."
        );
    }
    #[cfg(not(test))]
    let endpoint = peer::bind(&path, None).await?;
    #[cfg(test)]
    let endpoint = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0")?
        .relay_mode(iroh::RelayMode::Disabled)
        .secret_key(peer::identity(&path)?)
        .alpns(vec![castle_sync::IROH_ALPN.to_vec()])
        .bind()
        .await?;
    let address = format!("iroh://{}", endpoint.id());
    let database = Builder::new_local(path.to_str().context("Invalid server path")?)
        .build()
        .await?;
    let db = database.connect()?;
    store::init(&db).await?;
    agents.load_limits(root);
    let db = Rc::new(Mutex::new(db));
    let changes = Changes {
        agents: Some(agents),
        ..Changes::default()
    };
    let (local, mut requests) = mpsc::channel(32);
    Client::register_host(endpoint.id(), local)?;
    let remote = peer::serve(endpoint.clone(), db.clone(), changes.clone());
    tokio::pin!(remote);
    ready.send(address.clone()).context("Hosting cancelled")?;
    drop(ready);
    loop {
        tokio::select! {
            _ = &mut remote => anyhow::bail!("Iroh listener closed"),
            command = commands.recv() => match command {
                Some(Command::Enroll(reply)) => {
                    let _ = reply.send(enroll(&mut *db.lock().await, &address).await);
                }
                Some(Command::Stop) | None => break,
            },
            Some(stream) = requests.recv() => {
                tokio::task::spawn_local(peer::serve_stream(stream,db.clone(),changes.clone()));
            }
        }
    }
    drop(requests);
    endpoint.close().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use castle_sync::{DeviceInfo, PairingStatus};

    #[test]
    fn one_click_host_serves_pairing_and_preserves_devices_and_projects_on_restart() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("server");
        let host = DesktopHost::new(root.clone());
        host.resume();
        assert!(!root.exists());
        // Inject a disposable keyring. Never touch the operator's real credentials.
        let error = host
            .connect_with(|_| Ok(None), |_| anyhow::bail!("locked"))
            .err()
            .unwrap();
        assert!(format!("{error:#}").contains("locked"));
        assert!(!root.join("enabled").exists());
        assert!(matches!(host.status(), HostStatus::Stopped));
        let client = host.connect_with(|_| Ok(None), |_| Ok(()))?;
        let address = client.endpoint().to_owned();
        assert!(root.join("enabled").is_file() && host.owns(&address));
        assert!(matches!(host.status(),HostStatus::Running(id) if id == address));
        assert_eq!(client.call::<Vec<DeviceInfo>>(&Rpc::Devices)?.len(), 1);
        let other = DesktopHost::new(root.clone());
        other.resume();
        assert!(matches!(other.status(), HostStatus::Failed(_)));
        assert!(other.stop().is_err());
        assert!(root.join("enabled").is_file());
        client.call::<bool>(&Rpc::Create {
            project: "1".repeat(32),
            name: "Journal".into(),
        })?;
        let link = client.start_pairing()?;
        assert_eq!(link.endpoint(), address);
        let phone = Client::new(link.endpoint(), "a".repeat(64))?;
        let claim = Rpc::PairDevice {
            id: link.id().into(),
            device: "iPad".into(),
        };
        let PairingStatus::Confirm { code, .. } = phone.call(&claim)? else {
            anyhow::bail!("No code")
        };
        client.call::<bool>(&Rpc::ApprovePairing {
            id: link.id().into(),
            code,
        })?;
        assert_eq!(phone.projects()?[0].name, "Journal");

        let watch = Rpc::AgentsV1 {
            request: castle_sync::agents::Request::Watch {
                changes: false,
                thread: None,
                after: None,
            },
        };
        use castle_sync::agents::{Access, Reply};
        let mut incoming = host.listen_for_agents();
        let device = phone
            .call::<Vec<DeviceInfo>>(&Rpc::Devices)?
            .into_iter()
            .find(|d| d.current)
            .unwrap()
            .id;
        assert!(matches!(client.call::<Reply>(&watch)?, Reply::NoAccess));
        assert!(incoming.try_recv().is_err());
        let mut session = thread::scope(|scope| -> Result<_> {
            let call = scope.spawn(|| phone.call::<Reply>(&watch));
            let mut session = incoming.blocking_recv().context("missing session")?;
            assert_eq!(session.device, device);
            assert_eq!(session.access, Access::Approve);
            let request = session.calls.blocking_recv().context("missing request")?;
            // The desktop has not answered yet. Ordinary sync must still work.
            assert_eq!(phone.projects()?[0].name, "Journal");
            request.respond(|req, _| {
                assert!(matches!(req, castle_sync::agents::Request::Watch { .. }));
                Reply::Unchanged
            });
            assert!(matches!(call.join().unwrap()?, Reply::Unchanged));
            Ok(session)
        })?;
        thread::scope(|scope| -> Result<()> {
            let call = scope.spawn(|| phone.call::<Reply>(&watch));
            let queued = session.calls.blocking_recv().context("missing request")?;
            host.set_agent_access(&device, None)?;
            assert!(!session.lease.active());
            queued.respond(|_, _| panic!("revoked call reached the Mac"));
            assert!(matches!(call.join().unwrap()?, Reply::NoAccess));
            Ok(())
        })?;
        assert!(matches!(phone.call::<Reply>(&watch)?, Reply::NoAccess));
        assert!(incoming.try_recv().is_err());
        assert_eq!(phone.projects()?[0].name, "Journal");

        // A normal app quit retains the startup preference.
        host.shutdown()?;
        assert!(phone.projects().is_err());
        let next = DesktopHost::new(root.clone());
        next.reserve_local_route();
        assert!(phone.projects().is_err());
        next.resume();
        assert!(matches!(next.status(),HostStatus::Running(id) if id==address));
        assert_eq!(phone.projects()?[0].name, "Journal");
        let client = next.connect_with(
            |_| Ok(Some(client)),
            |_| panic!("Unexpected new credential"),
        )?;
        assert_eq!(client.call::<Vec<DeviceInfo>>(&Rpc::Devices)?.len(), 2);
        assert!(matches!(phone.call::<Reply>(&watch)?, Reply::NoAccess));
        let mut incoming = next.listen_for_agents();
        assert_eq!(next.agent_access(&device), None);
        assert!(matches!(phone.call::<Reply>(&watch)?, Reply::NoAccess));
        assert!(incoming.try_recv().is_err());
        next.set_agent_access(&device, Some(Access::View))?;
        next.shutdown()?;
        next.resume();
        // An existing pairing reconnects on the first watch after restart.
        thread::scope(|scope| -> Result<()> {
            let call = scope.spawn(|| phone.call::<Reply>(&watch));
            let mut session = incoming.blocking_recv().context("missing session")?;
            assert_eq!(session.access, Access::View);
            let queued = session.calls.blocking_recv().context("missing request")?;
            client.call::<bool>(&Rpc::Revoke { device })?;
            assert!(!session.lease.active());
            queued.respond(|_, _| panic!("removed device reached the Mac"));
            assert!(call.join().unwrap().is_err());
            assert!(phone.call::<Reply>(&watch).is_err());
            Ok(())
        })?;
        next.stop()?;
        next.resume();
        assert!(matches!(next.status(), HostStatus::Stopped));
        assert!(!root.join("enabled").exists());
        assert!(phone.projects().is_err());
        assert!(root.join("workspace.db.iroh-key").is_file());
        Ok(())
    }

    #[test]
    fn resume_never_replaces_missing_host_data() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("server");
        drop(prepare(&root)?);
        File::create_new(root.join("enabled"))?;
        let host = DesktopHost::new(root.clone());
        host.resume();
        assert!(matches!(host.status(), HostStatus::Failed(_)));
        assert!(!root.join("workspace.db").exists());
        assert!(host.connect_with(|_| Ok(None), |_| Ok(())).is_err());
        assert!(!root.join("workspace.db").exists());
        File::create_new(root.join("workspace.db"))?;
        host.resume();
        assert!(matches!(host.status(), HostStatus::Failed(_)));
        assert!(!root.join("workspace.db.iroh-key").exists());
        Ok(())
    }
}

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

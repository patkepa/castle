use std::{env, ffi::OsString, path::PathBuf, process::Stdio, time::Duration};

use anyhow::{Context, Result, bail};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::mpsc::UnboundedReceiver,
    time::{interval, timeout},
};

use super::{Action, Event, SUPPORTED, codex::Server};

/// The CLI's location, with a PATH its own tools can use.
pub(super) fn find(name: &str) -> Result<Option<(PathBuf, OsString)>> {
    // Finder launches have a short PATH. Include the standalone installs
    // and the usual toolchains without running an interactive login shell.
    let mut paths: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|path| path.is_absolute())
        .collect();
    if let Some(home) = env::home_dir() {
        paths.extend([".local/bin", ".claude/local", ".cargo/bin"].map(|p| home.join(p)));
    }
    paths.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from));
    let Some(executable) = paths.iter().map(|p| p.join(name)).find(|p| p.is_file()) else {
        return Ok(None);
    };
    Ok(Some((executable, env::join_paths(paths)?)))
}

fn command() -> Result<Option<Command>> {
    let Some((executable, path)) = find("codex")? else {
        return Ok(None);
    };
    let mut command = Command::new(executable);
    command
        .args(["app-server", "--forced-login-method", "chatgpt"])
        .env("PATH", path)
        .env_remove("OPENAI_API_KEY")
        .env_remove("CODEX_API_KEY")
        .env_remove("OPENAI_BASE_URL")
        .current_dir(env::home_dir().context("Could not locate your home folder.")?);
    Ok(Some(command))
}

pub(super) fn run(receive: UnboundedReceiver<Action>, emit: &dyn Fn(Event)) -> Result<()> {
    anyhow::ensure!(SUPPORTED, "Local coding requires a desktop computer.");
    let Some(command) = command()? else {
        emit(Event::MissingCli);
        return Ok(());
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(session(command, receive, emit))
}

async fn session(
    mut command: Command,
    mut receive: UnboundedReceiver<Action>,
    emit: &dyn Fn(Event),
) -> Result<()> {
    let mut child = command
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("Could not launch Codex CLI.")?;
    let mut input = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut server = Server::new(emit);
    let mut timer = interval(Duration::from_secs(1));
    loop {
        for message in server.outbox.drain(..) {
            let mut line = serde_json::to_vec(&message)?;
            line.push(b'\n');
            timeout(Duration::from_secs(5), input.write_all(&line))
                .await
                .context("Codex stopped reading requests.")??;
        }
        tokio::select! {
            action = receive.recv() => match action {
                Some(action) => server.action(action),
                None => break,
            },
            line = lines.next_line() => {
                let Some(line) = line? else {
                    bail!("Codex closed the connection. Check your Codex CLI version and configuration.");
                };
                server.message(serde_json::from_str(&line).context("Invalid response from Codex.")?)?;
            }
            _ = timer.tick() => server.check_timeout()?,
        }
    }
    // A normal EOF lets Codex save its threads and shut down its own tools.
    server.shutdown();
    let _ = timeout(Duration::from_secs(3), async {
        for message in server.outbox {
            let _ = input.write_all(format!("{message}\n").as_bytes()).await;
        }
        drop(input);
        let _ = child.wait().await;
    })
    .await;
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::coding::{Update, Workspace};
    use std::cell::{Cell, RefCell};

    #[tokio::test]
    async fn drives_a_turn_and_a_file_approval_over_real_stdio() {
        let temp = tempfile::tempdir().unwrap();
        let folder = Workspace::open(temp.path()).unwrap();
        // Exercise framing and both directions of the protocol without
        // launching Codex, loading credentials or contacting a model.
        let mut command = Command::new("/bin/sh");
        command.env("PROJECT", serde_json::to_string(folder.path()).unwrap())
            .arg("-c").arg(r#"
expect() {
    IFS= read -r line || exit 1
    case "$line" in *"$1"*) ;; *) exit 2 ;; esac
}
expect initialize
echo '{"id":1,"result":{}}'
expect initialized
expect account/read
echo '{"id":2,"result":{"account":{"type":"chatgpt","planType":"plus"}}}'
expect thread/start
echo '{"id":3,"result":{"cwd":'"${PROJECT}"',"thread":{"id":"t","cwd":'"${PROJECT}"'},"modelProvider":"openai","approvalPolicy":"on-request","approvalsReviewer":"user","sandbox":{"type":"workspaceWrite"}}}'
expect turn/start
echo '{"id":4,"result":{"turn":{"id":"a"}}}'
echo '{"method":"item/started","params":{"threadId":"t","turnId":"a","item":{"type":"fileChange","id":"patch","changes":[{"path":"src/lib.rs","diff":"+new"}]}}}'
echo '{"id":"edit","method":"item/fileChange/requestApproval","params":{"threadId":"t","turnId":"a","itemId":"patch"}}'
expect '"decision":"accept"'
echo '{"method":"turn/diff/updated","params":{"threadId":"t","turnId":"a","diff":"+new"}}'
echo '{"method":"turn/completed","params":{"threadId":"t","turn":{"id":"a","status":"completed"}}}'
cat >/dev/null
"#);
        let (send, receive) = tokio::sync::mpsc::unbounded_channel();
        let send = RefCell::new(Some(send));
        let changed = Cell::new(false);
        let handle = |event| match event {
            Event::Ready { .. } => send
                .borrow()
                .as_ref()
                .unwrap()
                .send(Action::Send {
                    key: 7,
                    folder: folder.clone(),
                    id: None,
                    prompt: "Edit the library\nthen test it".into(),
                    options: Default::default(),
                    permissions: Default::default(),
                })
                .unwrap(),
            Event::Thread(7, Update::Approval(a)) => {
                assert!(a.diff && a.detail.contains("src/lib.rs") && a.detail.contains("+new"));
                send.borrow()
                    .as_ref()
                    .unwrap()
                    .send(Action::Decide {
                        key: 7,
                        request: a.request,
                        allow: true,
                    })
                    .unwrap();
            }
            Event::Thread(7, Update::Diff(diff)) => changed.set(diff == "+new"),
            Event::Thread(7, Update::Finished(None)) => {
                send.borrow_mut().take();
            }
            _ => {}
        };
        timeout(Duration::from_secs(5), session(command, receive, &handle))
            .await
            .unwrap()
            .unwrap();
        assert!(changed.get());
    }
}

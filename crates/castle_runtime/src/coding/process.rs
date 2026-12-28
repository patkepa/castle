use std::{
    process::Stdio,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use tokio::{
    process::Command,
    sync::mpsc::UnboundedReceiver,
    time::{interval, timeout},
};

use super::{Action, Event, SUPPORTED, codex::Server};
use crate::ai::cli::{Process, codex};

pub(super) fn run(receive: UnboundedReceiver<Action>, emit: &dyn Fn(Event)) -> Result<()> {
    anyhow::ensure!(SUPPORTED, "Local coding requires a desktop computer.");
    let Some(command) = codex::command()? else {
        emit(Event::MissingCli);
        return Ok(());
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(session(command, receive, emit))
}

async fn session(
    command: Command,
    mut receive: UnboundedReceiver<Action>,
    emit: &dyn Fn(Event),
) -> Result<()> {
    let mut process =
        Process::spawn(command, Stdio::null()).context("Could not launch Codex CLI.")?;
    let mut server = Server::new(emit);
    let mut timer = interval(Duration::from_secs(1));
    loop {
        server.connection.flush(&mut process).await?;
        tokio::select! {
            action = receive.recv() => match action {
                Some(action) => server.action(action),
                None => break,
            },
            line = process.next_line() => {
                let Some(line) = line? else {
                    bail!("Codex closed the connection. Check your Codex CLI version and configuration.");
                };
                server.message(serde_json::from_str(&line).context("Invalid response from Codex.")?)?;
            }
            _ = timer.tick() => server.check_timeout(Instant::now())?,
        }
    }
    // A normal EOF lets Codex save its threads and shut down its own tools.
    server.shutdown();
    let _ = timeout(Duration::from_secs(3), async {
        let _ = server.connection.flush(&mut process).await;
        process.close_input();
        let _ = process.child.wait().await;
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

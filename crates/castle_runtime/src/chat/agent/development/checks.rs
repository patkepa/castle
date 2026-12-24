//! An approved check executes project code with the user's permissions.
//! Commands are fixed argument vectors. No interpolated shell, interactive
//! stdin, or inherited provider credentials.
use std::{
    env,
    io::{ErrorKind, Read, pipe},
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use rustix::{
    fs::{OFlags, fcntl_setfl},
    process::{Pid, Signal, kill_process_group},
};
use tokio::sync::oneshot;

use super::Workspace;
use crate::ChatRun;

pub(super) const COMMANDS: &[&str] = &[
    "cargo check",
    "cargo test",
    "cargo fmt --check",
    "npm test",
    "npm run build",
    "python3 -m pytest",
    "swift test",
    "go test ./...",
];
const MAX_OUTPUT: usize = 8192;
const TIMEOUT: Duration = Duration::from_secs(180);

pub(super) async fn run(
    workspace: Workspace,
    command: &'static str,
    run: ChatRun,
) -> Result<(String, String)> {
    ensure!(COMMANDS.contains(&command), "Unknown check.");
    let (sender, receiver) = oneshot::channel();
    tokio::task::spawn_blocking(move || {
        let result = execute(&workspace, command, || {
            sender.is_closed() || run.is_cancelled()
        });
        let _ = sender.send(result);
    });
    receiver.await?
}

fn execute(
    workspace: &Workspace,
    command: &str,
    stopped: impl Fn() -> bool,
) -> Result<(String, String)> {
    let mut args = command.split_ascii_whitespace();
    let mut cmd = Command::new(args.next().context("Missing command")?);
    cmd.env_clear().env("CI", "1").env("NO_COLOR", "1");
    for name in ["HOME", "USER", "TMPDIR", "LANG", "DEVELOPER_DIR"] {
        if let Some(value) = env::var_os(name) {
            cmd.env(name, value);
        }
    }
    let mut paths = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .collect::<Vec<_>>();
    if let Some(home) = env::home_dir() {
        paths.push(home.join(".cargo/bin"));
    }
    paths.extend([
        "/opt/homebrew/bin".into(),
        "/usr/local/bin".into(),
        "/usr/bin".into(),
        "/bin".into(),
    ]);
    let (mut reader, writer) = pipe()?;
    fcntl_setfl(&reader, OFlags::NONBLOCK)?;
    workspace.verify()?;
    ensure!(!stopped(), "Check cancelled.");
    let mut child = cmd
        .args(args)
        .current_dir(workspace.path())
        .env("PATH", env::join_paths(paths)?)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer)
        .spawn()?;
    drop(cmd);
    let mut output = Vec::new();
    let start = Instant::now();
    let mut truncated = false;
    let status = loop {
        // Check before draining so the last write before exit is always read.
        let exited = child.try_wait()?;
        // Drain both streams even when the visible tail is full.
        let mut chunk = [0; MAX_OUTPUT];
        for _ in 0..32 {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    output.extend_from_slice(&chunk[..n]);
                    if output.len() > MAX_OUTPUT {
                        output.drain(..output.len() - MAX_OUTPUT);
                        truncated = true;
                    }
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        if let Some(status) = exited {
            break if status.success() {
                "Passed".into()
            } else {
                format!("Failed ({status})")
            };
        }
        if stopped() || start.elapsed() >= TIMEOUT {
            let _ = kill_process_group(Pid::from_child(&child), Signal::KILL);
            let _ = child.kill();
            let _ = child.wait();
            break "Stopped".into();
        }
        thread::sleep(Duration::from_millis(25));
    };
    let prefix = if truncated { "…\n" } else { "" };
    Ok((
        status,
        format!("{prefix}{}", String::from_utf8_lossy(&output)),
    ))
}

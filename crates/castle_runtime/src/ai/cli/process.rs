use anyhow::Result;
use serde_json::Value;
use std::{env, ffi::OsString, io, path::PathBuf, process::Stdio};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout, Command},
};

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

/// Both CLIs exchange one JSON value per line. Each caller chooses its
/// own deadlines and whether to read diagnostics. Dropping kills the child.
pub(crate) struct Process {
    pub child: Child,
    input: Option<ChildStdin>,
    lines: Lines<BufReader<ChildStdout>>,
}

impl Process {
    pub fn spawn(mut command: Command, stderr: Stdio) -> io::Result<Self> {
        let mut child = command
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr)
            .spawn()?;
        let input = child.stdin.take();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        Ok(Self {
            child,
            input,
            lines,
        })
    }

    pub async fn send(&mut self, message: &Value) -> io::Result<()> {
        let mut line = serde_json::to_vec(message)?;
        line.push(b'\n');
        self.input
            .as_mut()
            .ok_or(io::ErrorKind::BrokenPipe)?
            .write_all(&line)
            .await
    }

    pub async fn next_line(&mut self) -> io::Result<Option<String>> {
        self.lines.next_line().await
    }

    pub fn close_input(&mut self) {
        self.input = None;
    }
}

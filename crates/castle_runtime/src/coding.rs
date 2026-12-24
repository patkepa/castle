//! A coding session belongs to the window, independently of any open library.
//! Only the adapter speaks the Codex wire protocol. The app supplies explicit
//! working directories and prompts, never chat credentials or library tools.
mod codex;
mod process;
mod transcript;

use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, ensure};
use tokio::sync::mpsc;

pub use transcript::{Content, Item, Turn};

pub const SUPPORTED: bool = cfg!(any(target_os = "macos", target_os = "linux"));
pub type Key = u64;

#[derive(Clone, Debug)]
pub struct Workspace {
    path: PathBuf,
    directory: Arc<File>,
}

impl Workspace {
    pub fn open(path: &Path) -> Result<Self> {
        let path = path.canonicalize()?;
        ensure!(
            path.is_dir()
                && path.parent().is_some()
                && path.to_str().is_some()
                && std::env::home_dir().as_deref() != Some(&path),
            "Choose a project folder instead of your home or a disk."
        );
        let directory = Arc::new(File::open(&path)?);
        Ok(Self { path, directory })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn verify(&self) -> Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let original = self.directory.metadata()?;
            let current = self
                .path
                .metadata()
                .context("The project folder is unavailable.")?;
            ensure!(
                current.dev() == original.dev() && current.ino() == original.ino(),
                "The folder changed. Open it again in a new thread."
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recent {
    pub id: String,
    pub title: String,
}

#[derive(Debug)]
pub enum Action {
    SignIn,
    List(Workspace),
    Resume {
        key: Key,
        folder: Workspace,
        id: String,
    },
    Send {
        key: Key,
        folder: Workspace,
        id: Option<String>,
        prompt: String,
    },
    Stop(Key),
    Decide {
        key: Key,
        request: u64,
        allow: bool,
    },
    Close(Key),
}

#[derive(Debug)]
pub struct Approval {
    pub request: u64,
    pub title: &'static str,
    pub detail: String,
    pub diff: bool,
}

#[derive(Debug)]
pub enum Event {
    MissingCli,
    Disconnected(String),
    SignedOut(Option<String>),
    OpenBrowser(String),
    Ready { plan: String, owner: String },
    Recent(PathBuf, Vec<Recent>),
    Notice(String),
    Thread(Key, Update),
}

#[derive(Debug)]
pub enum Update {
    Opened {
        id: String,
        model: String,
        history: Option<Vec<Turn>>,
    },
    Item(Item),
    Text {
        id: String,
        delta: String,
    },
    Output {
        id: String,
        delta: String,
    },
    Diff(String),
    Approval(Approval),
    Resolved(u64),
    Finished(Option<String>),
}

/// Dropping the only handle closes the command channel and interrupts live turns.
pub struct Client(mpsc::UnboundedSender<Action>);

impl Client {
    pub fn connect(emit: impl Fn(Event) + Send + 'static) -> Self {
        let (send, receive) = mpsc::unbounded_channel();
        std::thread::spawn(move || {
            if let Err(error) = process::run(receive, &emit) {
                emit(Event::Disconnected(format!("{error:#}")));
            }
        });
        Self(send)
    }

    pub fn send(&self, action: Action) -> bool {
        self.0.send(action).is_ok()
    }
}

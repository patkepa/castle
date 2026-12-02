use std::{
    path::{Path, PathBuf},
    sync::mpsc::Receiver,
};

use anyhow::{Context, Result, bail};
use castle_runtime::{
    LibraryRegistry, LibrarySession, LibrarySessionOptions, RecentLibrary, RuntimeEvent,
    configured_session_options,
};

pub type RunningLibrary = (LibrarySession, Receiver<RuntimeEvent>);

#[derive(Debug, Clone)]
pub struct SessionLauncher {
    application_repository_root: PathBuf,
    cache_root: PathBuf,
    library_registry: LibraryRegistry,
    packaged: bool,
}

impl SessionLauncher {
    pub fn new(
        application_repository_root: impl Into<PathBuf>,
        cache_root: impl Into<PathBuf>,
    ) -> Self {
        let cache_root = cache_root.into();
        Self {
            application_repository_root: application_repository_root.into(),
            library_registry: LibraryRegistry::new(cache_root.join("desktop-state")),
            cache_root,
            packaged: false,
        }
    }

    pub fn for_process(
        working_directory: &Path,
        executable: Option<&Path>,
        home: Option<&Path>,
        cache: Option<PathBuf>,
    ) -> Self {
        let packaged = executable.is_some_and(is_bundle_executable);
        let cache = cache.unwrap_or_else(|| {
            if packaged {
                home.map(|home| home.join("Library/Application Support/Castle/castle_data"))
                    .unwrap_or_else(|| std::env::temp_dir().join("castle_data"))
            } else {
                working_directory.join("native/target/castle-desktop-cache")
            }
        });
        Self {
            packaged,
            ..Self::new(working_directory, cache)
        }
    }

    pub fn launch_at_startup(
        &self,
        requested: Option<&Path>,
        configured: Option<&Path>,
        recent: &[RecentLibrary],
    ) -> Result<Option<RunningLibrary>> {
        if let Some(path) = requested {
            return self.launch(Some(path)).map(Some);
        }
        if let Some(path) = configured.and_then(resolve_library_selection) {
            return self.launch(Some(&path)).map(Some);
        }
        if self.packaged {
            return recent
                .first()
                .and_then(|library| resolve_library_selection(&library.path))
                .map(|path| self.launch(Some(&path)))
                .transpose();
        }
        self.launch(None).map(Some)
    }

    pub fn launch(&self, library: Option<&Path>) -> Result<RunningLibrary> {
        let options = if self.packaged {
            let library = library
                .and_then(resolve_library_selection)
                .context("The selected folder does not contain a compatible Castle library.")?;
            let repository = if library
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("library"))
            {
                library.parent().unwrap_or(&library)
            } else {
                &library
            };
            LibrarySessionOptions::new(&library, repository, &self.cache_root)
        } else {
            configured_session_options(
                &self.application_repository_root,
                library,
                self.cache_root.clone(),
            )?
        };
        #[cfg(not(target_os = "ios"))]
        let options = options.with_local_embeddings();
        Ok(LibrarySession::spawn(options))
    }

    pub fn cache_root(&self) -> &Path {
        &self.cache_root
    }

    pub fn recent_libraries(&self) -> Result<Vec<RecentLibrary>> {
        self.library_registry.recent_libraries()
    }

    pub fn remember_library(&self, library_root: &Path) -> Result<Vec<RecentLibrary>> {
        self.library_registry.remember(library_root)
    }
}

#[cfg(target_os = "ios")]
fn is_bundle_executable(executable: &Path) -> bool {
    executable
        .parent()
        .and_then(Path::extension)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
}

#[cfg(not(target_os = "ios"))]
fn is_bundle_executable(executable: &Path) -> bool {
    let Some(macos) = executable.parent().filter(|path| path.ends_with("MacOS")) else {
        return false;
    };
    let Some(contents) = macos.parent().filter(|path| path.ends_with("Contents")) else {
        return false;
    };
    contents
        .parent()
        .and_then(Path::extension)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
}

fn resolve_library_selection(selection: &Path) -> Option<PathBuf> {
    const SUPPORTED: [&str; 10] = [
        "events", "journal", "notes", "people", "personal", "projects", "sheets", "stash", "tasks",
        "wiki",
    ];
    [selection.join("library"), selection.to_owned()]
        .into_iter()
        .find(|path| SUPPORTED.iter().any(|section| path.join(section).is_dir()))
        .and_then(|path| path.canonicalize().ok())
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StartupOptions {
    pub library: Option<PathBuf>,
    pub cache: Option<PathBuf>,
}

pub fn parse_startup_options(
    arguments: impl IntoIterator<Item = String>,
) -> Result<StartupOptions> {
    let mut arguments = arguments.into_iter();
    let mut options = StartupOptions::default();
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--library" => {
                options.library = Some(PathBuf::from(
                    arguments.next().context("--library requires a path")?,
                ));
            }
            "--cache" => {
                options.cache = Some(PathBuf::from(
                    arguments.next().context("--cache requires a path")?,
                ));
            }
            "--help" | "-h" => {}
            launch_services if launch_services.starts_with("-psn_") => {}
            unknown if unknown.starts_with('-') => bail!("unknown option {unknown}"),
            _ => {}
        }
    }
    Ok(options)
}

#[cfg(test)]
mod tests {
    use std::{fs, time::Duration};

    use super::*;

    #[test]
    fn packaged_launch_uses_a_user_data_directory() {
        let working = Path::new("/unrelated/working-directory");
        let executable = Path::new("/Applications/Castle.app/Contents/MacOS/castle-desktop");
        let home = Path::new("/Users/local");
        let launcher = SessionLauncher::for_process(working, Some(executable), Some(home), None);
        assert_eq!(
            launcher.cache_root(),
            home.join("Library/Application Support/Castle/castle_data"),
        );
        let dev = SessionLauncher::for_process(
            working,
            Some(Path::new("/tmp/castle-desktop")),
            Some(home),
            None,
        );
        assert_eq!(
            dev.cache_root(),
            working.join("native/target/castle-desktop-cache")
        );
    }

    #[test]
    fn packaged_startup_chooses_then_reopens_the_last_selected_library() {
        let temporary = tempfile::tempdir().unwrap();
        let working = temporary.path().join("unrelated");
        let checkout = temporary.path().join("notes-checkout");
        let library = checkout.join("library");
        fs::create_dir_all(&working).unwrap();
        fs::create_dir_all(library.join("notes")).unwrap();
        fs::write(
            library.join("notes/hello.md"),
            "# Hello\n\nPackaged launch fixture.",
        )
        .unwrap();
        let cache = temporary.path().join("custom app data");
        let executable = Path::new("/Applications/Castle.app/Contents/MacOS/castle-desktop");
        let launch =
            || SessionLauncher::for_process(&working, Some(executable), None, Some(cache.clone()));
        let launcher = launch();
        assert_eq!(launcher.cache_root(), cache);
        assert!(
            launcher
                .launch_at_startup(None, None, &[])
                .unwrap()
                .is_none()
        );
        assert!(
            launcher
                .launch_at_startup(Some(&working), None, &[])
                .is_err()
        );
        let (session, events) = launcher
            .launch_at_startup(Some(&checkout), None, &[])
            .unwrap()
            .unwrap();
        let snapshot = loop {
            match events.recv_timeout(Duration::from_secs(10)).unwrap() {
                RuntimeEvent::LibraryReady { snapshot, .. } => break snapshot,
                RuntimeEvent::ServiceStatus { status, .. } => {
                    assert_ne!(
                        status.kind,
                        castle_runtime::ServiceStatusKind::Unavailable,
                        "{}",
                        status.message
                    );
                }
                _ => {}
            }
        };
        assert_eq!(snapshot.library_root(), library.canonicalize().unwrap());
        assert_eq!(snapshot.repository_root(), checkout.canonicalize().unwrap());
        assert!(snapshot.note_by_id("notes/hello").is_some());
        launcher.remember_library(snapshot.library_root()).unwrap();
        session.shutdown();

        let relaunched = launch();
        let recent = relaunched.recent_libraries().unwrap();
        let (session, _events) = relaunched
            .launch_at_startup(None, Some(&working), &recent)
            .unwrap()
            .unwrap();
        session.shutdown();
        fs::rename(&checkout, temporary.path().join("moved-checkout")).unwrap();
        let recent = relaunched.recent_libraries().unwrap();
        assert!(!recent[0].available);
        assert!(
            relaunched
                .launch_at_startup(None, None, &recent)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn parses_native_startup_paths() {
        assert_eq!(
            parse_startup_options([
                "-psn_0_12345".into(),
                "--library".into(),
                "/tmp/vault".into(),
                "--cache".into(),
                "/tmp/cache".into(),
            ])
            .unwrap(),
            StartupOptions {
                library: Some(PathBuf::from("/tmp/vault")),
                cache: Some(PathBuf::from("/tmp/cache")),
            }
        );
    }

    #[test]
    fn rejects_missing_and_unknown_options() {
        assert!(parse_startup_options(["--library".into()]).is_err());
        assert!(parse_startup_options(["--unknown".into()]).is_err());
    }
}

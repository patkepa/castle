use std::{env, fs, path::Path};

use anyhow::{Context, Result};
use castle_desktop::SessionLauncher;
use gpui::SharedString;

use crate::Startup;

pub fn startup() -> Startup {
    let executable = env::current_exe().expect("Castle must run from an iPad app bundle");
    let bundle = executable.parent().expect("Castle's app bundle is missing");
    let app_data = env::home_dir()
        .expect("Castle's iPad app container is missing")
        .join("Library/Application Support/Castle");
    let library = app_data.join("library");
    let launcher = SessionLauncher::for_process(
        bundle,
        Some(&executable),
        None,
        Some(app_data.join("castle_data")),
    );
    let recent_libraries = launcher.recent_libraries();
    let runtime = prepare_library(&bundle.join("library"), &app_data, &library)
        .and_then(|()| launcher.launch(Some(&library)))
        .map(Some)
        .map_err(|error| SharedString::from(format!("{error:#}")));
    (launcher, Some(library), recent_libraries, runtime)
}

fn prepare_library(source: &Path, app_data: &Path, library: &Path) -> Result<()> {
    if library.is_dir() {
        return Ok(());
    }

    fs::create_dir_all(app_data)?;
    let staging = tempfile::tempdir_in(app_data)?;
    let staged_library = staging.path().join("library");
    copy_directory(source, &staged_library).context("Could not copy Castle's sample library")?;
    fs::rename(staged_library, library).context("Could not install Castle's sample library")
}

fn copy_directory(source: &Path, destination: &Path) -> Result<()> {
    fs::create_dir(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_directory(&entry.path(), &target)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

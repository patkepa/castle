use std::{env, fs, path::Path};

use anyhow::{Context, Result};
use castle_desktop::SessionLauncher;
use gpui::SharedString;

use crate::Startup;

pub fn startup() -> Startup {
    let executable = env::current_exe().expect("Castle must run from an iOS app bundle");
    let bundle = executable.parent().expect("Castle's app bundle is missing");
    let app_data = env::home_dir()
        .expect("Castle's iOS app container is missing")
        .join("Library/Application Support/Castle");
    let library = app_data.join("Library.castle");
    let launcher = SessionLauncher::for_process(
        bundle,
        Some(&executable),
        None,
        Some(app_data.join("castle_data")),
    );
    let recent_libraries = launcher.recent_libraries();
    let selected = recent_libraries
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .find(|r| r.available && r.path.is_file())
        .map(|r| r.path.clone())
        .unwrap_or_else(|| library.clone());
    let runtime = prepare_library(&bundle.join("Library.castle"), &app_data, &library)
        .and_then(|()| launcher.launch(Some(&selected)))
        .map(Some)
        .map_err(|e| SharedString::from(format!("{e:#}")));
    (launcher, Some(selected), recent_libraries, runtime)
}

fn prepare_library(source: &Path, app_data: &Path, library: &Path) -> Result<()> {
    if library.is_file() {
        return Ok(());
    }

    fs::create_dir_all(app_data)?;
    let legacy = app_data.join("library");
    if legacy.is_dir() {
        return castle_runtime::import_project(&legacy, library)
            .context("Could not upgrade Castle's existing library");
    }

    let mut staging = tempfile::NamedTempFile::new_in(app_data)?;
    let mut bundled_library =
        fs::File::open(source).context("Could not open the sample project")?;
    std::io::copy(&mut bundled_library, staging.as_file_mut())?;
    staging.persist_noclobber(library)?;
    Ok(())
}

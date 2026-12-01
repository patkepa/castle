use std::{
    borrow::Cow,
    collections::HashSet,
    fs,
    io::{ErrorKind, Write},
    path::Path,
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const DEFAULT_SETTINGS: &str = r#"# Castle interface preferences. This file is local to this library.
schema_version = 1
sidebar_collapsed = false
auto_hide_sidebar = false
hidden_navigation_tabs = []
sidebar_note_view = "recent"
pinned_note_ids = []
pinned_folder_routes = []
library_view_mode = "list"
task_view_mode = "list"
task_project_folders = []
task_project_order = []
reading_progress = true
table_of_contents = true

[task_groups]
"#;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LibraryViewMode {
    #[default]
    List,
    Grid,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SidebarNoteView {
    #[default]
    Recent,
    Pinned,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ViewPreferences {
    pub sidebar_collapsed: bool,
    #[serde(default)]
    pub auto_hide_sidebar: bool,
    #[serde(default)]
    pub hidden_navigation_tabs: Vec<String>,
    pub library_view_mode: LibraryViewMode,
    pub sidebar_note_view: SidebarNoteView,
    pub pinned_note_ids: Vec<String>,
    #[serde(default)]
    pub pinned_folder_routes: Vec<String>,
    #[serde(default = "enabled_by_default")]
    pub reading_progress: bool,
    #[serde(default = "enabled_by_default")]
    pub table_of_contents: bool,
}

fn enabled_by_default() -> bool {
    true
}

impl Default for ViewPreferences {
    fn default() -> Self {
        Self {
            sidebar_collapsed: false,
            auto_hide_sidebar: false,
            hidden_navigation_tabs: Vec::new(),
            library_view_mode: LibraryViewMode::default(),
            sidebar_note_view: SidebarNoteView::default(),
            pinned_note_ids: Vec::new(),
            pinned_folder_routes: Vec::new(),
            reading_progress: enabled_by_default(),
            table_of_contents: enabled_by_default(),
        }
    }
}

#[derive(Debug)]
pub enum UpdateViewPreference {
    ToggleSidebar,
    ToggleAutoHideSidebar,
    ToggleNavigationTab(String),
    ToggleReadingProgress,
    ToggleTableOfContents,
    LibraryMode(LibraryViewMode),
    SidebarNotes(SidebarNoteView),
    ToggleNotePin(String),
    ToggleFolderPin(String),
}

pub(super) fn read(library: &Path) -> Result<ViewPreferences> {
    parse(&read_document(library)?)
}

pub(super) fn update(library: &Path, update: UpdateViewPreference) -> Result<ViewPreferences> {
    let source = read_document(library)?;
    let current = parse(&source)?;
    let (key, value) = match update {
        UpdateViewPreference::ToggleSidebar => (
            "sidebar_collapsed",
            serde_json::to_string(&!current.sidebar_collapsed)?,
        ),
        UpdateViewPreference::ToggleAutoHideSidebar => (
            "auto_hide_sidebar",
            serde_json::to_string(&!current.auto_hide_sidebar)?,
        ),
        UpdateViewPreference::ToggleReadingProgress => (
            "reading_progress",
            serde_json::to_string(&!current.reading_progress)?,
        ),
        UpdateViewPreference::ToggleNavigationTab(tab) => (
            "hidden_navigation_tabs",
            toggle_pin(current.hidden_navigation_tabs, tab)?,
        ),
        UpdateViewPreference::ToggleTableOfContents => (
            "table_of_contents",
            serde_json::to_string(&!current.table_of_contents)?,
        ),
        UpdateViewPreference::LibraryMode(mode) => {
            ("library_view_mode", serde_json::to_string(&mode)?)
        }
        UpdateViewPreference::SidebarNotes(view) => {
            ("sidebar_note_view", serde_json::to_string(&view)?)
        }
        UpdateViewPreference::ToggleNotePin(id) => {
            ("pinned_note_ids", toggle_pin(current.pinned_note_ids, id)?)
        }
        UpdateViewPreference::ToggleFolderPin(route) => (
            "pinned_folder_routes",
            toggle_pin(current.pinned_folder_routes, route)?,
        ),
    };

    let updated = format!("{key} = {value}");
    let mut next = String::with_capacity(source.len() + updated.len());
    let mut found = false;
    let mut in_top_level = true;
    for line in source.split_inclusive('\n') {
        if in_top_level && line.trim_start().starts_with('[') {
            in_top_level = false;
            if !found {
                next.push_str(&updated);
                next.push('\n');
                found = true;
            }
        }
        if in_top_level && assignment(line).is_some_and(|(name, _)| name == key) {
            found = true;
            next.push_str(&updated);
            if line.ends_with("\r\n") {
                next.push_str("\r\n");
            } else if line.ends_with('\n') {
                next.push('\n');
            }
        } else {
            next.push_str(line);
        }
    }
    if !found {
        if !next.ends_with('\n') {
            next.push('\n');
        }
        next.push_str(&updated);
        next.push('\n');
    }

    let preferences = parse(&next)?;
    if next == source {
        return Ok(preferences);
    }
    let directory = library.join(".castle");
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&directory)?;
    reject_symlink(&directory)?;
    let path = directory.join("settings.toml");
    let mut temporary = tempfile::NamedTempFile::new_in(&directory)?;
    temporary.write_all(next.as_bytes())?;
    temporary.as_file().sync_all()?;
    ensure!(
        read_document(library)? == source,
        "Castle settings changed while being saved"
    );
    temporary
        .persist(path)
        .context("could not publish Castle settings")?;
    Ok(preferences)
}

fn toggle_pin(mut entries: Vec<String>, entry: String) -> Result<String> {
    ensure!(
        !entry.is_empty() && entry.encode_utf16().count() <= 2_048,
        "Invalid pin"
    );
    if entries.contains(&entry) {
        entries.retain(|current| current != &entry);
    } else {
        ensure!(
            entries.len() < 1_000,
            "The library has reached its pin limit"
        );
        entries.push(entry);
    }
    serde_json::to_string(&entries).context("could not encode Castle settings")
}

fn read_document(library: &Path) -> Result<String> {
    let directory = library.join(".castle");
    reject_symlink(&directory)?;
    let path = directory.join("settings.toml");
    reject_symlink(&path)?;
    match fs::read_to_string(path) {
        Ok(source) => Ok(source),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(DEFAULT_SETTINGS.to_owned()),
        Err(error) => Err(error).context("could not read Castle settings"),
    }
}

fn reject_symlink(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => ensure!(
            !metadata.is_symlink(),
            "Castle settings path is a symbolic link"
        ),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error).context("could not inspect Castle settings"),
    }
    Ok(())
}

fn parse(source: &str) -> Result<ViewPreferences> {
    // Electron writes JSON values in this file, including arrays of objects.
    // Edit only known top-level keys and preserve its other settings verbatim.
    let mut fields = serde_json::Map::new();
    for line in source
        .lines()
        .take_while(|line| !line.trim_start().starts_with('['))
    {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = assignment(line).context("invalid Castle settings assignment")?;
        if matches!(
            key.as_ref(),
            "schema_version"
                | "sidebar_collapsed"
                | "auto_hide_sidebar"
                | "hidden_navigation_tabs"
                | "library_view_mode"
                | "sidebar_note_view"
                | "pinned_note_ids"
                | "pinned_folder_routes"
                | "reading_progress"
                | "table_of_contents"
        ) {
            let value =
                serde_json::from_str(value).with_context(|| format!("invalid {key} setting"))?;
            ensure!(
                !fields.contains_key(key.as_ref()),
                "duplicate {key} setting"
            );
            fields.insert(key.into_owned(), value);
        }
    }
    ensure!(
        fields
            .remove("schema_version")
            .and_then(|value| value.as_u64())
            == Some(1),
        "unsupported Castle settings version"
    );
    let mut preferences: ViewPreferences =
        serde_json::from_value(Value::Object(fields)).context("invalid Castle view settings")?;
    for entries in [
        &mut preferences.hidden_navigation_tabs,
        &mut preferences.pinned_note_ids,
        &mut preferences.pinned_folder_routes,
    ] {
        let mut seen = HashSet::new();
        entries.retain(|entry| seen.insert(entry.clone()));
    }
    Ok(preferences)
}

fn assignment(line: &str) -> Option<(Cow<'_, str>, &str)> {
    let line = line.trim();
    if line.starts_with('#') {
        return None;
    }
    let (key, value) = line.split_once('=')?;
    let key = key.trim();
    let key = if key.starts_with('"') {
        Cow::Owned(serde_json::from_str(key).ok()?)
    } else {
        Cow::Borrowed(key)
    };
    Some((key, value.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_updates_electron_settings_without_rewriting_unrelated_values() {
        let library = tempfile::tempdir().unwrap();
        let file = library.path().join(".castle/settings.toml");
        assert_eq!(read(library.path()).unwrap(), ViewPreferences::default());
        update(library.path(), UpdateViewPreference::ToggleSidebar).unwrap();
        let electron_settings = fs::read_to_string(&file).unwrap().replace(
            "task_project_folders = []",
            r#"task_project_folders = [{"id":"a","title":"A","projectIds":["test"]}]"#,
        ) + "\"active\" = [\"Ideas\"]\n";
        fs::write(&file, &electron_settings).unwrap();
        update(
            library.path(),
            UpdateViewPreference::ToggleNotePin("note/a".into()),
        )
        .unwrap();
        let after = update(
            library.path(),
            UpdateViewPreference::LibraryMode(LibraryViewMode::Grid),
        )
        .unwrap();
        assert!(after.sidebar_collapsed);
        assert_eq!(after.library_view_mode, LibraryViewMode::Grid);
        assert_eq!(after.pinned_note_ids, ["note/a"]);
        assert_eq!(read(library.path()).unwrap(), after);
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            electron_settings
                .replace("pinned_note_ids = []", "pinned_note_ids = [\"note/a\"]")
                .replace(
                    "library_view_mode = \"list\"",
                    "library_view_mode = \"grid\""
                ),
        );
    }

    #[test]
    fn preserves_unsupported_settings_on_failed_write() {
        let library = tempfile::tempdir().unwrap();
        let directory = library.path().join(".castle");
        fs::create_dir(&directory).unwrap();
        let path = directory.join("settings.toml");
        fs::write(&path, "schema_version = 2\n").unwrap();
        assert!(update(library.path(), UpdateViewPreference::ToggleSidebar).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "schema_version = 2\n");
    }

    #[test]
    fn reads_writes_and_defaults_electrons_reading_progress_setting() {
        let library = tempfile::tempdir().unwrap();
        let directory = library.path().join(".castle");
        fs::create_dir(&directory).unwrap();
        let path = directory.join("settings.toml");
        let source = DEFAULT_SETTINGS.replace("reading_progress = true\n", "");
        fs::write(&path, &source).unwrap();
        assert!(read(library.path()).unwrap().reading_progress);
        assert!(
            !update(library.path(), UpdateViewPreference::ToggleReadingProgress)
                .unwrap()
                .reading_progress
        );
        assert!(!read(library.path()).unwrap().reading_progress);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            source.replace("[task_groups]", "reading_progress = false\n[task_groups]"),
        );
        assert!(
            update(library.path(), UpdateViewPreference::ToggleReadingProgress)
                .unwrap()
                .reading_progress
        );
        assert!(read(library.path()).unwrap().reading_progress);
    }

    #[test]
    fn shares_sidebar_auto_hide_and_navigation_settings_with_electron() {
        let library = tempfile::tempdir().unwrap();
        let directory = library.path().join(".castle");
        fs::create_dir(&directory).unwrap();
        let path = directory.join("settings.toml");
        let source = DEFAULT_SETTINGS.replace(
            "hidden_navigation_tabs = []",
            r#"hidden_navigation_tabs = ["future-tab","canvas"]"#,
        );
        fs::write(&path, &source).unwrap();
        let preferences =
            update(library.path(), UpdateViewPreference::ToggleAutoHideSidebar).unwrap();
        assert!(preferences.auto_hide_sidebar);
        assert!(!preferences.sidebar_collapsed);
        let preferences = update(
            library.path(),
            UpdateViewPreference::ToggleNavigationTab("canvas".into()),
        )
        .unwrap();
        assert_eq!(preferences.hidden_navigation_tabs, ["future-tab"]);
        assert_eq!(read(library.path()).unwrap(), preferences);
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            source
                .replace("auto_hide_sidebar = false", "auto_hide_sidebar = true")
                .replace(r#"["future-tab","canvas"]"#, r#"["future-tab"]"#)
        );
    }

    #[test]
    fn adds_folder_pins_to_older_settings_files_at_top_level() {
        let library = tempfile::tempdir().unwrap();
        let directory = library.path().join(".castle");
        fs::create_dir(&directory).unwrap();
        let path = directory.join("settings.toml");
        let source = DEFAULT_SETTINGS.replace("pinned_folder_routes = []\n", "")
            + "\"active\" = [\"Ideas\"]\n";
        fs::write(&path, &source).unwrap();
        let pin = "/browse/notes/My%20folder";
        let preferences = update(
            library.path(),
            UpdateViewPreference::ToggleFolderPin(pin.into()),
        )
        .unwrap();
        assert_eq!(preferences.pinned_folder_routes, [pin]);
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            source.replace(
                "[task_groups]",
                "pinned_folder_routes = [\"/browse/notes/My%20folder\"]\n[task_groups]"
            ),
        );
    }

    #[cfg(unix)]
    #[test]
    fn leaves_linked_settings_outside_the_library_untouched() {
        let library = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let settings = other.path().join("settings.toml");
        fs::write(&settings, DEFAULT_SETTINGS).unwrap();
        std::os::unix::fs::symlink(other.path(), library.path().join(".castle")).unwrap();
        assert!(update(library.path(), UpdateViewPreference::ToggleSidebar).is_err());
        assert_eq!(fs::read_to_string(settings).unwrap(), DEFAULT_SETTINGS);
    }
}

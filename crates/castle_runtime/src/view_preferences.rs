use std::{
    borrow::Cow,
    collections::{BTreeMap, HashSet},
    fs,
    io::{ErrorKind, Write},
    path::Path,
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The apps that have a sidebar, as saved in `sidebar_hidden_apps`.
pub const SIDEBAR_APPS: [&str; 6] = ["library", "people", "tasks", "calendar", "canvas", "code"];

const DEFAULT_SETTINGS: &str = r#"# Castle interface preferences. This file is local to this library.
schema_version = 1
sidebar_hidden_apps = []
auto_hide_sidebar = false
sidebar_note_view = "recent"
pinned_note_ids = []
pinned_folder_routes = []
library_view_mode = "list"
task_view_mode = "list"
show_empty_task_columns = true
reading_progress = true
table_of_contents = true
show_note_drawing_tools = true
show_calendar_drawing_tools = true
note_drawing_edge = "right"
calendar_drawing_edge = "right"
canvas_tool_edges = ["bottom", "right"]
saved_drawing_colors = []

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
pub enum TaskViewMode {
    #[default]
    List,
    Kanban,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SidebarNoteView {
    #[default]
    Recent,
    Pinned,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DrawingEdge {
    #[default]
    Right,
    Bottom,
    Left,
    Top,
}

fn default_canvas_tool_edges() -> [DrawingEdge; 2] {
    [DrawingEdge::Bottom, DrawingEdge::Right]
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ViewPreferences {
    /// Optional display name. The file path and sync identity stay unchanged.
    #[serde(default)]
    pub project_name: String,
    /// The project's top bar icon. Older projects use the app's default mark.
    #[serde(default)]
    pub project_icon: String,
    /// The apps whose sidebar is hidden.
    #[serde(default)]
    pub sidebar_hidden_apps: Vec<String>,
    #[serde(default)]
    pub auto_hide_sidebar: bool,
    #[serde(default)]
    pub last_opened_canvas: String,
    pub library_view_mode: LibraryViewMode,
    #[serde(default)]
    pub task_view_mode: TaskViewMode,
    #[serde(default = "enabled_by_default")]
    pub show_empty_task_columns: bool,
    #[serde(default)]
    pub task_groups: BTreeMap<String, Vec<String>>,
    pub sidebar_note_view: SidebarNoteView,
    pub pinned_note_ids: Vec<String>,
    #[serde(default)]
    pub pinned_folder_routes: Vec<String>,
    #[serde(default = "enabled_by_default")]
    pub reading_progress: bool,
    #[serde(default = "enabled_by_default")]
    pub table_of_contents: bool,
    #[serde(default = "enabled_by_default")]
    pub show_note_drawing_tools: bool,
    #[serde(default = "enabled_by_default")]
    pub show_calendar_drawing_tools: bool,
    #[serde(default)]
    pub note_drawing_edge: DrawingEdge,
    #[serde(default)]
    pub calendar_drawing_edge: DrawingEdge,
    /// Placement and drawing tools, saved together so a swap is atomic.
    #[serde(default = "default_canvas_tool_edges")]
    pub canvas_tool_edges: [DrawingEdge; 2],
    /// Custom RGB swatches shared by all drawing surfaces in this project.
    #[serde(default)]
    pub saved_drawing_colors: Vec<u32>,
}

fn enabled_by_default() -> bool {
    true
}

impl Default for ViewPreferences {
    fn default() -> Self {
        Self {
            project_name: String::new(),
            project_icon: String::new(),
            sidebar_hidden_apps: Vec::new(),
            auto_hide_sidebar: false,
            last_opened_canvas: String::new(),
            library_view_mode: LibraryViewMode::default(),
            task_view_mode: TaskViewMode::default(),
            show_empty_task_columns: enabled_by_default(),
            task_groups: BTreeMap::new(),
            sidebar_note_view: SidebarNoteView::default(),
            pinned_note_ids: Vec::new(),
            pinned_folder_routes: Vec::new(),
            reading_progress: enabled_by_default(),
            table_of_contents: enabled_by_default(),
            show_note_drawing_tools: enabled_by_default(),
            show_calendar_drawing_tools: enabled_by_default(),
            note_drawing_edge: DrawingEdge::default(),
            calendar_drawing_edge: DrawingEdge::default(),
            canvas_tool_edges: default_canvas_tool_edges(),
            saved_drawing_colors: Vec::new(),
        }
    }
}

#[derive(Debug)]
pub enum UpdateViewPreference {
    ProjectName(String),
    ProjectIcon(String),
    LastOpenedCanvas(String),
    ToggleAppSidebar(String),
    ToggleAutoHideSidebar,
    ToggleReadingProgress,
    ToggleTableOfContents,
    ToggleNoteDrawingTools,
    ToggleCalendarDrawingTools,
    NoteDrawingEdge(DrawingEdge),
    CalendarDrawingEdge(DrawingEdge),
    CanvasToolEdges([DrawingEdge; 2]),
    DrawingColor { color: u32, saved: bool },
    LibraryMode(LibraryViewMode),
    TaskMode(TaskViewMode),
    ToggleEmptyTaskColumns,
    AddTaskGroup { workspace: String, name: String },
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
    let next = match update {
        UpdateViewPreference::AddTaskGroup { workspace, name } => {
            let name = name.trim();
            ensure!(
                !name.is_empty() && !workspace.is_empty(),
                "A task group needs a name and a workspace"
            );
            let mut names = current
                .task_groups
                .get(&workspace)
                .cloned()
                .unwrap_or_default();
            let normalized = name.to_lowercase();
            if names
                .iter()
                .any(|existing| existing.to_lowercase() == normalized)
            {
                return Ok(current);
            }
            names.push(name.to_owned());
            replace_setting(
                &source,
                "[task_groups]",
                &workspace,
                &serde_json::to_string(&names)?,
            )?
        }
        update => {
            let (key, value) = top_level_update(current, update)?;
            replace_setting(&source, "", key, &value)?
        }
    };
    publish(library, &source, &next)
}

fn top_level_update(
    current: ViewPreferences,
    update: UpdateViewPreference,
) -> Result<(&'static str, String)> {
    let (key, value) = match update {
        UpdateViewPreference::ProjectName(name) => {
            ("project_name", serde_json::to_string(name.trim())?)
        }
        UpdateViewPreference::ProjectIcon(icon) => ("project_icon", serde_json::to_string(&icon)?),
        UpdateViewPreference::LastOpenedCanvas(path) => {
            ("last_opened_canvas", serde_json::to_string(&path)?)
        }
        UpdateViewPreference::ToggleAppSidebar(app) => (
            "sidebar_hidden_apps",
            toggle_pin(current.sidebar_hidden_apps, app)?,
        ),
        UpdateViewPreference::ToggleAutoHideSidebar => (
            "auto_hide_sidebar",
            serde_json::to_string(&!current.auto_hide_sidebar)?,
        ),
        UpdateViewPreference::ToggleReadingProgress => (
            "reading_progress",
            serde_json::to_string(&!current.reading_progress)?,
        ),
        UpdateViewPreference::ToggleTableOfContents => (
            "table_of_contents",
            serde_json::to_string(&!current.table_of_contents)?,
        ),
        UpdateViewPreference::ToggleNoteDrawingTools => (
            "show_note_drawing_tools",
            serde_json::to_string(&!current.show_note_drawing_tools)?,
        ),
        UpdateViewPreference::ToggleCalendarDrawingTools => (
            "show_calendar_drawing_tools",
            serde_json::to_string(&!current.show_calendar_drawing_tools)?,
        ),
        UpdateViewPreference::NoteDrawingEdge(edge) => {
            ("note_drawing_edge", serde_json::to_string(&edge)?)
        }
        UpdateViewPreference::CalendarDrawingEdge(edge) => {
            ("calendar_drawing_edge", serde_json::to_string(&edge)?)
        }
        UpdateViewPreference::CanvasToolEdges(edges) => {
            ensure!(edges[0] != edges[1], "Canvas toolbars need separate edges");
            ("canvas_tool_edges", serde_json::to_string(&edges)?)
        }
        UpdateViewPreference::DrawingColor { color, saved } => {
            ensure!(color <= 0xffffff, "Invalid drawing color");
            let mut colors = current.saved_drawing_colors;
            colors.retain(|&entry| entry != color);
            if saved {
                colors.insert(0, color);
            }
            ("saved_drawing_colors", serde_json::to_string(&colors)?)
        }
        UpdateViewPreference::LibraryMode(mode) => {
            ("library_view_mode", serde_json::to_string(&mode)?)
        }
        UpdateViewPreference::TaskMode(mode) => ("task_view_mode", serde_json::to_string(&mode)?),
        UpdateViewPreference::ToggleEmptyTaskColumns => (
            "show_empty_task_columns",
            serde_json::to_string(&!current.show_empty_task_columns)?,
        ),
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
        UpdateViewPreference::AddTaskGroup { .. } => {
            unreachable!("task groups use a separate table")
        }
    };
    Ok((key, value))
}

fn replace_setting(source: &str, section: &str, key: &str, value: &str) -> Result<String> {
    let encoded = if section.is_empty() {
        Cow::Borrowed(key)
    } else {
        Cow::Owned(serde_json::to_string(key)?)
    };
    let updated = format!("{encoded} = {value}");
    let mut next = String::with_capacity(source.len() + updated.len());
    let mut found = false;
    let mut current_section = "";
    for line in source.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            if current_section == section && !found {
                next.push_str(&updated);
                next.push_str(if line.ends_with("\r\n") { "\r\n" } else { "\n" });
                found = true;
            }
            current_section = trimmed;
        }
        if current_section == section && assignment(line).is_some_and(|(name, _)| name == key) {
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
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        if !section.is_empty() && current_section != section {
            next.push_str(section);
            next.push('\n');
        }
        next.push_str(&updated);
        next.push('\n');
    }
    Ok(next)
}

fn publish(library: &Path, source: &str, next: &str) -> Result<ViewPreferences> {
    let preferences = parse(next)?;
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
    // Read known settings and preserve the other sections verbatim.
    let mut fields = serde_json::Map::new();
    let mut groups = serde_json::Map::new();
    let mut section = "";
    for line in source.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            section = line;
            continue;
        }
        if section == "[task_groups]" {
            let (workspace, value) = assignment(line).context("invalid Castle task groups")?;
            let names = serde_json::from_str(value).context("invalid Castle task group names")?;
            ensure!(
                groups.insert(workspace.into_owned(), names).is_none(),
                "duplicate Castle task group workspace"
            );
            continue;
        }
        if !section.is_empty() {
            continue;
        }
        let (key, value) = assignment(line).context("invalid Castle settings assignment")?;
        if matches!(
            key.as_ref(),
            "schema_version"
                | "project_name"
                | "project_icon"
                | "sidebar_collapsed"
                | "auto_hide_sidebar"
                | "sidebar_hidden_apps"
                | "last_opened_canvas"
                | "library_view_mode"
                | "task_view_mode"
                | "show_empty_task_columns"
                | "sidebar_note_view"
                | "pinned_note_ids"
                | "pinned_folder_routes"
                | "reading_progress"
                | "table_of_contents"
                | "show_note_drawing_tools"
                | "show_calendar_drawing_tools"
                | "note_drawing_edge"
                | "calendar_drawing_edge"
                | "canvas_tool_edges"
                | "saved_drawing_colors"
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
    // One switch used to hide the sidebar everywhere.
    let collapsed = fields.remove("sidebar_collapsed") == Some(Value::Bool(true));
    if collapsed && !fields.contains_key("sidebar_hidden_apps") {
        fields.insert("sidebar_hidden_apps".into(), SIDEBAR_APPS.into());
    }
    fields.insert("task_groups".into(), Value::Object(groups));
    let mut preferences: ViewPreferences =
        serde_json::from_value(Value::Object(fields)).context("invalid Castle view settings")?;
    if preferences.canvas_tool_edges[0] == preferences.canvas_tool_edges[1] {
        preferences.canvas_tool_edges = default_canvas_tool_edges();
    }
    let mut colors = HashSet::new();
    preferences
        .saved_drawing_colors
        .retain(|&color| color <= 0xffffff && colors.insert(color));
    for entries in [
        &mut preferences.sidebar_hidden_apps,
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
    fn canvas_toolbars_remember_distinct_edges_in_one_project() {
        use DrawingEdge::*;
        use UpdateViewPreference::CanvasToolEdges;
        let project = tempfile::tempdir().unwrap();
        let path = project.path();
        let older = DEFAULT_SETTINGS.replace("canvas_tool_edges = [\"bottom\", \"right\"]\n", "");
        assert_eq!(parse(&older).unwrap().canvas_tool_edges, [Bottom, Right]);
        update(path, CanvasToolEdges([Right, Bottom])).unwrap();
        assert!(update(path, CanvasToolEdges([Left, Left])).is_err());
        assert_eq!(read(path).unwrap().canvas_tool_edges, [Right, Bottom]);
        assert_eq!(
            read(tempfile::tempdir().unwrap().path())
                .unwrap()
                .canvas_tool_edges,
            [Bottom, Right]
        );
    }

    #[test]
    fn saved_drawing_colors_survive_reopening_and_can_be_removed_individually() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path();
        let save = |color, saved| update(path, UpdateViewPreference::DrawingColor { color, saved });
        for color in [0x00aa11, 0x2157bb, 0x2157bb] {
            save(color, true).unwrap();
        }
        assert_eq!(
            read(path).unwrap().saved_drawing_colors,
            [0x2157bb, 0x00aa11]
        );
        save(0x2157bb, false).unwrap();
        assert!(save(0x1000000, true).is_err());
        assert_eq!(read(path).unwrap().saved_drawing_colors, [0x00aa11]);
        assert!(
            read(tempfile::tempdir().unwrap().path())
                .unwrap()
                .saved_drawing_colors
                .is_empty()
        );
    }

    #[test]
    fn drawing_tools_default_to_the_right_and_remember_each_views_edge_while_hidden() {
        use DrawingEdge::*;
        use UpdateViewPreference::*;
        let project = tempfile::tempdir().unwrap();
        let path = project.path();
        let settings = path.join(".castle/settings.toml");
        fs::create_dir(settings.parent().unwrap()).unwrap();
        let older = DEFAULT_SETTINGS
            .lines()
            .filter(|line| !line.contains("drawing"))
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(&settings, older).unwrap();
        let prefs = read(path).unwrap();
        assert!(prefs.show_note_drawing_tools && prefs.show_calendar_drawing_tools);
        assert!(prefs.saved_drawing_colors.is_empty());
        assert_eq!(
            (prefs.note_drawing_edge, prefs.calendar_drawing_edge),
            (Right, Right)
        );
        update(path, NoteDrawingEdge(Left)).unwrap();
        update(path, ToggleNoteDrawingTools).unwrap();
        update(path, CalendarDrawingEdge(Bottom)).unwrap();
        let prefs = read(path).unwrap();
        assert!(!prefs.show_note_drawing_tools && prefs.show_calendar_drawing_tools);
        assert_eq!(
            (prefs.note_drawing_edge, prefs.calendar_drawing_edge),
            (Left, Bottom)
        );
        update(path, ToggleCalendarDrawingTools).unwrap();
        update(path, ToggleNoteDrawingTools).unwrap();
        let prefs = read(path).unwrap();
        assert!(prefs.show_note_drawing_tools && !prefs.show_calendar_drawing_tools);
        assert_eq!(
            (prefs.note_drawing_edge, prefs.calendar_drawing_edge),
            (Left, Bottom)
        );
    }

    #[test]
    fn project_display_name_can_be_saved_and_reset() {
        let project = tempfile::tempdir().unwrap();
        for name in ["  Castle Notes  ", ""] {
            update(
                project.path(),
                UpdateViewPreference::ProjectName(name.into()),
            )
            .unwrap();
            assert_eq!(read(project.path()).unwrap().project_name, name.trim());
        }
    }

    #[test]
    fn project_icon_is_optional_and_saved_per_library() {
        let project = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        assert!(read(project.path()).unwrap().project_icon.is_empty());
        for icon in ["heart", "book"] {
            update(
                project.path(),
                UpdateViewPreference::ProjectIcon(icon.into()),
            )
            .unwrap();
            assert_eq!(read(project.path()).unwrap().project_icon, icon);
            assert!(read(other.path()).unwrap().project_icon.is_empty());
        }
    }

    #[test]
    fn reopens_the_last_managed_canvas_for_each_library() {
        let library = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let path = "design/Board.canvas";
        update(
            library.path(),
            UpdateViewPreference::LastOpenedCanvas(path.into()),
        )
        .unwrap();
        assert_eq!(read(library.path()).unwrap().last_opened_canvas, path);
        assert!(read(other.path()).unwrap().last_opened_canvas.is_empty());
    }

    #[test]
    fn empty_task_columns_default_to_visible_and_toggle_per_project() {
        let library = tempfile::tempdir().unwrap();
        let settings = library.path().join(".castle/settings.toml");
        fs::create_dir(settings.parent().unwrap()).unwrap();
        fs::write(
            &settings,
            DEFAULT_SETTINGS.replace("show_empty_task_columns = true\n", ""),
        )
        .unwrap();
        assert!(read(library.path()).unwrap().show_empty_task_columns);
        for expected in [false, true] {
            update(library.path(), UpdateViewPreference::ToggleEmptyTaskColumns).unwrap();
            assert_eq!(
                read(library.path()).unwrap().show_empty_task_columns,
                expected
            );
        }
    }

    #[test]
    fn task_group_and_view_settings_round_trip_without_rewriting_other_tables() {
        let library = tempfile::tempdir().unwrap();
        let settings = library.path().join(".castle/settings.toml");
        fs::create_dir(settings.parent().unwrap()).unwrap();
        fs::write(&settings, format!("{DEFAULT_SETTINGS}\"personal\" = [\"Ideas\"]\n\"project/a\" = [\"Review\"]\n\n[other]\nkey = true\n")).unwrap();
        assert_eq!(
            read(library.path()).unwrap().task_groups["personal"],
            ["Ideas"]
        );
        let preferences = update(
            library.path(),
            UpdateViewPreference::TaskMode(TaskViewMode::Kanban),
        )
        .unwrap();
        assert_eq!(preferences.task_view_mode, TaskViewMode::Kanban);
        let add = |name: &str| {
            update(
                library.path(),
                UpdateViewPreference::AddTaskGroup {
                    workspace: "personal".into(),
                    name: name.into(),
                },
            )
            .unwrap()
        };
        assert_eq!(
            add(" Planning ").task_groups["personal"],
            ["Ideas", "Planning"]
        );
        let written = fs::read_to_string(&settings).unwrap();
        assert_eq!(
            add("planning").task_groups["personal"],
            ["Ideas", "Planning"]
        );
        assert_eq!(fs::read_to_string(&settings).unwrap(), written);
        assert!(written.contains("\"project/a\" = [\"Review\"]\n\n[other]\nkey = true\n"));
        let without_groups = written.split("[task_groups]").next().unwrap();
        fs::write(&settings, without_groups).unwrap();
        assert_eq!(add("Inbox").task_groups["personal"], ["Inbox"]);
    }

    #[test]
    fn reads_and_updates_electron_settings_without_rewriting_unrelated_values() {
        let library = tempfile::tempdir().unwrap();
        let file = library.path().join(".castle/settings.toml");
        assert_eq!(read(library.path()).unwrap(), ViewPreferences::default());
        update(
            library.path(),
            UpdateViewPreference::ToggleAppSidebar("library".into()),
        )
        .unwrap();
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
        assert_eq!(after.sidebar_hidden_apps, ["library"]);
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
        assert!(
            update(
                library.path(),
                UpdateViewPreference::ToggleAppSidebar("library".into())
            )
            .is_err()
        );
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
    fn hides_the_sidebar_of_one_app_without_affecting_the_others() {
        let library = tempfile::tempdir().unwrap();
        let toggle = |app: &str| {
            update(
                library.path(),
                UpdateViewPreference::ToggleAppSidebar(app.into()),
            )
            .unwrap()
            .sidebar_hidden_apps
        };
        assert_eq!(toggle("canvas"), ["canvas"]);
        assert_eq!(toggle("tasks"), ["canvas", "tasks"]);
        assert_eq!(toggle("canvas"), ["tasks"]);
        assert_eq!(read(library.path()).unwrap().sidebar_hidden_apps, ["tasks"]);
    }

    #[test]
    fn a_collapsed_sidebar_from_older_settings_starts_hidden_in_every_app() {
        let library = tempfile::tempdir().unwrap();
        let directory = library.path().join(".castle");
        fs::create_dir(&directory).unwrap();
        let path = directory.join("settings.toml");
        let source = DEFAULT_SETTINGS.replace(
            "sidebar_hidden_apps = []",
            "sidebar_collapsed = true\nhidden_navigation_tabs = [\"canvas\"]",
        );
        fs::write(&path, &source).unwrap();
        assert_eq!(
            read(library.path()).unwrap().sidebar_hidden_apps,
            SIDEBAR_APPS
        );
        let preferences = update(
            library.path(),
            UpdateViewPreference::ToggleAppSidebar("library".into()),
        )
        .unwrap();
        assert_eq!(
            preferences.sidebar_hidden_apps,
            ["people", "tasks", "calendar", "canvas", "code"]
        );
        assert_eq!(read(library.path()).unwrap(), preferences);

        fs::write(
            &path,
            source.replace("collapsed = true", "collapsed = false"),
        )
        .unwrap();
        assert!(read(library.path()).unwrap().sidebar_hidden_apps.is_empty());
    }

    #[test]
    fn auto_hide_leaves_other_settings_as_written() {
        let library = tempfile::tempdir().unwrap();
        let preferences =
            update(library.path(), UpdateViewPreference::ToggleAutoHideSidebar).unwrap();
        assert!(preferences.auto_hide_sidebar);
        assert_eq!(
            fs::read_to_string(library.path().join(".castle/settings.toml")).unwrap(),
            DEFAULT_SETTINGS.replace("auto_hide_sidebar = false", "auto_hide_sidebar = true")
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
        assert!(
            update(
                library.path(),
                UpdateViewPreference::ToggleAppSidebar("library".into())
            )
            .is_err()
        );
        assert_eq!(fs::read_to_string(settings).unwrap(), DEFAULT_SETTINGS);
    }
}

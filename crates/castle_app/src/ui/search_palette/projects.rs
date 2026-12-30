//! The palette's second step, which lists recent projects and the other ways
//! to open one.

use std::path::{Path, PathBuf};

use castle_runtime::normalize_search_text;
use gpui::{Context, Entity, Focusable, Window, prelude::*};
use gpui_kit::component::input::{InputEvent, InputState};

use super::{
    commands::PaletteAction,
    results::{PaletteTarget, ResultRow},
};
use crate::ui::CastleApp;

pub(super) const PROJECT_PROMPT: &str = "Find a project";

pub(super) struct ProjectStep {
    pub(super) input: Entity<InputState>,
    /// Available projects, most recent first, with the open one last.
    projects: Vec<Project>,
}

struct Project {
    path: PathBuf,
    name: String,
    folder: String,
    current: bool,
}

impl ProjectStep {
    fn rows(&self, query: &str) -> Vec<ResultRow> {
        let query = normalize_search_text(query);
        self.projects
            .iter()
            .filter(|project| {
                let text = normalize_search_text(&format!("{} {}", project.name, project.folder));
                query.split_whitespace().all(|word| text.contains(word))
            })
            .map(|project| ResultRow {
                label: project.name.clone(),
                detail: project.folder.clone(),
                about: if project.current { "Current" } else { "" }.into(),
                tone: None,
                target: PaletteTarget::Project {
                    path: project.path.clone(),
                    current: project.current,
                },
            })
            .collect()
    }
}

impl CastleApp {
    pub(super) fn open_project_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self
            .library_state
            .snapshot()
            .and_then(|library| library.project_path.canonicalize().ok());
        let home = std::env::home_dir();
        let mut projects = self
            .recent_libraries
            .iter()
            .filter(|library| library.available)
            .map(|library| Project {
                name: library.name.clone(),
                folder: folder_label(&library.path, home.as_deref()),
                // The registry stores canonical paths.
                current: open.as_ref() == Some(&library.path),
                path: library.path.clone(),
            })
            .collect::<Vec<_>>();
        projects.sort_by_key(|project| project.current);

        let Some(palette) = &mut self.search_palette else {
            return;
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(PROJECT_PROMPT));
        cx.subscribe(&input, |this, input, event, cx| {
            if matches!(event, InputEvent::Change)
                && this
                    .search_palette
                    .as_ref()
                    .and_then(|palette| palette.projects.as_ref())
                    .is_some_and(|step| step.input == input)
            {
                this.refresh_project_rows(cx);
            }
        })
        .detach();
        window.focus(&input.focus_handle(cx), cx);
        // Drop search results that are still on their way.
        palette.revision += 1;
        palette.pending = false;
        palette.show_progress = false;
        palette.projects = Some(ProjectStep { input, projects });
        self.refresh_project_rows(cx);
    }

    pub(super) fn refresh_project_rows(&mut self, cx: &mut Context<Self>) {
        let Some(step) = self
            .search_palette
            .as_ref()
            .and_then(|palette| palette.projects.as_ref())
        else {
            return;
        };
        let query = step.input.read(cx).value();
        let mut rows = step.rows(&query);
        rows.extend(self.matching_action_rows(
            vec![
                PaletteAction::OpenProject,
                PaletteAction::NewProject,
                PaletteAction::ProjectOptions,
            ],
            query.trim(),
        ));
        // Start on something other than the project that is already open.
        let first = rows
            .iter()
            .find(|row| !matches!(row.target, PaletteTarget::Project { current: true, .. }))
            .map(|row| row.target.clone());
        if let Some(palette) = &mut self.search_palette {
            palette.replace_rows(rows, first);
            palette.scroll.scroll_to_item(palette.selection);
        }
        cx.notify();
    }

    /// Returns to the search that led to the project list. False if the list
    /// isn't showing.
    pub(in crate::ui) fn leave_project_step(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(palette) = &mut self.search_palette else {
            return false;
        };
        if palette.projects.take().is_none() {
            return false;
        }
        palette.rows.clear();
        palette.preferred = Some(PaletteTarget::Action(PaletteAction::SwitchProject));
        window.focus(&palette.input.focus_handle(cx), cx);
        self.refresh_palette_search(cx);
        true
    }
}

/// The folder holding a project, with the home folder shortened to "~".
fn folder_label(project: &Path, home: Option<&Path>) -> String {
    let folder = project.parent().unwrap_or(project);
    match home.and_then(|home| folder.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => folder.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_folders_are_shown_relative_to_home() {
        let home = Path::new("/Users/sam");
        for (project, expected) in [
            ("/Users/sam/Work.castle", "~"),
            ("/Users/sam/Documents/Work.castle", "~/Documents"),
            ("/Users/samantha/Work.castle", "/Users/samantha"),
            ("/Volumes/Disk/Work.castle", "/Volumes/Disk"),
        ] {
            assert_eq!(folder_label(Path::new(project), Some(home)), expected);
        }
    }
}

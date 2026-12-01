use std::collections::HashSet;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::TaskDropEdge;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TaskProjectFolder {
    pub id: String,
    pub title: String,
    pub project_ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskProjectTab {
    Project(String),
    Folder(String),
}

pub enum TaskProjectChange {
    CreateFolder {
        title: String,
        project_ids: Vec<String>,
    },
    RenameFolder {
        id: String,
        title: String,
    },
    RemoveFolder {
        id: String,
    },
    Move {
        item: TaskProjectTab,
        target: TaskProjectTab,
        edge: TaskDropEdge,
    },
}

pub fn ordered_task_project_ids<'a>(projects: &[&'a str], order: &[String]) -> Vec<&'a str> {
    let known: HashSet<_> = projects.iter().copied().collect();
    let mut seen = HashSet::new();
    order
        .iter()
        .filter_map(|id| known.get(id.as_str()).copied())
        .chain(projects.iter().copied())
        .filter(|id| seen.insert(*id))
        .collect()
}

pub(super) fn apply_change(
    folders: &mut Vec<TaskProjectFolder>,
    order: &mut Vec<String>,
    projects: &[&str],
    change: TaskProjectChange,
) -> Result<()> {
    match change {
        TaskProjectChange::CreateFolder {
            title,
            mut project_ids,
        } => {
            let title = title.trim();
            validate_title(title)?;
            let mut seen = HashSet::new();
            project_ids.retain(|id| projects.contains(&id.as_str()) && seen.insert(id.clone()));
            ensure!(
                !project_ids.is_empty(),
                "Select at least one available project."
            );
            let id = folder_id(title, folders);
            for folder in folders.iter_mut() {
                folder.project_ids.retain(|id| !seen.contains(id));
            }
            folders.retain(|folder| !folder.project_ids.is_empty());
            // Electron accepts at most 200 project folders in the shared settings.
            ensure!(
                folders.len() < 200,
                "The library has reached its project folder limit."
            );
            folders.push(TaskProjectFolder {
                id,
                title: title.to_owned(),
                project_ids,
            });
        }
        TaskProjectChange::RenameFolder { id, title } => {
            let title = title.trim();
            validate_title(title)?;
            let folder = folders
                .iter_mut()
                .find(|folder| folder.id == id)
                .context("The project folder is unavailable.")?;
            folder.title = title.to_owned();
        }
        TaskProjectChange::RemoveFolder { id } => folders.retain(|folder| folder.id != id),
        TaskProjectChange::Move { item, target, edge } => {
            if item == target {
                return Ok(());
            }
            match (item, target) {
                (TaskProjectTab::Project(id), TaskProjectTab::Project(target)) => {
                    validate_projects(projects, [&id, &target])?;
                    if let Some(folder) = folders
                        .iter()
                        .position(|folder| folder.project_ids.contains(&target))
                    {
                        remove_membership(folders, &id);
                        insert_relative(&mut folders[folder].project_ids, id, &target, edge);
                        folders.retain(|folder| !folder.project_ids.is_empty());
                    } else if !folders
                        .iter()
                        .any(|folder| folder.project_ids.contains(&id))
                    {
                        *order = ordered_task_project_ids(projects, order)
                            .into_iter()
                            .map(str::to_owned)
                            .collect();
                        insert_relative(order, id, &target, edge);
                    }
                }
                (TaskProjectTab::Project(id), TaskProjectTab::Folder(target)) => {
                    validate_projects(projects, [&id])?;
                    let folder = folders
                        .iter()
                        .position(|folder| folder.id == target)
                        .context("The destination project folder is unavailable.")?;
                    remove_membership(folders, &id);
                    folders[folder].project_ids.push(id);
                    folders.retain(|folder| !folder.project_ids.is_empty());
                }
                (TaskProjectTab::Folder(id), TaskProjectTab::Folder(target)) => {
                    let from = folders
                        .iter()
                        .position(|folder| folder.id == id)
                        .context("The project folder is unavailable.")?;
                    let to = folders
                        .iter()
                        .position(|folder| folder.id == target)
                        .context("The destination project folder is unavailable.")?;
                    let folder = folders.remove(from);
                    let index =
                        to - usize::from(from < to) + usize::from(edge == TaskDropEdge::After);
                    folders.insert(index, folder);
                }
                (TaskProjectTab::Folder(_), TaskProjectTab::Project(_)) => {}
            }
        }
    }
    Ok(())
}

fn insert_relative(ids: &mut Vec<String>, id: String, target: &str, edge: TaskDropEdge) {
    ids.retain(|existing| existing != &id);
    if let Some(index) = ids.iter().position(|value| value == target) {
        ids.insert(index + usize::from(edge == TaskDropEdge::After), id);
    }
}

fn remove_membership(folders: &mut [TaskProjectFolder], id: &str) {
    for folder in folders {
        folder.project_ids.retain(|existing| existing != id);
    }
}

fn validate_projects<'a>(
    projects: &[&str],
    ids: impl IntoIterator<Item = &'a String>,
) -> Result<()> {
    ensure!(
        ids.into_iter().all(|id| projects.contains(&id.as_str())),
        "The project is unavailable."
    );
    Ok(())
}

fn validate_title(title: &str) -> Result<()> {
    ensure!(
        !title.is_empty() && title.encode_utf16().count() <= 512,
        "Enter a project folder name of at most 512 characters."
    );
    Ok(())
}

fn folder_id(title: &str, folders: &[TaskProjectFolder]) -> String {
    let lowercase = title.to_lowercase();
    let slug = lowercase
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("_");
    let stem = if slug.is_empty() { "projects" } else { &slug };
    // Leave room for the prefix and a duplicate-name suffix in Electron's 512-unit ID.
    let mut units = 0;
    let slug: String = stem
        .chars()
        .take_while(|character| {
            units += character.len_utf16();
            units <= 480
        })
        .collect();
    (1..)
        .map(|index| {
            if index == 1 {
                format!("task_folder_{slug}")
            } else {
                format!("task_folder_{slug}_{index}")
            }
        })
        .find(|id| !folders.iter().any(|folder| folder.id == *id))
        .expect("available project folder ID")
}

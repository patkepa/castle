use std::cmp::Ordering;

use anyhow::{Context, Result, ensure};
use castle_core::locale_compare;

use crate::{Task, TaskStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskDropEdge {
    Before,
    After,
}

#[derive(Clone, Debug)]
pub enum TaskMoveTarget {
    Start(TaskStatus),
    End(TaskStatus),
    Relative { task_id: String, edge: TaskDropEdge },
}

pub fn compare_task_order(left: &Task, right: &Task) -> Ordering {
    let rank = |order: f64| if order > 0. { order } else { f64::INFINITY };
    rank(left.sort_order)
        .total_cmp(&rank(right.sort_order))
        .then_with(|| locale_compare(&left.title, &right.title))
}

pub(super) fn resolve_move(
    tasks: &[Task],
    moved_id: &str,
    target: &TaskMoveTarget,
) -> Result<Option<(TaskStatus, f64)>> {
    let moved = tasks
        .iter()
        .find(|task| task.id == moved_id)
        .context("Castle could not find the task to move.")?;
    let moved_project = project_id(moved);
    let status = match target {
        TaskMoveTarget::Start(status) | TaskMoveTarget::End(status) => *status,
        TaskMoveTarget::Relative { task_id, .. } => {
            if task_id == moved_id {
                return Ok(None);
            }
            let anchor = tasks
                .iter()
                .find(|task| task.id == *task_id)
                .context("The destination task is unavailable.")?;
            ensure!(
                project_id(anchor) == moved_project,
                "The destination task is in another workspace."
            );
            anchor.status
        }
    };
    let mut candidates = tasks
        .iter()
        .filter(|task| {
            task.id != moved_id && task.status == status && project_id(task) == moved_project
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|left, right| compare_task_order(left, right));
    let position = match target {
        TaskMoveTarget::Start(_) => 0,
        TaskMoveTarget::End(_) => candidates.len(),
        TaskMoveTarget::Relative { task_id, edge } => {
            let index = candidates
                .iter()
                .position(|task| task.id == *task_id)
                .context("The destination task is unavailable.")?;
            index + usize::from(*edge == TaskDropEdge::After)
        }
    };
    let ranked = |task: &&Task| (task.sort_order > 0.).then_some(task.sort_order);
    let previous = position
        .checked_sub(1)
        .and_then(|index| candidates.get(index))
        .and_then(ranked);
    let next = candidates.get(position).and_then(ranked);
    let order = match (previous, next) {
        (Some(previous), Some(next)) => previous.midpoint(next),
        (Some(previous), None) => previous + 1000.,
        (None, Some(next)) => next / 2.,
        (None, None) => 1000.,
    };
    Ok((moved.status != status || moved.sort_order != order).then_some((status, order)))
}

fn project_id(task: &Task) -> Option<&str> {
    task.project.as_ref().map(|project| project.id.as_str())
}

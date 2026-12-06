import type { TaskRelationKind } from "@castle/contracts";
import type { Task } from "../types";

/** The relations in the order the Add relation menu offers them. */
export const taskRelationKinds: TaskRelationKind[] = [
  "child",
  "parent",
  "blocked_by",
  "blocking",
  "related",
];

/** The heading over a task's relations of one kind. */
export const taskRelationHeadings: Record<TaskRelationKind, string> = {
  parent: "Parent",
  child: "Sub-tasks",
  blocked_by: "Blocked by",
  blocking: "Blocking",
  related: "Related",
};

/** The Add relation menu's item for each kind. */
export const taskRelationMenuLabels: Record<TaskRelationKind, string> = {
  parent: "Parent task…",
  child: "Sub-task…",
  blocked_by: "Blocked by…",
  blocking: "Blocking…",
  related: "Related task…",
};

const inverseRelations: Record<TaskRelationKind, TaskRelationKind> = {
  parent: "child",
  child: "parent",
  blocked_by: "blocking",
  blocking: "blocked_by",
  related: "related",
};

/** The relation as read from the other task's side. */
export function inverseTaskRelation(kind: TaskRelationKind): TaskRelationKind {
  return inverseRelations[kind];
}

/** The ids of the tasks `task` has as `kind`. */
export function relatedTaskIds(task: Task, kind: TaskRelationKind): string[] {
  switch (kind) {
    case "parent":
      return task.parentTaskId ? [task.parentTaskId] : [];
    case "child":
      return task.childTaskIds ?? [];
    case "blocked_by":
      return task.blockedByTaskIds ?? [];
    case "blocking":
      return task.blockingTaskIds ?? [];
    case "related":
      return task.relatedTaskIds ?? [];
  }
}

/** The title of `task`'s parent, if the library has it. */
export function parentTaskTitle(tasks: Task[], task: Task): string | null {
  if (!task.parentTaskId) return null;
  return tasks.find((candidate) => candidate.id === task.parentTaskId)?.title ?? null;
}

/** A short line naming what an unfinished task waits on, if anything. */
export function taskWaitingLabel(tasks: Task[], task: Task): string | null {
  if (!task.waiting) return null;
  const blockers = (task.blockedByTaskIds ?? [])
    .map((id) => tasks.find((candidate) => candidate.id === id))
    .filter((blocker): blocker is Task => Boolean(blocker && blocker.status !== "done"));
  if (blockers.length === 0) return "Waiting";
  if (blockers.length === 1) return `Waiting on ${blockers[0].title}`;
  return `Waiting on ${blockers[0].title} and ${blockers.length - 1} more`;
}

function reaches(
  byId: Map<string, Task>,
  start: string,
  goal: string,
  next: (task: Task) => string[],
) {
  const pending = [start];
  const visited = new Set<string>();
  while (pending.length > 0) {
    const id = pending.pop()!;
    if (id === goal) return true;
    if (visited.has(id)) continue;
    visited.add(id);
    const task = byId.get(id);
    if (task) pending.push(...next(task).filter(Boolean));
  }
  return false;
}

/**
 * Whether relating `task` to `target` as `kind` would close a loop, which
 * the library refuses.
 */
export function wouldCloseTaskLoop(
  tasks: Task[],
  task: Task,
  target: Task,
  kind: TaskRelationKind,
) {
  const byId = new Map(tasks.map((candidate) => [candidate.id, candidate]));
  const parent = (candidate: Task) => [candidate.parentTaskId ?? ""];
  const blockers = (candidate: Task) => candidate.blockedByTaskIds ?? [];
  switch (kind) {
    case "parent":
      return reaches(byId, target.id, task.id, parent);
    case "child":
      return reaches(byId, task.id, target.id, parent);
    case "blocked_by":
      return reaches(byId, target.id, task.id, blockers);
    case "blocking":
      return reaches(byId, task.id, target.id, blockers);
    case "related":
      return false;
  }
}

/**
 * The tasks the picker offers for relating `task` as `kind`: not the task
 * itself, not one it already has that way, and none that would close a
 * loop. Unfinished tasks come first, then by title.
 */
export function taskRelationCandidates(
  tasks: Task[],
  task: Task,
  kind: TaskRelationKind,
  query: string,
  limit = 40,
) {
  const existing = new Set(relatedTaskIds(task, kind));
  const needle = query.trim().toLocaleLowerCase();
  return tasks
    .filter((candidate) =>
      candidate.id !== task.id &&
      !existing.has(candidate.id) &&
      (!needle || candidate.title.toLocaleLowerCase().includes(needle)) &&
      !wouldCloseTaskLoop(tasks, task, candidate, kind)
    )
    .sort((left, right) =>
      Number(left.status === "done") - Number(right.status === "done") ||
      left.title.localeCompare(right.title)
    )
    .slice(0, limit);
}

/** How each task status reads in labels. */
export const taskStatusLabels: Record<Task["status"], string> = {
  todo: "To do",
  in_progress: "In progress",
  blocked: "Blocked",
  done: "Done",
};

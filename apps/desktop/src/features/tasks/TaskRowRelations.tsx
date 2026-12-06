import { Icon } from "@patkepa/kantzen-ui/primitives";
import { createContext, useContext } from "react";
import type { Task } from "../../types";
import { parentTaskTitle, taskWaitingLabel } from "../../lib/taskRelations";

/** Every task in the library, for naming a row's parent and blockers. */
export const TaskLibraryContext = createContext<Task[]>([]);

/**
 * The small lines under a task's title: its parent, what it waits on and,
 * when `checklist` is set, its checklist items as labels.
 */
export function TaskRowRelations({ task, checklist = false }: { task: Task; checklist?: boolean }) {
  const tasks = useContext(TaskLibraryContext);
  const parent = parentTaskTitle(tasks, task);
  const waiting = taskWaitingLabel(tasks, task);
  const items = checklist ? task.subtasks : [];
  if (!parent && !waiting && items.length === 0) return null;
  return (
    <span className="task-row-relations">
      {parent ? (
        <span>
          <Icon icon="diagram-tree" size={11} aria-hidden="true" />
          {parent}
        </span>
      ) : null}
      {waiting ? (
        <span className="is-waiting">
          <Icon icon="time" size={11} aria-hidden="true" />
          {waiting}
        </span>
      ) : null}
      {items.map((item) => (
        <span key={item.id} className={item.completed ? "is-complete" : undefined}>
          <Icon icon={item.completed ? "small-tick" : "circle"} size={11} aria-hidden="true" />
          {item.title}
        </span>
      ))}
    </span>
  );
}

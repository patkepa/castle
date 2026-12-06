import { Icon } from "@patkepa/kantzen-ui/primitives";
import type { Task } from "../../types";
import {
  parentTaskTitle,
  taskStatusLabels as statusLabels,
  taskWaitingLabel,
} from "../../lib/taskRelations";
import type { CanvasNode } from "./jsonCanvas";
import { canvasTaskChecklistLines } from "./canvasTasks";

/**
 * A card for a task note: its status, title and date, its parent and what
 * it waits on, and its checklist items as labels under the title.
 */
export function CanvasTaskCard({
  node,
  task,
  tasks,
}: {
  node: Extract<CanvasNode, { type: "file" }>;
  task: Task;
  tasks: readonly Task[];
}) {
  const parent = parentTaskTitle([...tasks], task);
  const waiting = taskWaitingLabel([...tasks], task);
  const shown = canvasTaskChecklistLines(node.height, task.subtasks.length);
  const hidden = task.subtasks.length - shown;
  const done = task.subtasks.filter((item) => item.completed).length;
  const children = task.childTaskIds ?? [];
  const childrenDone = children.filter((id) =>
    tasks.some((candidate) => candidate.id === id && candidate.status === "done")
  ).length;
  return (
    <div className={`canvas-task-card is-${task.status}${task.waiting ? " is-waiting" : ""}`}>
      <header>
        <Icon
          icon={task.status === "done" ? "tick-circle" : "circle"}
          size={15}
          aria-label={statusLabels[task.status]}
        />
        <strong className={task.status === "done" ? "is-complete" : undefined}>
          {task.title}
        </strong>
        {task.targetDate ? <time dateTime={task.targetDate}>{task.targetDate}</time> : null}
      </header>
      {parent ? (
        <p className="canvas-task-parent">
          <Icon icon="diagram-tree" size={11} aria-hidden="true" />
          {parent}
        </p>
      ) : null}
      {shown > 0 ? (
        <ul>
          {task.subtasks.slice(0, shown).map((item) => (
            <li className={item.completed ? "is-complete" : undefined} key={item.id}>
              <Icon icon={item.completed ? "small-tick" : "circle"} size={11} aria-hidden="true" />
              {item.title}
            </li>
          ))}
          {hidden > 0 ? <li className="canvas-task-more">+{hidden} more</li> : null}
        </ul>
      ) : null}
      <footer>
        {waiting ? (
          <span className="is-waiting">
            <Icon icon="time" size={11} aria-hidden="true" />
            {waiting}
          </span>
        ) : (
          <span>{statusLabels[task.status]}</span>
        )}
        {children.length > 0 ? <span>{childrenDone}/{children.length} sub-tasks</span> : null}
        {task.subtasks.length > 0 ? <span>{done}/{task.subtasks.length}</span> : null}
      </footer>
    </div>
  );
}

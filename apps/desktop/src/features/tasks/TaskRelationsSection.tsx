import type { TaskRelationKind } from "@castle/contracts";
import { Icon, PopoverNext } from "@patkepa/kantzen-ui/primitives";
import type { IconName } from "@patkepa/kantzen-ui/icons";
import { useState, type FormEvent } from "react";
import type { Task } from "../../types";
import {
  relatedTaskIds,
  taskRelationCandidates,
  taskRelationHeadings,
  taskRelationKinds,
  taskRelationMenuLabels,
  taskWaitingLabel,
} from "../../lib/taskRelations";
import { statusLabels } from "./taskPresentation";

const relationIcons: Record<TaskRelationKind, IconName> = {
  parent: "arrow-top-right",
  child: "diagram-tree",
  blocked_by: "time",
  blocking: "arrow-right",
  related: "link",
};

/**
 * A task's relations to other tasks, each kind under its heading, with the
 * Add relation menu and the picker it opens.
 */
export function TaskRelations({
  task,
  tasks,
  canEdit,
  busy,
  onAdd,
  onRemove,
  onCreate,
  onOpen,
}: {
  task: Task;
  tasks: Task[];
  canEdit: boolean;
  busy: boolean;
  onAdd: (task: Task, kind: TaskRelationKind, targetTaskId: string) => Promise<boolean>;
  onRemove: (task: Task, kind: TaskRelationKind, targetTaskId: string) => Promise<boolean>;
  onCreate: (task: Task, kind: TaskRelationKind, title: string) => Promise<Task | null>;
  onOpen: (taskId: string) => void;
}) {
  const [menuOpen, setMenuOpen] = useState(false);
  const [picking, setPicking] = useState<TaskRelationKind | null>(null);
  const [query, setQuery] = useState("");
  const byId = new Map(tasks.map((candidate) => [candidate.id, candidate]));
  const waiting = taskWaitingLabel(tasks, task);
  const candidates = picking ? taskRelationCandidates(tasks, task, picking, query) : [];
  const trimmed = query.trim();
  const exact = candidates.find((candidate) =>
    candidate.title.toLocaleLowerCase() === trimmed.toLocaleLowerCase()
  );

  const closePicker = () => {
    setPicking(null);
    setQuery("");
  };
  const choose = (targetTaskId: string) => {
    if (!picking) return;
    void onAdd(task, picking, targetTaskId).then((saved) => {
      if (saved) closePicker();
    });
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!picking || !trimmed) return;
    if (exact) {
      choose(exact.id);
      return;
    }
    void onCreate(task, picking, trimmed).then((created) => {
      if (created) closePicker();
    });
  };

  return (
    <section className="task-relations" aria-labelledby="task-relations-title">
      <header>
        <h3 id="task-relations-title">Relations</h3>
        {canEdit ? (
          <PopoverNext
            arrow={false}
            captureDismiss
            content={(
              <div className="task-actions-menu" aria-label="Add relation">
                {taskRelationKinds.map((kind) => (
                  <button
                    key={kind}
                    disabled={busy}
                    type="button"
                    onClick={() => {
                      setMenuOpen(false);
                      setQuery("");
                      setPicking(kind);
                    }}
                  >
                    <Icon icon={relationIcons[kind]} size={13} aria-hidden="true" />
                    <span>{taskRelationMenuLabels[kind]}</span>
                  </button>
                ))}
              </div>
            )}
            inheritDarkTheme
            isOpen={menuOpen}
            placement="bottom-end"
            popoverClassName="task-control-popover task-control-popover--actions"
            portalClassName="task-control-popover-portal"
            transitionDuration={0}
            onInteraction={setMenuOpen}
          >
            <button className="task-relations-add" disabled={busy} type="button">
              <Icon icon="small-plus" size={13} aria-hidden="true" />
              Add relation
            </button>
          </PopoverNext>
        ) : null}
      </header>
      {waiting ? (
        <p className="task-relations-waiting">
          <Icon icon="time" size={12} aria-hidden="true" />
          {waiting}
        </p>
      ) : null}
      {taskRelationKinds.map((kind) => {
        const related = relatedTaskIds(task, kind)
          .map((id) => byId.get(id))
          .filter((candidate): candidate is Task => Boolean(candidate));
        if (related.length === 0) return null;
        const done = related.filter((candidate) => candidate.status === "done").length;
        return (
          <div className="task-relations-group" key={kind}>
            <h4>
              {taskRelationHeadings[kind]}
              {kind === "child" ? <span>{done}/{related.length} done</span> : null}
            </h4>
            <ul>
              {related.map((other) => (
                <li
                  className={other.status === "done" ? "is-complete" : undefined}
                  key={other.id}
                >
                  <span className={`task-relations-status is-${other.status}`} aria-hidden="true" />
                  <button
                    className="task-relations-open"
                    title={statusLabels[other.status]}
                    type="button"
                    onClick={() => onOpen(other.id)}
                  >
                    {other.title}
                  </button>
                  {other.waiting ? (
                    <Icon icon="time" size={12} aria-label="Waiting" />
                  ) : null}
                  {canEdit ? (
                    <button
                      aria-label={`Remove ${other.title} from ${taskRelationHeadings[kind]}`}
                      className="task-checklist-remove"
                      disabled={busy}
                      type="button"
                      onClick={() => void onRemove(task, kind, other.id)}
                    >
                      <Icon icon="small-cross" size={13} aria-hidden="true" />
                    </button>
                  ) : null}
                </li>
              ))}
            </ul>
          </div>
        );
      })}
      {picking ? (
        <form className="task-relations-picker" onSubmit={submit}>
          <header>
            <Icon icon={relationIcons[picking]} size={13} aria-hidden="true" />
            <strong>{taskRelationMenuLabels[picking].replace("…", "")}</strong>
            <button type="button" onClick={closePicker}>Cancel</button>
          </header>
          <input
            aria-label="Search tasks or type a new title"
            autoFocus
            disabled={busy}
            placeholder="Search tasks or type a new title"
            value={query}
            onChange={(event) => setQuery(event.currentTarget.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape") closePicker();
            }}
          />
          <ul>
            {trimmed && !exact ? (
              <li>
                <button disabled={busy} type="submit">
                  <Icon icon="small-plus" size={13} aria-hidden="true" />
                  New task “{trimmed}”
                </button>
              </li>
            ) : null}
            {candidates.map((candidate) => (
              <li key={candidate.id}>
                <button
                  className={candidate.status === "done" ? "is-complete" : undefined}
                  disabled={busy}
                  type="button"
                  onClick={() => choose(candidate.id)}
                >
                  <span
                    className={`task-relations-status is-${candidate.status}`}
                    aria-hidden="true"
                  />
                  {candidate.title}
                </button>
              </li>
            ))}
          </ul>
        </form>
      ) : null}
    </section>
  );
}

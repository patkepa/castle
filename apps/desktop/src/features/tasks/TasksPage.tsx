import {TaskCloudConflict} from "../../components/CloudConflictReview";
import { WorkspacePortal } from "@patkepa/kantzen-ui/app-shell";
import { Icon } from "@patkepa/kantzen-ui/primitives";
import { InspectorWorkspace } from "@patkepa/kantzen-ui";
import {
  useCallback,
  useDeferredValue,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { shortcutCatalog, shortcutDisplayText } from "../../keyboard/shortcut_catalog";
import { formatLocalDateKey } from "../../lib/calendarDate";
import { useCastlePlatform } from "../../platform/castle_platform_provider";
import type { Note, Task } from "../../types";
import { TaskBrowser } from "./TaskBrowser";
import { TaskGroups } from "./TaskGroups";
import { TaskForm, TaskInspector } from "./TaskInspector";
import { TaskKanban } from "./TaskKanban";
import { useTaskPageKeyboardNavigation } from "./task_page_keyboard_navigation";
import {
  defaultTaskId,
  filterTasks,
  filterTasksByGroup,
  taskCustomGroupNames,
  taskTagsWithGroup,
  type TaskFilter,
  type TaskGroupFilter,
} from "./taskPresentation";
import {
  TaskViewToggle,
  useTaskViewMode,
  type TaskViewMode,
} from "./TaskViewToggle";
import {
  emptyTaskFormValues,
  useTaskMutations,
  type TaskFormValues,
} from "./useTaskMutations";
import {
  updateCastleUserPreferences,
  useCastleUserPreferences,
} from "../../lib/userPreferences";

import { TaskLibraryContext } from "./TaskRowRelations";
export function TasksPage({
  tasks,
  people,
  onTasksChange,
}: {
  tasks: Task[];
  people: Note[];
  onTasksChange: (tasks: Task[]) => void;
}) {
  const platform = useCastlePlatform();
  const [selectedGroup, setSelectedGroup] = useState<TaskGroupFilter>("all");
  const { taskGroups: customGroups } = useCastleUserPreferences();
  const [filter, setFilter] = useState<TaskFilter>("all");
  const [query, setQuery] = useState("");
  const [viewMode, setViewMode] = useTaskViewMode();
  const [selectedTaskId, setSelectedTaskId] = useState<string | null>(() =>
    defaultTaskId(tasks),
  );
  const [composerOpen, setComposerOpen] = useState(false);
  const searchInputRef = useRef<HTMLInputElement>(null);
  useTaskPageKeyboardNavigation(searchInputRef);

  const now = useMemo(() => new Date(), []);
  const deferredQuery = useDeferredValue(query.trim().toLocaleLowerCase());
  const groupNames = useMemo(
    () => mergeGroupNames(
      Object.values(customGroups).flat(),
      taskCustomGroupNames(tasks),
    ),
    [customGroups, tasks],
  );
  const groupedTasks = useMemo(
    () => filterTasksByGroup(tasks, selectedGroup, now),
    [now, tasks, selectedGroup],
  );
  const visibleTasks = useMemo(
    () => filterTasks(groupedTasks, filter, deferredQuery),
    [deferredQuery, filter, groupedTasks],
  );
  const selectedTask = selectedTaskId === null
    ? null
    : visibleTasks.find((task) => task.id === selectedTaskId) ??
      visibleTasks[0] ??
      null;
  const isFiltered = filter !== "all" || Boolean(query) || selectedGroup !== "all";
  const taskMutations = useTaskMutations({
    tasks,
    people,
    onTasksChange,
  });
  const canOrganize = platform.runtime === "desktop";

  const closeComposer = useCallback(() => {
    if (taskMutations.busyTaskId) return;
    taskMutations.clearError();
    setComposerOpen(false);
  }, [taskMutations]);

  const selectGroup = useCallback((group: TaskGroupFilter) => {
    setSelectedGroup(group);
    setFilter("all");
    setSelectedTaskId(defaultTaskId(filterTasksByGroup(tasks, group, now)));
  }, [now, tasks]);

  const addGroup = useCallback((name: string) => {
    const normalizedName = name.trim();
    if (!normalizedName) return;
    updateCastleUserPreferences((current) => {
      const next = {
        ...current,
        taskGroups: {
          ...current.taskGroups,
          personal: mergeGroupNames(
            current.taskGroups.personal ?? [],
            [normalizedName],
          ),
        },
      };
      return next;
    });
    setSelectedGroup(`custom:${normalizedName}`);
  }, []);

  const clearFilters = useCallback(() => {
    setSelectedGroup("all");
    setFilter("all");
    setQuery("");
  }, []);

  const newTaskDefaults = useMemo(
    () => taskDefaultsForSelection(selectedGroup, now),
    [now, selectedGroup],
  );

  return (
    <TaskLibraryContext.Provider value={tasks}>
    <main className="tasks-page">
      <WorkspacePortal slot="topbar">
        <div className="tasks-topbar">
          <TaskToolbar
            query={query}
            searchInputRef={searchInputRef}
            viewMode={viewMode}
            mutationLabel={taskMutations.mutationLabel}
            onQueryChange={setQuery}
            onViewModeChange={setViewMode}
          />
        </div>
      </WorkspacePortal>

      <header className="sr-only">
        <h1>Tasks</h1>
      </header>

      <InspectorWorkspace
        className={`tasks-workspace tasks-workspace--${viewMode}`}
        ariaLabel="Task planning workspace"
      >
        <TaskGroups
          canManage={canOrganize}
          tasks={tasks}
          customGroups={groupNames}
          selectedGroup={selectedGroup}
          now={now}
          onAddGroup={addGroup}
          onSelectGroup={selectGroup}
        />

        {viewMode === "list" ? (
          <TaskBrowser
            tasks={visibleTasks}
            totalTaskCount={tasks.length}
            selectedTaskId={selectedTask?.id ?? null}
            now={now}
            filtered={isFiltered}
            filter={filter}
            onClearFilters={clearFilters}
            onFilterChange={setFilter}
            onNewTask={() => {
              taskMutations.clearError();
              setComposerOpen(true);
            }}
            onSelectTask={(task) => setSelectedTaskId(task.id)}
            canCreate={taskMutations.canCreate}
            canEdit={taskMutations.canEdit}
            busyTaskId={taskMutations.busyTaskId}
            onMoveTask={taskMutations.moveTask}
            onStatusChange={(task, status) => taskMutations.changeStatus(task, status)}
            onDeleteTask={(task) => {
              if (window.confirm(`Move “${task.title}” to Castle Trash?`)) {
                void taskMutations.deleteTask(task);
              }
            }}
          />
        ) : (
          <TaskKanban
            tasks={visibleTasks}
            totalTaskCount={tasks.length}
            selectedTaskId={selectedTask?.id ?? null}
            now={now}
            filter={filter}
            filtered={isFiltered}
            onClearFilters={clearFilters}
            onFilterChange={setFilter}
            onNewTask={() => {
              taskMutations.clearError();
              setComposerOpen(true);
            }}
            onSelectTask={(task) => setSelectedTaskId(task.id)}
            canCreate={taskMutations.canCreate}
            canEdit={taskMutations.canEdit}
            busyTaskId={taskMutations.busyTaskId}
            onMoveTask={taskMutations.moveTask}
            onStatusChange={(task, status) => taskMutations.changeStatus(task, status)}
            onDeleteTask={(task) => {
              if (window.confirm(`Move “${task.title}” to Castle Trash?`)) {
                void taskMutations.deleteTask(task);
              }
            }}
          />
        )}

        {platform.desktopServices && selectedTask && <TaskCloudConflict key={selectedTask.id} services={platform.desktopServices} task={selectedTask.id}/>}
        <TaskInspector
          key={selectedTask?.id ?? "empty-task"}
          task={selectedTask}
          people={people}
          groups={groupNames}
          canEdit={taskMutations.canEdit}
          canDelete={taskMutations.canDelete}
          busy={taskMutations.busyTaskId === selectedTask?.id}
          error={taskMutations.error}
          onClose={() => setSelectedTaskId(null)}
          onClearError={taskMutations.clearError}
          onSave={taskMutations.saveTask}
          onStatusChange={taskMutations.changeStatus}
          onToggleSubtask={taskMutations.toggleSubtask}
          onAddSubtask={taskMutations.addSubtask}
          onRemoveSubtask={taskMutations.removeSubtask}
          tasks={tasks}
          onAddRelation={taskMutations.addRelation}
          onRemoveRelation={taskMutations.removeRelation}
          onCreateRelated={taskMutations.createRelatedTask}
          onOpenTask={(taskId) => {
            if (!visibleTasks.some((candidate) => candidate.id === taskId)) {
              setSelectedGroup("all");
              setFilter("all");
              setQuery("");
            }
            setSelectedTaskId(taskId);
          }}
          onDelete={async (task) => {
            const deleted = await taskMutations.deleteTask(task);
            if (deleted) setSelectedTaskId(null);
            return deleted;
          }}
        />
      </InspectorWorkspace>

      {composerOpen ? (
        <TaskComposerDialog
          busy={Boolean(taskMutations.busyTaskId)}
          onCancel={closeComposer}
        >
          <TaskForm
            busy={Boolean(taskMutations.busyTaskId)}
            error={taskMutations.error}
            initialValues={newTaskDefaults}
            people={people}
            submitLabel="Create task"
            onCancel={closeComposer}
            onSubmit={async (values) => {
              const task = await taskMutations.createTask(values);
              if (!task) return;
              setFilter("all");
              setQuery("");
              setSelectedTaskId(task.id);
              setComposerOpen(false);
            }}
          />
        </TaskComposerDialog>
      ) : null}

      {taskMutations.deletedTask ? (
        <TaskDeletionNotice
          busy={taskMutations.busyTaskId === taskMutations.deletedTask.task.id}
          taskTitle={taskMutations.deletedTask.task.title}
          onDismiss={taskMutations.dismissDeletedTask}
          onRestore={() => void taskMutations.restoreDeletedTask()}
        />
      ) : null}
    </main>
    </TaskLibraryContext.Provider>
  );
}

function TaskToolbar({
  query,
  searchInputRef,
  viewMode,
  mutationLabel,
  onQueryChange,
  onViewModeChange,
}: {
  query: string;
  searchInputRef: RefObject<HTMLInputElement | null>;
  viewMode: TaskViewMode;
  mutationLabel: string;
  onQueryChange: (query: string) => void;
  onViewModeChange: (viewMode: TaskViewMode) => void;
}) {
  return (
    <div className="tasks-toolbar" role="toolbar" aria-label="Task controls">
      {mutationLabel ? (
        <span className="tasks-save-status" role="status">
          <Icon icon="refresh" size={13} aria-hidden="true" />
          {mutationLabel}
        </span>
      ) : null}
      <label className="tasks-search">
        <Icon icon="search" size={15} aria-hidden="true" />
        <span className="sr-only">Search tasks</span>
        <input
          ref={searchInputRef}
          type="search"
          value={query}
          aria-keyshortcuts={shortcutCatalog.tasksSearch.ariaKeyShortcuts}
          placeholder="Search tasks"
          onChange={(event) => onQueryChange(event.target.value)}
        />
        {query ? (
          <button
            type="button"
            aria-label="Clear task search"
            onClick={() => onQueryChange("")}
          >
            <Icon icon="small-cross" size={13} aria-hidden="true" />
          </button>
        ) : (
          <kbd>{shortcutDisplayText("tasksSearch")}</kbd>
        )}
      </label>
      <TaskViewToggle value={viewMode} onChange={onViewModeChange} />
    </div>
  );
}

function TaskDeletionNotice({
  busy,
  taskTitle,
  onDismiss,
  onRestore,
}: {
  busy: boolean;
  taskTitle: string;
  onDismiss: () => void;
  onRestore: () => void;
}) {
  return (
    <aside className="task-deletion-notice" role="status">
      <Icon icon="trash" size={15} aria-hidden="true" />
      <span>
        <strong>Moved to Castle Trash</strong>
        <small>{taskTitle}</small>
      </span>
      <button type="button" disabled={busy} onClick={onRestore}>
        {busy ? "Restoring…" : "Undo"}
      </button>
      <button type="button" aria-label="Dismiss deleted task notice" onClick={onDismiss}>
        <Icon icon="cross" size={13} aria-hidden="true" />
      </button>
    </aside>
  );
}

function TaskComposerDialog({
  busy,
  children,
  onCancel,
}: {
  busy: boolean;
  children: ReactNode;
  onCancel: () => void;
}) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const previousFocusRef = useRef<HTMLElement | null>(null);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    previousFocusRef.current =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    dialog.showModal();

    return () => {
      if (dialog.open) dialog.close();
      previousFocusRef.current?.focus();
    };
  }, []);

  return (
    <dialog
      aria-label="Create task"
      className="task-composer"
      ref={dialogRef}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) onCancel();
      }}
      onClick={(event) => {
        if (!busy && event.target === event.currentTarget) onCancel();
      }}
    >
      {children}
    </dialog>
  );
}

function taskDefaultsForSelection(
  selectedGroup: TaskGroupFilter,
  now: Date,
): TaskFormValues {
  const values = emptyTaskFormValues();
  if (selectedGroup === "today") values.targetDate = formatLocalDateKey(now);
  if (selectedGroup === "completed") values.status = "done";
  if (selectedGroup.startsWith("custom:")) {
    values.tags = taskTagsWithGroup(values.tags, selectedGroup.slice("custom:".length));
  }
  return values;
}

function mergeGroupNames(...groups: string[][]) {
  const names = new Map<string, string>();
  for (const name of groups.flat()) {
    const normalized = name.trim();
    if (normalized) names.set(normalized.toLocaleLowerCase(), normalized);
  }
  return [...names.values()].sort((left, right) => left.localeCompare(right));
}

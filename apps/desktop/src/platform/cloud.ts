export type CloudAction =
  | { action: "connect"; endpoint: string; ticket?: string }
  | { action: "open"; endpoint: string; project: string }
  | { action: "enable"; endpoint: string }
  | { action: "status" | "attachments" | "recover" }
  | { action: "pin"; path: string }
  | { action: "conflicts"; endpoint: string; project: string }
  | {
      action: "resolve";
      endpoint: string;
      project: string;
      conflict: string;
      head: string;
      operation: string;
      use_incoming: boolean;
      rename_to?: string;
    };

export type CloudStatus = {
  enabled: boolean;
  endpoint?: string;
  project?: string;
  pending?: number;
  conflicts?: number;
  taskConflicts?: string[];
  error?: string;
};

export function parseCloudStatus(value: unknown): CloudStatus {
  if (
    !value ||
    typeof value !== "object" ||
    !("enabled" in value) ||
    typeof value.enabled !== "boolean"
  ) {
    throw new Error("Invalid cloud sync status");
  }
  if (!value.enabled) return { enabled: false };
  if (
    !("endpoint" in value) ||
    typeof value.endpoint !== "string" ||
    !("pending" in value) ||
    typeof value.pending !== "number" ||
    !("conflicts" in value) ||
    typeof value.conflicts !== "number"
  ) {
    throw new Error("Incomplete cloud sync status");
  }
  if (!("project" in value) || typeof value.project !== "string")
    throw new Error("Missing project ID");
  return {
    enabled: true,
    project: value.project,
    endpoint: value.endpoint,
    pending: value.pending,
    conflicts: value.conflicts,
    error:
      "error" in value && typeof value.error === "string"
        ? value.error
        : undefined,
    taskConflicts:
      "taskConflicts" in value && Array.isArray(value.taskConflicts)
        ? value.taskConflicts.filter(
            (s: unknown): s is string => typeof s === "string",
          )
        : [],
  };
}

export function parseProjects(value: unknown): { id: string; name: string }[] {
  if (!Array.isArray(value)) throw new Error("Invalid cloud project list");
  return value.map((project: unknown) => {
    if (
      !project ||
      typeof project !== "object" ||
      !("id" in project) ||
      typeof project.id !== "string" ||
      !("name" in project) ||
      typeof project.name !== "string"
    )
      throw new Error("Invalid cloud project");
    return { id: project.id, name: project.name };
  });
}

type Review = {
  recoveryPath?: string;
  task?: string;
  head: string;
  operation: string;
  path: string;
  shared: string;
  incoming: string;
};
function record(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object")
    throw new Error("Invalid conflict response");
  return value as Record<string, unknown>;
}
export function parseReviews(input: unknown): Review[] {
  if (!Array.isArray(input)) throw new Error("Invalid conflict list");
  function describe(entry: unknown) {
    if (entry === null) return "Deleted";
    const e = record(entry);
    const c = record(e.content);
    return String(c.source ?? e.path);
  }
  return input.map((value) => {
    const review = record(value);
    const change = record(record(review.revision).change);
    return {
      task: typeof review.task === "string" ? review.task : undefined,
      recoveryPath:
        typeof review.recovery_path === "string"
          ? review.recovery_path
          : undefined,
      head: String(review.head),
      operation: String(change.operation),
      path: String(
        record(
          change.entry ??
            review.current ??
            record(review.revision).result ?? { path: "Deleted entry" },
        ).path,
      ),
      shared: describe(review.current),
      incoming: describe(change.entry),
    };
  });
}

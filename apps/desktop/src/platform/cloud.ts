export type CloudAction =
  | { action: "connect"; endpoint: string; ticket?: string }
  | { action: "open"; endpoint: string; project: string }
  | { action: "enable"; endpoint: string }
  | { action: "status" };

export type CloudStatus = {
  enabled: boolean;
  endpoint?: string;
  pending?: number;
  conflicts?: number;
};

export function parseCloudStatus(value: unknown): CloudStatus {
  if (!value || typeof value !== "object" || !("enabled" in value) || typeof value.enabled !== "boolean") {
    throw new Error("Invalid cloud sync status");
  }
  if (!value.enabled) return { enabled: false };
  if (!("endpoint" in value) || typeof value.endpoint !== "string" ||
      !("pending" in value) || typeof value.pending !== "number" ||
      !("conflicts" in value) || typeof value.conflicts !== "number") {
    throw new Error("Incomplete cloud sync status");
  }
  return { enabled: true, endpoint: value.endpoint, pending: value.pending, conflicts: value.conflicts };
}

export function parseProjects(value: unknown): {id: string; name: string}[] {
  if (!Array.isArray(value)) throw new Error("Invalid cloud project list");
  return value.map((project: unknown) => {
    if (!project || typeof project !== "object" || !("id" in project) || typeof project.id !== "string" ||
        !("name" in project) || typeof project.name !== "string") throw new Error("Invalid cloud project");
    return { id: project.id, name: project.name };
  });
}

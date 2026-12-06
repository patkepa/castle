import type { TaskRelationKind } from "@castle/contracts";
import type { Task } from "../../types";
import type { CanvasEdge, CanvasNode, JsonCanvas } from "./jsonCanvas";

/** The edge property that marks an arrow as a relation between two tasks. */
export const canvasRelationKey = "castleRelation";

export type CanvasEdgeRelation = "blocks" | "subtask" | "related";

/** The task relation an edge draws, if it draws one. */
export function canvasEdgeRelation(edge: CanvasEdge): CanvasEdgeRelation | null {
  const relation = edge[canvasRelationKey];
  return relation === "blocks" || relation === "subtask" || relation === "related"
    ? relation
    : null;
}

const chromeHeight = 88;
const lineHeight = 19;

/** How many checklist items fit in a task card `height` pixels tall. */
export function canvasTaskChecklistLines(height: number, items: number) {
  const fit = Math.max(0, Math.floor((height - chromeHeight) / lineHeight));
  if (items <= fit) return items;
  return Math.max(0, fit - 1);
}

interface WantedEdge {
  from: string;
  to: string;
  relation: CanvasEdgeRelation;
}

/**
 * The canvas with its relation arrows in step with the tasks its cards show:
 * an arrow for each relation between two task cards, and none for relations
 * that are gone. `null` when nothing changes. Matches the GPUI app's sync.
 */
export function syncCanvasRelationEdges(
  canvas: JsonCanvas,
  taskForNode: (node: CanvasNode) => Task | undefined,
  createId: () => string,
): JsonCanvas | null {
  const first = new Map<string, string>();
  const cards: [string, Task][] = [];
  for (const node of canvas.nodes) {
    const task = taskForNode(node);
    if (!task) continue;
    cards.push([node.id, task]);
    if (!first.has(task.id)) first.set(task.id, node.id);
  }
  const wanted: WantedEdge[] = [];
  for (const [node, task] of cards) {
    if (first.get(task.id) !== node) continue;
    for (const blocker of task.blockedByTaskIds ?? []) {
      const from = first.get(blocker);
      if (from) wanted.push({ from, to: node, relation: "blocks" });
    }
    const parent = task.parentTaskId ? first.get(task.parentTaskId) : undefined;
    if (parent) wanted.push({ from: parent, to: node, relation: "subtask" });
    for (const other of task.relatedTaskIds ?? []) {
      const to = first.get(other);
      if (to && task.id < other) wanted.push({ from: node, to, relation: "related" });
    }
  }
  const same = (edge: CanvasEdge, want: WantedEdge) =>
    canvasEdgeRelation(edge) === want.relation &&
    ((edge.fromNode === want.from && edge.toNode === want.to) ||
      (want.relation === "related" && edge.fromNode === want.to && edge.toNode === want.from));
  const kept = new Set<number>();
  const removed = new Set<string>();
  for (const edge of canvas.edges) {
    if (!canvasEdgeRelation(edge)) continue;
    const index = wanted.findIndex((want, wantIndex) => !kept.has(wantIndex) && same(edge, want));
    if (index < 0) removed.add(edge.id);
    else kept.add(index);
  }
  const added = wanted
    .filter((_, index) => !kept.has(index))
    .map((want) => canvasRelationEdge(createId(), want.from, want.to, want.relation));
  if (removed.size === 0 && added.length === 0) return null;
  return {
    ...canvas,
    edges: [...canvas.edges.filter((edge) => !removed.has(edge.id)), ...added],
  };
}

/** An arrow drawing `relation` from node `from` to node `to`. */
export function canvasRelationEdge(
  id: string,
  from: string,
  to: string,
  relation: CanvasEdgeRelation,
): CanvasEdge {
  return {
    id,
    fromNode: from,
    fromEnd: "none",
    toNode: to,
    toEnd: relation === "related" ? "none" : "arrow",
    ...(relation === "blocks" ? { color: "2" as const } : {}),
    [canvasRelationKey]: relation,
  };
}

/**
 * The task relation an arrow from the first task to the second stands for,
 * read from the first task's side.
 */
export function canvasRelationKind(relation: CanvasEdgeRelation): TaskRelationKind {
  return relation === "blocks" ? "blocking" : relation === "subtask" ? "child" : "related";
}

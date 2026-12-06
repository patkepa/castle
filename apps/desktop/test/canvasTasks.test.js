import assert from "node:assert/strict";
import test from "node:test";
import {
  canvasEdgeRelation,
  canvasTaskChecklistLines,
} from "../src/features/canvas/canvasTasks.ts";

test("only edges Castle tagged as task relations draw as relations", () => {
  const edge = { id: "e", fromNode: "a", toNode: "b" };
  assert.equal(canvasEdgeRelation({ ...edge, castleRelation: "blocks" }), "blocks");
  assert.equal(canvasEdgeRelation({ ...edge, castleRelation: "subtask" }), "subtask");
  assert.equal(canvasEdgeRelation({ ...edge, castleRelation: "other" }), null);
  assert.equal(canvasEdgeRelation(edge), null);
});

test("a task card shows the checklist items that fit and leaves a line for the rest", () => {
  assert.equal(canvasTaskChecklistLines(170, 3), 3);
  assert.equal(canvasTaskChecklistLines(170, 8), 3);
  assert.equal(canvasTaskChecklistLines(400, 8), 8);
  assert.equal(canvasTaskChecklistLines(60, 2), 0);
});

test("relation arrows follow the tasks on the canvas", async () => {
  const { syncCanvasRelationEdges } = await import("../src/features/canvas/canvasTasks.ts");
  const tasks = {
    a: { id: "design", blockedByTaskIds: [], relatedTaskIds: ["ship"] },
    b: { id: "build", blockedByTaskIds: ["design"], parentTaskId: "launch" },
    c: { id: "ship", relatedTaskIds: ["design"] },
    d: { id: "launch" },
  };
  const node = (id) => ({ id, type: "file", file: `${id}.md`, x: 0, y: 0, width: 10, height: 10 });
  let next = 0;
  const canvas = {
    nodes: ["a", "b", "c", "d"].map(node),
    edges: [
      { id: "plain", fromNode: "a", toNode: "c" },
      { id: "stale", fromNode: "c", toNode: "a", castleRelation: "blocks" },
      { id: "kept", fromNode: "c", toNode: "a", castleRelation: "related" },
    ],
  };
  const synced = syncCanvasRelationEdges(canvas, (n) => tasks[n.id], () => `new-${next++}`);
  const shape = synced.edges.map((edge) =>
    `${edge.fromNode}>${edge.toNode}:${edge.castleRelation ?? "plain"}`
  );
  assert.deepEqual(shape, ["a>c:plain", "c>a:related", "a>b:blocks", "d>b:subtask"]);
  assert.equal(synced.edges[2].color, "2");
  assert.equal(
    syncCanvasRelationEdges(synced, (n) => tasks[n.id], () => "unused"),
    null,
  );
});

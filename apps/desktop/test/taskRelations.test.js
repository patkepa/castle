import assert from "node:assert/strict";
import test from "node:test";
import {
  inverseTaskRelation,
  parentTaskTitle,
  taskRelationCandidates,
  taskWaitingLabel,
} from "../src/lib/taskRelations.ts";

function task(id, status, relations = {}) {
  return {
    id,
    noteId: id,
    route: `/note/tasks/${id}`,
    title: id.toUpperCase(),
    description: "",
    status,
    targetDate: "",
    targetTime: "",
    estimateMinutes: 0,
    createdAt: "",
    completedAt: "",
    sortOrder: 0,
    modifiedAt: "",
    tags: [],
    people: [],
    subtasks: [],
    ...relations,
  };
}

const library = [
  task("launch", "todo", { childTaskIds: ["design", "build"] }),
  task("design", "done", { parentTaskId: "launch", blockingTaskIds: ["build"] }),
  task("build", "todo", {
    parentTaskId: "launch",
    blockedByTaskIds: ["design"],
    blockingTaskIds: ["ship"],
  }),
  task("ship", "todo", { blockedByTaskIds: ["build"], waiting: true }),
];
const ids = (tasks) => tasks.map((candidate) => candidate.id);

test("the relation picker leaves out the task, its relations and loops", () => {
  const [launch, design, , ship] = library;
  assert.deepEqual(ids(taskRelationCandidates(library, launch, "parent", "")), ["ship"]);
  assert.deepEqual(ids(taskRelationCandidates(library, design, "blocked_by", "")), ["launch"]);
  assert.deepEqual(
    ids(taskRelationCandidates(library, ship, "blocked_by", "")),
    ["launch", "design"],
  );
  assert.deepEqual(ids(taskRelationCandidates(library, ship, "related", "des")), ["design"]);
});

test("unfinished candidates come before finished ones", () => {
  assert.deepEqual(
    ids(taskRelationCandidates(library, library[3], "related", "")),
    ["build", "launch", "design"],
  );
});

test("waiting names the unfinished blockers and the parent is named", () => {
  assert.equal(taskWaitingLabel(library, library[3]), "Waiting on BUILD");
  assert.equal(taskWaitingLabel(library, library[2]), null);
  assert.equal(parentTaskTitle(library, library[2]), "LAUNCH");
  assert.equal(parentTaskTitle(library, library[0]), null);
});

test("a task created from the picker takes the opposite side", () => {
  assert.equal(inverseTaskRelation("child"), "parent");
  assert.equal(inverseTaskRelation("blocked_by"), "blocking");
  assert.equal(inverseTaskRelation("related"), "related");
});

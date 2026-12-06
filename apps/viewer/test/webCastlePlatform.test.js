import assert from "node:assert/strict";
import test from "node:test";
import { webCastlePlatform } from "../src/platform/web_castle_platform.ts";
test("the web Castle platform cannot mutate library content", () => {
  assert.equal(webCastlePlatform.runtime, "web");
  assert.equal(webCastlePlatform.contentMutations, null);
  assert.deepEqual(webCastlePlatform.capabilities, {
    editContent: false,
    createContent: false,
    moveContent: false,
    deleteContent: false,
  });
});

test("web capabilities cannot be changed at runtime", () => {
  assert.equal(Object.isFrozen(webCastlePlatform), true);
  assert.equal(Object.isFrozen(webCastlePlatform.capabilities), true);
  assert.equal(
    Reflect.set(webCastlePlatform.capabilities, "editContent", true),
    false,
  );
  assert.equal(webCastlePlatform.capabilities.editContent, false);
});

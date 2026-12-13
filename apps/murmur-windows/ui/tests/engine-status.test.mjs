// Settings → Engines: a card's badge. Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { engineBadge, localModelBadge } from "../dist/lib/engine-status.js";

test("not set up wins over any test result, then the last test", () => {
  assert.deepEqual(engineBadge(false, true), ["Not set up", "light"]);
  assert.deepEqual(engineBadge(true, null), ["Not tested", "light"]);
  assert.deepEqual(engineBadge(true, true), ["Connected", "success"]);
  assert.deepEqual(engineBadge(true, false), ["Error", "destructive"]);
  // Unsaved edits: untested, then their own Test result.
  assert.deepEqual(engineBadge(true, true, null), ["Saved settings: connected", "success"]);
  assert.deepEqual(engineBadge(true, false, null), ["Error", "destructive"]);
  assert.deepEqual(engineBadge(true, true, false), ["Test failed", "destructive"]);
  assert.deepEqual(engineBadge(true, null, true), ["Test passed", "success"]);
});

test("this PC's models: installed, loaded, missing or failed", () => {
  assert.equal(localModelBadge("idle")[0], "Installed");
  assert.equal(localModelBadge("ready")[0], "Loaded");
  assert.equal(localModelBadge("missing")[0], "Not installed");
  assert.equal(localModelBadge("plugin_missing")[1], "destructive");
  assert.equal(localModelBadge("failed")[1], "destructive");
});

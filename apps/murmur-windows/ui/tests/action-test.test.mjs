// Settings → Voice actions → Test tab: how reported steps fold together. Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { mergeSteps, pretty, stepHeading } from "../dist/lib/action-test.js";

const step = (id, over = {}) => ({ id, ok: true, ms: 5, input: "in", output: "out", error: null, ...over });

test("a new run replaces the rows, a retry only its own", () => {
  const run = [step("ai"), step("hook", { ok: false, error: "Webhook failed (HTTP 500)" })];
  assert.deepEqual(mergeSteps([step("old")], run, false), run);
  const again = step("hook", { output: "Sent to webhook" });
  assert.deepEqual(mergeSteps(run, [again], true), [run[0], again]);
  assert.deepEqual(mergeSteps([], [again], true), [again], "a retry with nothing shown adds its row");
});

test("a row's heading and its JSON", () => {
  assert.equal(stepHeading(step("hook", { ok: false, ms: 120 })), "hook · failed · 120 ms");
  assert.equal(stepHeading(step("", { ok: false, ms: 0 })), "action · failed · 0 ms");
  assert.equal(pretty('{"text":"x"}'), '{\n  "text": "x"\n}');
  assert.equal(pretty("Added"), "Added");
  assert.equal(pretty("7"), "7");
});

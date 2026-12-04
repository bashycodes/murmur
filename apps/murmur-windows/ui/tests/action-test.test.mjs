// Plugins → editor → Test: how reported steps fold together and land on
// the graph's nodes. Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { mergeSteps, nodeBadges, pretty, retryInput, runSummary } from "../dist/lib/action-test.js";
import { STT_NODE, TRIGGER_NODE } from "../dist/lib/voice-actions.js";

const step = (id, over = {}) => ({ id, ok: true, ms: 5, input: "in", output: "out", error: null, ...over });
const env = (fields) => JSON.stringify({ text: "Water the plants.", raw: "water the plants", app: "", time: "t", fields });

test("a new run replaces the results, a retry only its own", () => {
  const run = [step("ai"), step("hook", { ok: false, error: "Webhook failed (HTTP 500)" })];
  assert.deepEqual(mergeSteps([step("old")], run, false), run);
  const again = step("hook", { output: "Sent to webhook" });
  assert.deepEqual(mergeSteps(run, [again], true), [run[0], again]);
  assert.deepEqual(mergeSteps([], [again], true), [again], "a retry with nothing shown adds it");
});

test("each step result is one node badge, with text as well as ok/failed", () => {
  const run = [step("ai", { input: "Water the plants.", ms: 120 }), step("hook", { ok: false, ms: 40, input: env({ title: "x" }) })];
  const typed = nodeBadges(run, "typed");
  assert.deepEqual(typed.get("ai"), { ok: true, text: "ok · 120 ms" });
  assert.deepEqual(typed.get("hook"), { ok: false, text: "failed · 40 ms" });
  assert.deepEqual(typed.get(STT_NODE), { ok: null, text: "skipped" }, "a typed test skips speech to text");
  assert.equal(typed.size, run.length + 1, "one badge per result, plus speech to text");
  assert.equal(nodeBadges(run, "spoken").get(STT_NODE).text, "“water the plants”", "a spoken test shows the raw transcript");
  assert.equal(nodeBadges([step("hook", { input: env(undefined) })], "spoken").get(STT_NODE).text, "“water the plants”");
  // The AI step failed, so no envelope: the cleaned text it got.
  assert.equal(nodeBadges([step("ai", { ok: false, input: "Water the plants." })], "spoken").get(STT_NODE).text, "“Water the plants.”");
  // A refused run has no step id: the plugin (trigger) carries it, nothing ran.
  const refused = nodeBadges([step("", { ok: false, ms: 0, error: "busy" })], "typed");
  assert.deepEqual([...refused.keys()], [TRIGGER_NODE]);
  assert.equal(nodeBadges([], "spoken").size, 0);
});

test("a retry reuses the earlier steps' outputs", () => {
  const shown = [step("ai", { input: "water the plants", output: '{"title":"Water"}' }), step("hook", { input: env({ title: "old" }) })];
  assert.equal(retryInput(shown, "ai"), "water the plants");
  assert.deepEqual(JSON.parse(retryInput(shown, "hook")).fields, { title: "Water" }, "the sink gets the AI's latest fields");
  const failed = [step("ai", { ok: false, output: '{"title":"bad"}' }), shown[1]];
  assert.equal(retryInput(failed, "hook"), shown[1].input, "a failed AI step's output is not used");
  const noAi = [step("hook", { input: env(undefined) })];
  assert.equal(retryInput(noAi, "hook"), noAi[0].input);
  assert.equal(retryInput(shown, "gone"), null);
});

test("the live region's line and the JSON", () => {
  const name = (id) => (id === "hook" ? "Webhook" : id);
  assert.equal(runSummary([step("ai"), step("hook")], name), "Test passed: 2 steps ok");
  assert.equal(runSummary([step("ai"), step("hook", { ok: false, error: "HTTP 500" })], name), "Test failed at Webhook: HTTP 500");
  assert.equal(runSummary([step("", { ok: false, error: "busy" })], name), "Test failed: busy");
  assert.equal(pretty('{"text":"x"}'), '{\n  "text": "x"\n}');
  assert.equal(pretty("Added"), "Added");
  assert.equal(pretty("7"), "7");
});

test("a pop-up step's badge shows its text, on one line (D135)", () => {
  const run = [step("ai", { ms: 120 }), step("show", { output: "title: Water the plants\ndue: " })];
  const b = nodeBadges(run, "typed", new Set(["show"]));
  assert.deepEqual(b.get("show"), { ok: true, text: "“title: Water the plants · due: ”" });
  assert.equal(b.get("ai").text, "ok · 120 ms");
  const failed = nodeBadges([step("show", { ok: false, ms: 3 })], "typed", new Set(["show"]));
  assert.equal(failed.get("show").text, "failed · 3 ms");
});

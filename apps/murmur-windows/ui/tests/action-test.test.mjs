// Plugins → editor → Test: how reported steps fold together and land on
// the graph's nodes. Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { mergeSteps, nodeBadges, pretty, retryInput, runResult } from "../dist/lib/action-test.js";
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
  const meeting = [shown[0], step("hook", { input: env({ title: "old", "meeting.title": "Open day" }) })];
  assert.deepEqual(JSON.parse(retryInput(meeting, "hook")).fields, { "meeting.title": "Open day", title: "Water" }, "the meeting's values stay (D217)");
  const failed = [step("ai", { ok: false, output: '{"title":"bad"}' }), shown[1]];
  assert.equal(retryInput(failed, "hook"), shown[1].input, "a failed AI step's output is not used");
  const noAi = [step("hook", { input: env(undefined) })];
  assert.equal(retryInput(noAi, "hook"), noAi[0].input);
  assert.equal(retryInput(shown, "gone"), null);
});

test("the result strip: where it failed, or what it would paste", () => {
  const name = (id) => (id === "hook" ? "Webhook" : id);
  const ai = (fields) => ({ id: "ai", kind: "interpret", prompt: "", fields });
  const plugin = (...steps) => ({ steps });
  const hook = plugin(ai([{ name: "title" }]), { id: "hook", kind: "webhook" });
  assert.deepEqual(runResult(hook, [step("ai"), step("hook")], name), { ok: true, text: "Passed: 2 steps ok", copy: null });
  assert.equal(runResult(hook, [step("ai"), step("hook", { ok: false, error: "HTTP 500" })], name).text, "Failed at Webhook: HTTP 500");
  assert.equal(runResult(hook, [step("", { ok: false, error: "busy" })], name).text, "Failed: busy");
  // Paste: the AI's text field, else its first, else the cleaned text.
  const paste = { id: "out", kind: "paste" };
  const rewrite = plugin(ai([{ name: "title" }, { name: "Text" }]), paste);
  const r = runResult(rewrite, [step("ai"), step("out", { input: env({ title: "T", Text: "Water them." }) })], name);
  assert.deepEqual(r, { ok: true, text: "Passed · would paste: “Water them.”", copy: "Water them." });
  assert.equal(runResult(plugin(ai([{ name: "title" }]), paste), [step("out", { input: env({ title: "T" }) })], name).copy, "T");
  assert.equal(runResult(plugin(paste), [step("out", { input: env(undefined) })], name).copy, "Water the plants.");
  assert.equal(runResult(plugin(ai([{ name: "text" }]), paste), [step("out", { input: env({ text: " " }) })], name).copy, "Water the plants.", "a blank field pastes the cleaned text");
  const pop = runResult(plugin({ id: "show", kind: "popup" }), [step("show", { output: "Hi" })], name);
  assert.deepEqual(pop, { ok: true, text: "Passed · would show: “Hi”", copy: "Hi" });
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

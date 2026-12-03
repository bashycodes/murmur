// Plugins: the graph view's layout (D124's `layout`). Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  ensureLayout,
  FIXED,
  graphEdges,
  layoutPoint,
  layoutSaver,
  moveTo,
  nodeAria,
  overlaps,
  STT_NODE,
  summary,
  toLinear,
  TRIGGER_NODE,
} from "../dist/lib/voice-actions.js";

const act = (steps, entry = [steps[0].id], over = {}) => ({
  id: "va_1",
  name: "Sample",
  enabled: true,
  trigger: { kind: "hold", chord: "Ctrl+Alt+W" },
  entry,
  steps,
  ...over,
});
const sink = (id, kind, more = {}) => ({ id, kind, next: [], ...more });

const FIXTURES = {
  paste: act([sink("send", "paste")]),
  webhook: act([sink("send", "webhook", { url: "https://hooks.example.com/in" })]),
  script: act([sink("send", "script", { path: "C:\\tools\\note.py" })]),
  aiTwoSinks: act(
    [
      { id: "ai", kind: "interpret", prompt: "A task.", fields: [{ name: "title" }], next: ["send", "also"] },
      sink("send", "webhook", { url: "https://hooks.example.com/in" }),
      sink("also", "paste"),
    ],
    ["ai"],
  ),
  unknown: act([{ id: "tp", kind: "teleport", next: ["send"] }, sink("send", "paste")], ["tp"], {
    trigger: { kind: "wake_word", phrase: "hey there" },
  }),
  laidOut: act([sink("send", "paste"), sink("also", "script", { path: "C:\\tools\\b.py" })], ["send", "also"], {
    layout: { send: { x: 500, y: 10 }, also: { x: 500, y: 120 } },
  }),
};

for (const [name, a] of Object.entries(FIXTURES)) {
  test(`ensureLayout: ${name} gets integer positions, no overlaps, only layout changes`, () => {
    const before = structuredClone(a);
    const b = ensureLayout(a);
    assert.deepEqual(a, before, "input untouched");
    const { layout, ...rest } = b;
    const { layout: _old, ...restBefore } = before;
    assert.deepEqual(rest, restBefore, "only layout changes");
    const pts = [...Object.values(FIXED), ...b.steps.map((s) => layoutPoint(layout[s.id]))];
    assert.ok(pts.every((p) => p && Number.isInteger(p.x) && Number.isInteger(p.y)), JSON.stringify(layout));
    for (let i = 0; i < pts.length; i++) for (let j = i + 1; j < pts.length; j++) assert.ok(!overlaps(pts[i], pts[j]), `${i}/${j} overlap`);
    assert.deepEqual(ensureLayout(b), b, "idempotent");
  });
}

test("ensureLayout: an action already laid out comes back as is", () => {
  const a = FIXTURES.laidOut;
  assert.equal(ensureLayout(a), a);
});

test("ensureLayout: steps go in columns by depth; a broken position is redone, others stay", () => {
  const b = ensureLayout(FIXTURES.aiTwoSinks);
  assert.ok(b.layout.ai.x < b.layout.send.x && b.layout.send.x === b.layout.also.x);
  const c = ensureLayout({ ...FIXTURES.laidOut, layout: { send: { x: 500, y: 10 }, also: { x: 1.5, y: "a" }, gone: { x: 1, y: 1 } } });
  assert.deepEqual(c.layout.send, { x: 500, y: 10 });
  assert.ok(layoutPoint(c.layout.also) && !overlaps(c.layout.also, c.layout.send));
  assert.deepEqual(Object.keys(c.layout).sort(), ["also", "send"], "a deleted step's entry is dropped");
  const d = ensureLayout({ ...FIXTURES.laidOut, layout: { ...FIXTURES.laidOut.layout, gone: { x: 1, y: 1 } } });
  assert.deepEqual(d.layout, FIXTURES.laidOut.layout, "dropped even when every step has a place");
});

test("graph nodes: fixed ones are pictures, steps are movable buttons", () => {
  assert.deepEqual(nodeAria(TRIGGER_NODE, "Trigger: Hold Ctrl+Alt+W"), { role: "img", "aria-label": "Trigger: Hold Ctrl+Alt+W" });
  assert.equal(nodeAria(STT_NODE, "Speech to text").role, "img");
  const step = nodeAria("send", "Paste where you are");
  assert.equal(step.role, "button");
  assert.equal(step["aria-roledescription"], "plugin step");
  assert.equal(step["aria-label"], "Paste where you are");
});

test("moveTo: null when the step is already there", () => {
  const a = FIXTURES.laidOut;
  assert.equal(moveTo(a, "send", { x: 500, y: 10 }), null);
  assert.deepEqual(moveTo(a, "send", { x: 8, y: 300 }).layout.send, { x: 8, y: 300 });
});

test("layoutSaver: two quick moves both persist; an unmoved step saves nothing", async () => {
  let stored = [FIXTURES.laidOut];
  let puts = 0;
  const save = layoutSaver(
    () => stored,
    async (items) => {
      puts++;
      await new Promise((r) => setTimeout(r, 20));
      stored = items;
    },
  );
  const [one, two] = await Promise.all([save("va_1", "send", { x: 8, y: 300 }), save("va_1", "also", { x: 600, y: 400 })]);
  assert.deepEqual([one, two], [true, true]);
  assert.deepEqual(stored[0].layout, { send: { x: 8, y: 300 }, also: { x: 600, y: 400 } });
  assert.equal(await save("va_1", "also", { x: 600, y: 400 }), false);
  assert.equal(puts, 2);
});

test("a shape the form can't draw is a graph, not a placeholder", () => {
  const a = FIXTURES.unknown;
  assert.equal(toLinear(a), null);
  assert.doesNotMatch(summary(a), /elsewhere/i);
  assert.deepEqual(graphEdges(a), [
    [TRIGGER_NODE, STT_NODE],
    [STT_NODE, "tp"],
    ["tp", "send"],
  ]);
});

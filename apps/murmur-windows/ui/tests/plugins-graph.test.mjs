// Plugins: the graph view's layout (D124's `layout`) and the graph
// editor's commands. Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  actionStatus,
  addStep,
  blankAction,
  cardHeight,
  connect,
  disconnect,
  draftProblem,
  edgeChoices,
  editStep,
  ensureLayout,
  FIXED,
  graphEdges,
  layoutPoint,
  moveTo,
  nodeAria,
  overlaps,
  removeStep,
  STT_NODE,
  tidyAction,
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
    layout: { send: { x: 500, y: 10 }, also: { x: 500, y: 200 } },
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
    const hs = [...Object.keys(FIXED).map(cardHeight), ...b.steps.map((s) => cardHeight(s.kind))];
    assert.ok(pts.every((p) => p && Number.isInteger(p.x) && Number.isInteger(p.y)), JSON.stringify(layout));
    for (let i = 0; i < pts.length; i++) for (let j = i + 1; j < pts.length; j++) assert.ok(!overlaps(pts[i], pts[j], hs[i], hs[j]), `${i}/${j} overlap`);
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
  assert.ok(layoutPoint(c.layout.also) && !overlaps(c.layout.also, c.layout.send, cardHeight("script"), cardHeight("paste")));
  assert.deepEqual(Object.keys(c.layout).sort(), ["also", "send"], "a deleted step's entry is dropped");
  const d = ensureLayout({ ...FIXTURES.laidOut, layout: { ...FIXTURES.laidOut.layout, gone: { x: 1, y: 1 } } });
  assert.deepEqual(d.layout, FIXTURES.laidOut.layout, "dropped even when every step has a place");
});

test("moveTo: null when the step is already there", () => {
  const a = FIXTURES.laidOut;
  assert.equal(moveTo(a, "send", { x: 500, y: 10 }), null);
  assert.deepEqual(moveTo(a, "send", { x: 8, y: 300 }).layout.send, { x: 8, y: 300 });
});

test("a newer app's shape is a graph, not a placeholder", () => {
  const a = FIXTURES.unknown;
  assert.deepEqual(graphEdges(a), [
    [TRIGGER_NODE, STT_NODE],
    [STT_NODE, "tp"],
    ["tp", "send"],
  ]);
});

// ------------------------------------------------------------ editor

const SINK_KINDS = ["paste", "webhook", "script", "popup"];

/** The shape rules of core's `Action::check` (crates/murmur-core/src/actions.rs). */
function shapeOk(a) {
  const ids = a.steps.map((s) => s.id);
  if (!a.steps.length || !a.entry.length || new Set(ids).size < ids.length) return false;
  if (![...a.entry, ...a.steps.flatMap((s) => s.next ?? [])].every((id) => ids.includes(id))) return false;
  if (a.steps.some((s) => SINK_KINDS.includes(s.kind) && (s.next ?? []).length)) return false;
  if (a.steps.filter((s) => s.kind === "interpret").length > 1) return false;
  if (a.steps.some((s) => s.kind === "interpret" && !(s.next ?? []).length)) return false;
  if (a.steps.filter((s) => SINK_KINDS.includes(s.kind)).length > 1) return false;
  const state = new Map();
  const loop = (id) => {
    if (state.get(id) === 1) return true;
    if (state.get(id) === 2) return false;
    state.set(id, 1);
    const hit = (a.steps.find((s) => s.id === id)?.next ?? []).some(loop);
    state.set(id, 2);
    return hit;
  };
  return !ids.some(loop);
}

const ai = (id, next, more = {}) => ({ id, kind: "interpret", prompt: "A task.", fields: [{ name: "title" }], next, ...more });

/** Every kind of shape core accepts. */
const VALID = {
  paste: FIXTURES.paste,
  webhook: FIXTURES.webhook,
  script: FIXTURES.script,
  aiWebhook: act([ai("ai", ["send"]), sink("send", "webhook", { url: "https://hooks.example.com/in" })], ["ai"]),
  newerTrigger: FIXTURES.unknown,
  bothFromStt: act([ai("ai", ["send"]), sink("send", "paste")], ["ai", "send"]),
  chain: act(
    [ai("ai", ["tp"]), { id: "tp", kind: "teleport", next: ["send"] }, sink("send", "script", { path: "C:\\tools\\b.py" })],
    ["ai"],
  ),
  noOutput: act([{ id: "tp", kind: "teleport", next: [] }]),
  unreachable: act([sink("send", "paste"), { id: "tp", kind: "teleport", next: ["send"] }], ["send"]),
  extraKeys: act([sink("n1", "webhook", { url: "https://hooks.example.com/in", headers: { "X-Example": "1" } })], ["n1"], {
    colour: "teal",
    layout: { n1: { x: 500, y: 10 } },
  }),
};

const sorted = (a) => ({ entry: [...a.entry].sort(), next: a.steps.map((s) => [s.id, [...(s.next ?? [])].sort()]) });

for (const [name, a] of Object.entries(VALID)) {
  test(`editor: ${name} opens fully editable`, () => {
    assert.ok(shapeOk(a), "the fixture is a shape core accepts");
    const before = structuredClone(a);
    // Every edge is a ticked "Goes to" box; unticking and ticking it again
    // gives the same graph.
    for (const [from, to] of graphEdges(a).filter(([f]) => f !== TRIGGER_NODE)) {
      const c = edgeChoices(a, from).find((x) => x.id === to);
      assert.ok(c?.on, `${from} → ${to} shown`);
      const back = connect(disconnect(a, from, to), from, to);
      assert.notEqual(typeof back, "string", `${from} → ${to} can be added back`);
      assert.deepEqual(sorted(back), sorted(a));
    }
    // Every step's fields can be changed, and every step removed, without
    // breaking the shape rules (bar leaving it empty).
    for (const s of a.steps) {
      const patch = s.kind === "interpret" ? { prompt: "Other." } : s.kind === "webhook" ? { url: "https://hooks.example.com/b" } : { path: "C:\\x.py" };
      const e = editStep(a, s.id, patch);
      assert.equal(e.steps.find((x) => x.id === s.id)[Object.keys(patch)[0]], Object.values(patch)[0]);
      const r = removeStep(a, s.id);
      assert.ok(!r.steps.some((x) => x.id === s.id));
      // A draft may break the rules mid-way; Save then waits (draftProblem).
      assert.equal(draftProblem(r) === null, shapeOk(r), `removing ${s.id}: ${draftProblem(r)}`);
    }
    // No pair of nodes can be joined into a shape core refuses.
    for (const from of [STT_NODE, ...a.steps.map((s) => s.id)]) {
      for (const to of a.steps.map((s) => s.id)) {
        const r = connect(a, from, to);
        assert.ok(typeof r === "string" || shapeOk(r), `${from} → ${to}`);
      }
    }
    // An output can be added only when there is none; same for the AI step.
    for (const kind of ["interpret", ...SINK_KINDS]) {
      const r = addStep(a, kind);
      const has = a.steps.some((s) => (kind === "interpret" ? s.kind === "interpret" : SINK_KINDS.includes(s.kind)));
      assert.equal(typeof r === "string", has, `${kind}`);
      if (typeof r !== "string") assert.ok(shapeOk(r), `adding ${kind}`);
    }
    assert.deepEqual(a, before, "commands never change their input");
  });
}

test("editor: a second output or a second AI step is refused with a reason", () => {
  assert.match(addStep(VALID.aiWebhook, "paste"), /one place/);
  assert.match(addStep(VALID.aiWebhook, "script"), /one place/);
  assert.match(addStep(VALID.aiWebhook, "popup"), /one place/);
  assert.match(addStep(VALID.aiWebhook, "interpret"), /one AI step/);
});

test("editor: loops are refused, and the output gets no out-edge", () => {
  const a = VALID.chain;
  assert.equal(connect(a, "send", "ai"), "The output is the last step: nothing comes after it.");
  assert.equal(connect(a, "tp", "ai"), "That would make a loop.");
  assert.equal(connect(a, "ai", "ai"), "That would make a loop.");
  assert.equal(connect(a, "ai", "send").steps[0].next.join(), "tp,send", "a shortcut past a step is fine");
  assert.deepEqual(connect(a, STT_NODE, "tp").entry, ["ai", "tp"]);
  const box = edgeChoices(a, "tp").find((c) => c.id === "ai");
  assert.deepEqual(box, { id: "ai", on: false, refused: "That would make a loop." });
});

test("editor: trigger → AI → webhook from a blank plugin, with the command layer the keys drive", () => {
  // New plugin; + Add step → Ask AI; + Add step → Output: webhook.
  let a = blankAction("va_k1");
  a = addStep(a, "interpret");
  a = addStep(a, "webhook");
  a = editStep(a, "send", { url: "https://hooks.example.com/in" });
  a = editStep(a, "ai", { fields: [{ name: "title" }] });
  a = { ...a, name: " Tasks ", trigger: { kind: "hold", chord: "Ctrl+Alt+T " } };
  a = tidyAction(a);
  assert.deepEqual(graphEdges(a), [
    [TRIGGER_NODE, STT_NODE],
    [STT_NODE, "ai"],
    ["ai", "send"],
  ]);
  assert.ok(shapeOk(a));
  assert.equal(a.name, "Tasks");
  assert.equal(actionStatus(a).ready, true, actionStatus(a).text);
  assert.ok(Object.values(a.layout).every((p) => Number.isInteger(p.x) && Number.isInteger(p.y)), "integer layout");
  // The other order: the AI step goes in front of the output.
  const b = addStep(addStep(blankAction("va_k2"), "webhook"), "interpret");
  assert.deepEqual(graphEdges(b).slice(1), [
    [STT_NODE, "ai"],
    ["ai", "send"],
  ]);
  // Deleting the AI step joins speech to text to the output again.
  assert.deepEqual(removeStep(b, "ai").entry, ["send"]);
  assert.deepEqual(Object.keys(removeStep(b, "ai").layout), ["send"]);
});

test("editor: an output that changes kind drops the old URL or path; other keys stay", () => {
  const e = editStep(VALID.extraKeys, "n1", { kind: "script", path: "" });
  assert.deepEqual(e.steps[0], { id: "n1", kind: "script", path: "", headers: { "X-Example": "1" }, next: [] });
  assert.equal(e.colour, "teal");
});

test("editor nodes: every node is a toggle button", () => {
  assert.deepEqual(nodeAria(TRIGGER_NODE, "Trigger", true), { role: "button", "aria-label": "Trigger", "aria-pressed": "true" });
  assert.equal(nodeAria("send", "Paste", false)["aria-pressed"], "false");
  assert.equal(nodeAria("send", "Paste", false)["aria-roledescription"], "plugin step");
  assert.equal(nodeAria(STT_NODE, "Speech to text", false)["aria-roledescription"], undefined);
});

// Each breaks one rule of core's `Action::check` (actions.rs), in its order.
const PASTE_ONLY = [sink("send", "paste")];
const REJECTED = {
  noName: act(PASTE_ONLY, ["send"], { name: "  " }),
  longName: act(PASTE_ONLY, ["send"], { name: "x".repeat(41) }),
  emptyStepId: act([sink(" ", "paste")], [" "]),
  twoStepsOneId: act([sink("send", "paste"), { id: "send", kind: "teleport", next: [] }], ["send"]),
  noSteps: act([{ id: "x", kind: "paste" }], [], { steps: [] }),
  noEntry: act(PASTE_ONLY, []),
  danglingEdge: act([ai("ai", ["gone"]), sink("send", "paste")], ["ai"]),
  outputNotLast: act([sink("send", "paste", { next: ["tp"] }), { id: "tp", kind: "teleport", next: [] }], ["send"]),
  twoAi: act([ai("ai", ["ai2"]), ai("ai2", ["send"]), sink("send", "paste")], ["ai"]),
  aiLeadsNowhere: act([ai("ai", [])], ["ai"]),
  longPrompt: act([ai("ai", ["send"], { prompt: "x".repeat(2001) }), sink("send", "paste")], ["ai"]),
  tooManyFields: act(
    [ai("ai", ["send"], { fields: Array.from({ length: 21 }, (_, i) => ({ name: `f${i}` })) }), sink("send", "paste")],
    ["ai"],
  ),
  unnamedField: act([ai("ai", ["send"], { fields: [{ name: " " }] }), sink("send", "paste")], ["ai"]),
  longHint: act([ai("ai", ["send"], { fields: [{ name: "a", hint: "x".repeat(101) }] }), sink("send", "paste")], ["ai"]),
  sameField: act([ai("ai", ["send"], { fields: [{ name: "a" }, { name: " a" }] }), sink("send", "paste")], ["ai"]),
  loop: act(
    [
      { id: "a", kind: "teleport", next: ["b"] },
      { id: "b", kind: "teleport", next: ["a", "send"] },
      sink("send", "paste"),
    ],
    ["a"],
  ),
  twoOutputs: act([sink("send", "paste"), sink("also", "webhook", { url: "https://hooks.example.com/in" })], ["send", "also"]),
};

test("draftProblem: null for every shape core accepts, a reason for every one it refuses", () => {
  for (const [name, a] of Object.entries(VALID)) assert.equal(draftProblem(a), null, name);
  for (const [name, a] of Object.entries(REJECTED)) {
    const why = draftProblem(a);
    assert.equal(typeof why, "string", name);
    assert.ok(why.length > 0 && why.length < 100, `${name}: ${why}`);
  }
  assert.match(draftProblem(REJECTED.aiLeadsNowhere), /AI step needs somewhere/);
  assert.match(draftProblem(REJECTED.noSteps), /Add an output/);
  assert.match(draftProblem(REJECTED.noEntry), /Speech to text/);
  // The paths the review found: a blank plugin with only an AI step, and
  // removing the output or unticking the AI step's only edge.
  const aiOnly = addStep(blankAction("va_b"), "interpret");
  assert.match(draftProblem({ ...aiOnly, name: "A" }), /AI step needs somewhere/);
  assert.match(draftProblem(removeStep(VALID.aiWebhook, "send")), /AI step needs somewhere/);
  assert.match(draftProblem(disconnect(VALID.aiWebhook, "ai", "send")), /AI step needs somewhere/);
  assert.match(draftProblem(disconnect(VALID.paste, STT_NODE, "send")), /Speech to text/);
  assert.match(draftProblem(blankAction("va_b")), /name/);
});

test("fitScale: shrinks a wide graph to the box, never enlarges, 1 before layout", async () => {
  const { fitScale } = await import("../dist/lib/voice-actions.js");
  assert.equal(fitScale(912, 651), 651 / 912);
  assert.equal(fitScale(400, 651), 1);
  assert.equal(fitScale(912, 0), 1);
  assert.equal(fitScale(0, 651), 1);
});

test("dragTo: the pointer's move divided by the scale, rounded, never negative", async () => {
  const { dragTo } = await import("../dist/lib/voice-actions.js");
  assert.deepEqual(dragTo({ x: 100, y: 50 }, 30, -20, 1), { x: 130, y: 30 });
  assert.deepEqual(dragTo({ x: 100, y: 50 }, 30, 20, 0.5), { x: 160, y: 90 });
  assert.deepEqual(dragTo({ x: 10, y: 10 }, -60, -60, 0.75), { x: 0, y: 0 });
});

test("staleEdit: Save refuses when the saved plugin was deleted or changed since it was opened", async () => {
  const { staleEdit } = await import("../dist/lib/voice-actions.js");
  const a = blankAction("va_s1");
  const opened = JSON.stringify(a);
  assert.equal(staleEdit(null, [], null), null, "a new plugin");
  assert.equal(staleEdit(opened, [a], "va_s1"), null);
  assert.match(staleEdit(opened, [], "va_s1"), /deleted/);
  assert.match(staleEdit(opened, [{ ...a, enabled: !a.enabled }], "va_s1"), /changed/);
  // A settings reload gives the keys in alphabetical order.
  const ai = (...fields) => ({ ...a, steps: [{ id: "ai", kind: "interpret", fields, next: [] }] });
  const saved = JSON.stringify(ai({ name: "to", contact: true }, { name: "when", hint: "HH:mm" }));
  assert.equal(staleEdit(saved, [ai({ contact: true, name: "to" }, { hint: "HH:mm", name: "when" })], "va_s1"), null);
  assert.match(staleEdit(saved, [ai({ hint: "HH:mm", name: "when" }, { contact: true, name: "to" })], "va_s1"), /changed/, "the fields' order counts");
});

test("edgePath: right side's middle to the left side's middle (measured heights); a backward one loops out 40px", async () => {
  const { edgePath, NODE_W } = await import("../dist/lib/voice-actions.js");
  assert.equal(edgePath({ x: 0, y: 0 }, 100, { x: 400, y: 0 }, 60), `M${NODE_W} 50 C${NODE_W + 100} 50 300 30 400 30`);
  assert.equal(edgePath({ x: 0, y: 0 }, 100, { x: NODE_W, y: 10 }, 80), `M${NODE_W} 50 C${NODE_W + 40} 50 ${NODE_W - 40} 50 ${NODE_W} 50`);
  // Trigger → Speech to text: bottom middle to top middle.
  const mid = NODE_W / 2;
  assert.equal(edgePath({ x: 0, y: 0 }, 100, { x: 0, y: 180 }, 90, true), `M${mid} 100 C${mid} 140 ${mid} 140 ${mid} 180`);
});

test("ensureLayout: trigger over Speech to text, the AI step centred in the middle column, the output on the right", async () => {
  const { COL_W } = await import("../dist/lib/voice-actions.js");
  const a = ensureLayout(VALID.aiWebhook);
  assert.equal(FIXED[TRIGGER_NODE].x, FIXED[STT_NODE].x);
  assert.ok(FIXED[STT_NODE].y > FIXED[TRIGGER_NODE].y);
  assert.deepEqual([a.layout.ai.x, a.layout.send.x], [COL_W, 2 * COL_W]);
  // Centred on the first column: trigger top to Speech to text bottom.
  assert.equal(a.layout.ai.y + cardHeight("interpret") / 2, (FIXED[STT_NODE].y + cardHeight(STT_NODE)) / 2);
});

test("ensureLayout: the old automatic layout (never moved) is redone; a moved one stays", async () => {
  const { oldAutoLayout } = await import("../dist/lib/voice-actions.js");
  const old = { ...VALID.aiWebhook, layout: { ai: { x: 464, y: 0 }, send: { x: 696, y: 0 } } };
  assert.equal(oldAutoLayout(old), true);
  assert.deepEqual(ensureLayout(old).layout, ensureLayout({ ...old, layout: undefined }).layout);
  // Two steps in one column: the old layout put the second 80 down.
  const two = { ...FIXTURES.aiTwoSinks, layout: { ai: { x: 464, y: 0 }, send: { x: 696, y: 0 }, also: { x: 696, y: 80 } } };
  assert.equal(oldAutoLayout(two), true);
  for (const layout of [
    { ai: { x: 464, y: 0 }, send: { x: 700, y: 30 } }, // dragged
    { ai: { x: 464, y: 0 }, send: { x: 696, y: 80 } }, // Shift+Down twice: still on the old grid
  ]) {
    const moved = { ...old, layout };
    assert.equal(oldAutoLayout(moved), false, JSON.stringify(layout));
    assert.equal(ensureLayout(moved), moved);
  }
  assert.equal(oldAutoLayout(ensureLayout(old)), false, "the new layout is never taken for the old one");
});

test("ensureLayout: steps stacked in one column never overlap, however tall their cards", () => {
  // A script card (the tallest) and a newer app's step, both straight after Speech to text.
  const a = ensureLayout(act([sink("send", "script", { path: "C:\\tools\\b.py" }), { id: "tp", kind: "teleport", next: [] }], ["send", "tp"]));
  const [s, t] = [a.layout.send, a.layout.tp];
  assert.equal(s.x, t.x);
  assert.ok(t.y >= s.y + cardHeight("script"), JSON.stringify(a.layout));
  assert.ok(cardHeight("script") > 180, "a script card is taller than the old 180px step");
});

test("scriptRunner: what runs the file, by its extension", async () => {
  const { scriptRunner } = await import("../dist/lib/voice-actions.js");
  assert.deepEqual(["C:\\a\\b.PY", "x.ps1", "x.js", "x.exe", ""].map(scriptRunner), ["Python", "PowerShell", "Node.js", "", ""]);
});

test("pop-up output (D135): added like the others, named, ready without a URL or file", () => {
  let a = addStep(blankAction("va_p"), "interpret");
  a = addStep(a, "popup");
  const out = a.steps.find((s) => s.kind === "popup");
  assert.deepEqual(Object.keys(out).sort(), ["id", "kind", "next"], "no URL or path");
  assert.deepEqual(a.steps.find((s) => s.kind === "interpret").next, [out.id]);
  assert.ok(cardHeight("popup") > cardHeight("paste"), "its card has a Shows row");
  const st = actionStatus({ ...a, trigger: { kind: "hold", chord: "Ctrl+Alt+V" }, steps: a.steps.map((s) => (s.kind === "interpret" ? { ...s, fields: [{ name: "title" }] } : s)) });
  assert.equal(st.text, "On: hold Ctrl+Alt+V and speak, or select text and tap it. Ask AI; its fields are shown in a card, not typed or sent.");
});

test("the pop-up output is named a card while its window is shelved (D139, D198)", async () => {
  const { POPUP_LABEL, POPUP_WINDOW_ENABLED, pluginChip, sinkLabel } = await import("../dist/lib/voice-actions.js");
  const { pluginsPage } = await import("../dist/pages/plugins.js");
  assert.equal(POPUP_WINDOW_ENABLED, false);
  assert.equal(POPUP_LABEL, "Show in a card");
  assert.equal(sinkLabel({ kind: "popup", url: "" }), "Show in a card");
  assert.equal(pluginChip(act([sink("send", "popup")])).output, "Card");
  const t = pluginsPage.template;
  assert.match(t, /<option value="popup">Show in a card<\/option>/);
  assert.match(t, /data-kind="popup">Output: card</);
  assert.match(t, /id="va_popup_hint">Shows the text above the bar/);
  assert.doesNotMatch(t, /pop-up/i);
});

test("Save without a shortcut keeps the plugin on: Auto runs it (D139, D170)", async () => {
  const { forSave } = await import("../dist/lib/voice-actions.js");
  const paste = (chord, enabled) => act([sink("send", "paste")], ["send"], { enabled, trigger: { kind: "hold", chord } });
  // Ready (with a shortcut or none), or already off: stored as it is.
  for (const a of [paste("", true), paste("Ctrl+Alt+P", true), paste("", false)]) assert.deepEqual(forSave(a), { action: a, note: "" });
  // A shortcut but no URL yet: off too, saying what is missing.
  const hook = act([sink("send", "webhook", { url: "" })], ["send"], { trigger: { kind: "hold", chord: "Ctrl+Alt+H" } });
  assert.deepEqual(forSave(hook), { action: { ...hook, enabled: false }, note: "Off until you set a URL." });
  // A newer app's step or trigger: never switched off here.
  const newerStep = act([sink("send", "paste"), { id: "x", kind: "speak", next: [] }], ["send", "x"], { trigger: { kind: "hold", chord: "" } });
  assert.deepEqual(forSave(newerStep), { action: newerStep, note: "" });
  const newerTrigger = act([sink("send", "paste")], ["send"], { trigger: { kind: "wake_word" } });
  assert.deepEqual(forSave(newerTrigger), { action: newerTrigger, note: "" });
});

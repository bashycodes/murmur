// Settings → Voice actions (D105's webhook, generalised). Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  actionStatus,
  fieldsText,
  fromLinear,
  looksLikeUrl,
  newActionId,
  parseFields,
  redactUrl,
  summary,
  toLinear,
} from "../dist/lib/voice-actions.js";

const hook = (url) => ({ kind: "webhook", url });
const PASTE = { kind: "paste", url: "" };
const linear = (over = {}) => ({
  name: "Send",
  enabled: true,
  chord: "Ctrl+Alt+W",
  ai: null,
  primary: hook("https://hooks.example.com/in"),
  also: null,
  ...over,
});

test("off until the URL and the shortcut are set", () => {
  assert.deepEqual(actionStatus(linear({ primary: hook(""), chord: "" })), {
    ready: false,
    text: "Off until you set a URL.",
  });
  assert.deepEqual(actionStatus(linear({ chord: "" })), { ready: false, text: "Off until you set a shortcut." });
  assert.deepEqual(actionStatus(linear({ primary: hook("  ") })), { ready: false, text: "Off until you set a URL." });
  assert.deepEqual(actionStatus(linear({ enabled: false })), { ready: false, text: "Switched off." });
  const s = actionStatus(linear({ primary: hook(" https://hooks.example.com/in ") }));
  assert.equal(s.ready, true);
  assert.match(s.text, /hold Ctrl\+Alt\+W/);
  assert.match(s.text, /https:\/\/hooks\.example\.com\/in and not pasted/);
});

test("the status names both sinks, and a paste is not 'not pasted'", () => {
  const s = actionStatus(linear({ also: PASTE }));
  assert.equal(
    s.text,
    "On: hold Ctrl+Alt+W, speak and let go. The text is sent to https://hooks.example.com/in and pasted where you are.",
  );
});

test("the status never shows the query string", () => {
  const s = actionStatus(linear({ primary: hook("https://hooks.example.com/in?token=s3cret") }));
  assert.ok(!s.text.includes("s3cret"), s.text);
  assert.equal(redactUrl("https://h.example.com/a?k=1#f"), "https://h.example.com/a?…");
  assert.equal(redactUrl("http://10.0.0.5:5678/hook"), "http://10.0.0.5:5678/hook");
});

test("a URL without http(s):// is flagged before any save", () => {
  assert.equal(looksLikeUrl("https://hooks.example.com/in"), true);
  assert.equal(looksLikeUrl("HTTP://192.168.1.20/hook"), true);
  assert.equal(looksLikeUrl("hooks.example.com/in"), false);
  assert.equal(looksLikeUrl("ftp://example.com"), false);
  assert.equal(looksLikeUrl("https://a b"), false);
  const s = actionStatus(linear({ primary: hook("hooks.example.com/in") }));
  assert.deepEqual(s, { ready: false, text: "The URL must start with https:// or http://." });
  // D116: http:// to a public address is not flagged.
  assert.equal(looksLikeUrl("http://203.0.113.9/hook"), true);
  assert.equal(actionStatus(linear({ primary: hook("http://hooks.example.com/in") })).ready, true);
});

test("the editor round-trips a primary and an also sink as two edges of the trigger", () => {
  const l = linear({ also: PASTE });
  const a = fromLinear(l, { id: "va_ab12", template: "webhook", layout: { send: { x: 1 } } });
  assert.deepEqual(a.entry, ["send", "also"]);
  assert.deepEqual(a.steps, [
    { id: "send", kind: "webhook", url: "https://hooks.example.com/in", next: [] },
    { id: "also", kind: "paste", next: [] },
  ]);
  assert.equal(a.id, "va_ab12");
  assert.equal(a.template, "webhook");
  assert.deepEqual(a.layout, { send: { x: 1 } }, "a graph editor's positions stay");
  assert.deepEqual(toLinear(a), l);
  assert.equal(summary(a), "Webhook https://hooks.example.com/in + Paste where you are");
});

test("an edit keeps step ids, layout and keys a newer build added", () => {
  const saved = {
    id: "va_ab12",
    name: "Send",
    enabled: true,
    colour: "teal",
    trigger: { kind: "hold", chord: "Ctrl+Alt+W" },
    entry: ["n1"],
    layout: { n1: { x: 5, y: 6 } },
    steps: [{ id: "n1", kind: "webhook", url: "https://hooks.example.com/in", headers: { "X-Example": "1" }, next: [] }],
  };
  const l = toLinear(saved);
  const a = fromLinear({ ...l, primary: hook("https://hooks.example.com/new"), also: PASTE }, saved);
  assert.deepEqual(a.entry, ["n1", "also"]);
  assert.deepEqual(a.steps[0], {
    id: "n1",
    kind: "webhook",
    url: "https://hooks.example.com/new",
    headers: { "X-Example": "1" },
    next: [],
  });
  assert.equal(a.colour, "teal");
  assert.deepEqual(a.layout, { n1: { x: 5, y: 6 } });
  // A sink that changes kind keeps its id but not the old kind's keys.
  const b = fromLinear({ ...l, primary: PASTE }, saved);
  assert.deepEqual(b.steps, [{ id: "n1", kind: "paste", next: [] }]);
  // A new step never takes an id in use.
  const c = fromLinear({ ...l, also: PASTE }, { ...saved, steps: [...saved.steps, { id: "also", kind: "x" }] });
  assert.equal(c.entry[1], "also_2");
});

test("the same place twice is refused", () => {
  assert.equal(actionStatus(linear({ primary: PASTE, also: PASTE })).ready, false);
  const twice = actionStatus(linear({ also: hook(" https://hooks.example.com/in") }));
  assert.equal(twice.ready, false);
  assert.match(twice.text, /same as/);
  assert.equal(actionStatus(linear({ also: hook("https://hooks.example.com/other") })).ready, true);
});

test("a shape the editor can't draw opens read-only", () => {
  const wake = { ...fromLinear(linear(), { id: "va_2" }), trigger: { kind: "wake_word", phrase: "hey" } };
  assert.equal(toLinear(wake), null);
  const a = fromLinear(linear(), { id: "va_1" });
  const chained = { ...a, steps: [{ ...a.steps[0], kind: "teleport", next: ["x"] }, { id: "x", kind: "paste", next: [] }] };
  assert.equal(toLinear(chained), null);
  assert.equal(toLinear({ ...a, entry: [] }), null);
  assert.match(summary(chained), /elsewhere/);
});

test("a script sink keeps its full path and says what it runs", () => {
  const script = (path) => ({ kind: "script", url: "", path });
  const l = linear({ primary: script("C:\\Tools\\note.py"), also: PASTE });
  const a = fromLinear(l, { id: "va_s1" });
  assert.deepEqual(a.steps[0], { id: "send", kind: "script", path: "C:\\Tools\\note.py", next: [] });
  assert.deepEqual(toLinear(a), l);
  assert.equal(summary(a), "Script note.py + Paste where you are");
  assert.match(actionStatus(l).text, /given to note\.py and pasted where you are/);
  assert.deepEqual(actionStatus(linear({ primary: script(" ") })), { ready: false, text: "Off until you choose a script." });
  // The same file twice (Windows paths ignore case) is refused.
  assert.equal(actionStatus(linear({ primary: script("C:\\Tools\\note.py"), also: script("c:\\tools\\NOTE.py") })).ready, false);
  // Switching a script to a webhook drops its path.
  const b = fromLinear({ ...l, primary: hook("https://hooks.example.com/in") }, a);
  assert.deepEqual(b.steps[0], { id: "send", kind: "webhook", url: "https://hooks.example.com/in", next: [] });
});

test("new ids are unique", () => {
  const seq = [0, 0, 0.5];
  const id = newActionId(["va_0000"], () => seq.shift());
  assert.match(id, /^va_[0-9a-z]{4}$/);
  assert.notEqual(id, "va_0000");
});

test("an AI step comes first and its fields edge to both sinks", () => {
  const ai = { prompt: " A task. ", fields: [{ name: "title" }, { name: "due", hint: "YYYY-MM-DD or null" }] };
  const l = linear({ ai, also: PASTE });
  const a = fromLinear(l, { id: "va_t1" });
  assert.deepEqual(a.entry, ["ai"]);
  assert.deepEqual(a.steps[0], {
    id: "ai",
    kind: "interpret",
    prompt: "A task.",
    fields: [{ name: "title" }, { name: "due", hint: "YYYY-MM-DD or null" }],
    next: ["send", "also"],
  });
  assert.equal(a.steps.length, 3);
  assert.deepEqual(toLinear(a), { ...l, ai: { ...ai, prompt: "A task." } });
  assert.equal(summary(a), "AI reads title, due, then Webhook https://hooks.example.com/in + Paste where you are");
  assert.match(actionStatus(l).text, /AI reads the fields, then the text is sent to/);
  // Switching it off drops the step; the sinks keep their ids.
  const b = fromLinear({ ...toLinear(a), ai: null }, a);
  assert.deepEqual(b.entry, ["send", "also"]);
  assert.equal(b.steps.length, 2);
  // No fields, or two with one name: not ready.
  assert.equal(actionStatus(linear({ ai: { prompt: "", fields: [] } })).ready, false);
  assert.equal(actionStatus(linear({ ai: { prompt: "", fields: [{ name: "a" }, { name: "a" }] } })).ready, false);
});

test("the fields box reads one field per line with an optional hint", () => {
  const f = parseFields(" title \n\ndue: YYYY-MM-DD or null; where");
  assert.deepEqual(f, [{ name: "title" }, { name: "due", hint: "YYYY-MM-DD or null" }, { name: "where" }]);
  assert.equal(fieldsText(f), "title\ndue: YYYY-MM-DD or null\nwhere");
  assert.deepEqual(parseFields(fieldsText(f)), f);
});

test("each gallery card pre-fills an editor view the editor can save", async () => {
  const { CARDS, prefill } = await import("../dist/lib/voice-action-templates.js");
  assert.deepEqual(
    CARDS.map((c) => c.id),
    ["ticktick", "agent", "webhook", "script", "notes", "blank"],
  );
  for (const c of CARDS) {
    const l = prefill(c, c.script ? `C:\\Actions\\${c.script}` : "");
    assert.equal(l.chord, "", c.id);
    assert.equal(l.enabled, true, c.id);
    const saved = fromLinear(l, { id: "va_t1", template: c.id });
    assert.equal(saved.template, c.id);
    assert.deepEqual(toLinear(saved), l, c.id);
  }
  const by = Object.fromEntries(CARDS.map((c) => [c.id, prefill(c, "C:\\Actions\\x.py")]));
  assert.deepEqual(by.ticktick.primary, { kind: "script", url: "", path: "C:\\Actions\\x.py" });
  assert.deepEqual(by.ticktick.ai.fields.map((f) => f.name), ["title", "due", "list"]);
  assert.equal(by.agent.name, "Start Claude agent");
  assert.deepEqual(by.webhook.primary, { kind: "webhook", url: "" });
  assert.equal(actionStatus(by.webhook).text, "Off until you set a URL.");
  assert.deepEqual(by.blank, { name: "", enabled: true, chord: "", ai: null, primary: PASTE, also: null });
  assert.equal(actionStatus(by.notes).text, "Off until you set a shortcut.");
});

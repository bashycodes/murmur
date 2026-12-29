// Settings → Voice actions (D105's webhook, generalised). Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  addStep,
  afterMeeting,
  chordKeys,
  actionStatus as statusOf,
  draftProblem,
  editStep,
  ensureLayout,
  fieldsText,
  forSave,
  fromLinear,
  iconMatches,
  lastRuns,
  looksLikeUrl,
  MEETING_END,
  newActionId,
  newerStep,
  parseFields,
  redactUrl,
  pluginAccent,
  pluginChip,
  pluginDoes,
  pluginIcon,
  pluginSymbol,
  PLUGIN_ACCENTS,
  sourceName,
  stepLabel,
  tidyAction,
  triggerLabel,
} from "../dist/lib/voice-actions.js";

const hook = (url) => ({ kind: "webhook", url });
const PASTE = { kind: "paste", url: "" };
// The status reads the stored action; these tests build it from the
// gallery's pre-fill shape (`fromLinear`).
const actionStatus = (l) => statusOf(fromLinear(l, { id: "va_1" }));
const linear = (over = {}) => ({
  name: "Send",
  enabled: true,
  chord: "Ctrl+Alt+W",
  ai: null,
  primary: hook("https://hooks.example.com/in"),
  ...over,
});

test("off until the URL is set; no shortcut runs from Auto (D170)", () => {
  assert.deepEqual(actionStatus(linear({ primary: hook(""), chord: "" })), {
    ready: false,
    text: "Off until you set a URL.",
  });
  assert.equal(actionStatus(linear({ chord: "" })).ready, true);
  assert.match(actionStatus(linear({ chord: "" })).text, /^On, with no shortcut: the Auto plugin shortcut picks it\./);
  assert.deepEqual(actionStatus(linear({ primary: hook("  ") })), { ready: false, text: "Off until you set a URL." });
  assert.deepEqual(actionStatus(linear({ enabled: false })), { ready: false, text: "Switched off." });
  const s = actionStatus(linear({ primary: hook(" https://hooks.example.com/in ") }));
  assert.equal(s.ready, true);
  assert.match(s.text, /hold Ctrl\+Alt\+W/);
  assert.match(s.text, /https:\/\/hooks\.example\.com\/in and not pasted/);
});

test("the status names the sink, and a paste is not 'not pasted'", () => {
  const s = actionStatus(linear({ primary: PASTE }));
  assert.equal(s.text, "On: hold Ctrl+Alt+W and speak, or select text and tap it. The text is pasted where you are.");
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

test("the editor round-trips its one sink as the trigger's edge", () => {
  const l = linear();
  const a = fromLinear(l, { id: "va_ab12", template: "webhook", layout: { send: { x: 1 } } });
  assert.deepEqual(a.entry, ["send"]);
  assert.deepEqual(a.steps, [{ id: "send", kind: "webhook", url: "https://hooks.example.com/in", next: [] }]);
  assert.equal(a.id, "va_ab12");
  assert.equal(a.template, "webhook");
  assert.deepEqual(a.layout, { send: { x: 1 } }, "a graph editor's positions stay");
  assert.equal(pluginChip(a).output, "Webhook");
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
  const l = linear();
  const a = fromLinear({ ...l, primary: hook("https://hooks.example.com/new") }, saved);
  assert.deepEqual(a.entry, ["n1"]);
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
  const c = fromLinear({ ...l, ai: { prompt: "", fields: [{ name: "a" }] } }, { ...saved, steps: [...saved.steps, { id: "ai", kind: "x" }] });
  assert.equal(c.entry[0], "ai_2");
});

test("a newer app's step or trigger: on its chip, never 'ready'", () => {
  const a = fromLinear(linear(), { id: "va_1" });
  const chained = { ...a, steps: [{ ...a.steps[0], kind: "teleport", next: ["x"] }, { id: "x", kind: "paste", next: [] }] };
  assert.equal(pluginChip(chained).output, "Paste");
  assert.equal(statusOf(chained).ready, false);
  const wake = { ...a, trigger: { kind: "wake_word", phrase: "hey" } };
  assert.match(pluginChip(wake).label, /wake_word/);
  assert.equal(statusOf(wake).ready, false);
  assert.equal(statusOf({ ...a, steps: [], entry: [] }).text, "Off until you add an output: + Add step.");
});

test("a plugin for after meetings: webhook or script only, and it says when it starts (D217)", () => {
  const meeting = (over) => ({ ...fromLinear(linear(over), { id: "va_1" }), trigger: { kind: MEETING_END } });
  const a = meeting();
  assert.ok(afterMeeting(a));
  assert.equal(triggerLabel(a), "When a meeting ends");
  assert.equal(sourceName(a), "Meeting summary");
  assert.deepEqual(statusOf(a), {
    ready: true,
    text: "On: starts once after each meeting. Sends the title, start time, summary, action items and send time to https://hooks.example.com/in.",
  });
  assert.equal(pluginChip(a).label, "Edit Send: When a meeting ends, output Webhook");
  assert.deepEqual(forSave(a), { action: a, note: "" });
  assert.deepEqual(tidyAction(a).trigger, { kind: MEETING_END }, "no other key: core would read a newer build's");
  assert.equal(draftProblem({ ...a, entry: [] }), "Meeting summary needs a step to go to: select it and tick one under Goes to.");
  // Nobody is at the keyboard for a paste or a card: saved off, with why.
  for (const kind of ["paste", "popup"]) {
    const { action, note } = forSave(meeting({ primary: { kind, url: "" } }));
    assert.equal(action.enabled, false, kind);
    assert.equal(note, "Off until the output is a webhook or a script.");
  }
  // One a newer build narrowed is that build's: kept as saved, never on here.
  const newer = { ...a, trigger: { kind: MEETING_END, app: "x.exe" } };
  assert.equal(afterMeeting(newer), false);
  assert.equal(statusOf(newer).ready, false);
  assert.deepEqual(forSave(newer), { action: newer, note: "" });
});

test("a webhook after a meeting says what it sends: what its Body names, the transcript only then (D217)", () => {
  const says = (body, over = {}) => {
    const a = { ...fromLinear(linear(over), { id: "va_1" }), trigger: { kind: MEETING_END } };
    const steps = a.steps.map((s) => (s.kind === "webhook" && body !== undefined ? { ...s, body } : s));
    return statusOf({ ...a, steps }).text.replace("On: starts once after each meeting. ", "").replace(" to https://hooks.example.com/in.", "");
  };
  const all = "Sends the title, start time, summary, action items and send time";
  assert.equal(says(), all);
  assert.equal(says(" \n"), all, "a blank Body is none");
  assert.equal(says('{"t": "{{fields.meeting.title}}"}'), "Sends the title");
  // As core reads them: spaces inside, twice the same, and text = the summary.
  const body = '{"t": "{{ fields.meeting.title }}", "n": "{{text}} {{fields.meeting.summary}}", "all": "{{fields.meeting.transcript}}"}';
  assert.equal(says(body), "Sends the title, summary and transcript");
  assert.equal(says('{"at": "{{time}}", "in": "{{app}}", "x": "{{fields.nope}}"}'), "Sends the send time and app", "an unknown field is empty");
  assert.equal(says('{"done": true}'), "Sends only the Body's own text");
  const ai = { ai: { prompt: "", fields: [{ name: "topic" }] } };
  assert.equal(says(undefined, ai), "Asks AI, then sends the title, start time, summary, action items, AI fields and send time");
  assert.equal(says('{"t": "{{fields.topic}}"}', ai), "Asks AI, then sends the AI fields");
  const script = says(undefined, { primary: { kind: "script", url: "", path: "C:\\x\\note.py" } });
  assert.equal(script, "Gives everything but its Context, the transcript too, to note.py.");
  // Core trims what Unicode calls white space (Rust's `trim`), which isn't what JavaScript's does.
  const SPACES = "\t\n\v\f\r \u0085\u00a0\u1680\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007\u2008\u2009\u200a\u2028\u2029\u202f\u205f\u3000";
  for (let i = 0; i < 0x10000; i++) {
    if (i === 0x7d) continue; // "}" closes the placeholder
    const [c, space] = [String.fromCharCode(i), SPACES.includes(String.fromCharCode(i))];
    if (says(`{"t": "{{fields.meeting.transcript${c}}}"}`) !== (space ? "Sends the transcript" : "Sends only the Body's own text")) assert.fail(`U+${i.toString(16)}`);
  }
  assert.equal(says(SPACES), all, "a Body core calls blank");
  assert.equal(says('{"t": "{{fields.topic}}"}', { ai: { prompt: "", fields: [{ name: "topic\u0085" }] } }), "Asks AI, then sends the AI fields");
  const t = Date.now();
  assert.equal(says(`{"t": "${"{{".repeat(130_000)}"}`), "Sends only the Body's own text");
  assert.ok(Date.now() - t < 2000, "a file's Body can't hang the page");
});

test("a step or trigger core can't read is a newer app's, whatever its kind (D224)", () => {
  const a = fromLinear(linear({ ai: { prompt: "", fields: [{ name: "topic" }] } }), { id: "va_1" });
  const odd = (i, over) => ({ ...a, steps: a.steps.map((s, k) => (k === i ? { ...s, ...over } : s)) });
  const text = "A step needs a newer version of the app.";
  const meeting = { trigger: { kind: MEETING_END } };
  const ai = [{ fields: "topic" }, { fields: [null] }, { fields: [{ name: 5 }] }, { fields: [{ name: "a", hint: {} }] }, { fields: [{ name: "a", contact: "yes" }] }, { prompt: {} }];
  for (const b of [...ai.map((o) => odd(0, o)), ...[{ body: { a: 1 } }, { url: {} }, { kind: "script", path: 5 }].map((o) => odd(1, o))]) {
    for (const x of [b, { ...b, ...meeting }]) {
      const at = JSON.stringify(x);
      assert.deepEqual(statusOf(x), { ready: false, text }, at);
      assert.equal(pluginChip(x).needs, text, at);
      assert.deepEqual(forSave(x), { action: x, note: "" }, at);
      assert.deepEqual(tidyAction(x), x, at);
      assert.equal(draftProblem(x), null, at);
      assert.ok(x.steps.some((s) => stepLabel(s).endsWith("(newer app)")), at);
    }
  }
  const held = { ...a, trigger: { kind: "hold", chord: 5 } };
  assert.equal(pluginChip(held).needs, "Its trigger needs a newer version of the app.");
  assert.equal(triggerLabel(held), "Trigger “hold” (newer app)");
  assert.deepEqual(tidyAction(held), held);
});

test("the import preview says what a plugin for after meetings sends, also when it is off (D224)", async () => {
  const { meetingDoes } = await import("../dist/lib/voice-actions.js");
  const held = fromLinear(linear({ enabled: false }), { id: "va_1" });
  const a = { ...held, trigger: { kind: MEETING_END } };
  assert.equal(meetingDoes(a), "Sends the title, start time, summary, action items and send time to https://hooks.example.com/in");
  assert.equal(statusOf({ ...a, enabled: true }).text, `On: starts once after each meeting. ${meetingDoes(a)}.`);
  assert.equal(meetingDoes(held), "", "one that is held");
  const bare = (primary) => meetingDoes({ ...fromLinear(linear({ primary }), { id: "va_1" }), trigger: { kind: MEETING_END } });
  assert.match(bare(hook("")), / to a webhook$/);
  assert.equal(bare(PASTE), "", "it can't run after a meeting");
});

test("an imported webhook keeps its body and key header through an edit and a save (D256)", () => {
  const a = fromLinear({ name: "Capture", enabled: true, chord: "", ai: null, primary: { kind: "webhook", url: "https://hooks.example.com/in" } }, { id: "va_1" });
  a.steps[0] = { ...a.steps[0], body: '{"i": "{{id}}"}', key_header: "X-Api-Key" };
  const b = forSave(tidyAction({ ...editStep(a, a.steps[0].id, { url: "https://hooks.example.com/new" }), name: "Renamed" })).action;
  assert.deepEqual([b.steps[0].body, b.steps[0].key_header, b.steps[0].url], ['{"i": "{{id}}"}', "X-Api-Key", "https://hooks.example.com/new"]);
  assert.equal(editStep(b, b.steps[0].id, { kind: "paste" }).steps[0].key_header, undefined);
  assert.ok(newerStep({ id: "s", kind: "webhook", key_header: 5 }));
});

test("a webhook's body goes with its URL when the output changes kind (D217)", () => {
  const a = addStep({ ...fromLinear(linear(), { id: "va_1" }), entry: [], steps: [] }, "webhook");
  const b = editStep(a, "send", { url: "https://hooks.example.com/in", body: '{"t": "{{text}}"}' });
  assert.equal(b.steps[0].body, '{"t": "{{text}}"}');
  const s = editStep(b, "send", { kind: "script", path: "" }).steps[0];
  assert.deepEqual(Object.keys(s).sort(), ["id", "kind", "next", "path"]);
});

test("each plugin's last run after a meeting is its newest one that ran (D217)", () => {
  const run = (id, at_ms, text = "") => ({ id, at_ms, ok: true, text });
  const got = lastRuns([
    { plugins: [run("va_1", 0), run("va_2", 5, "older")] },
    {},
    { plugins: [run("va_2", 9, "newer")] },
    { plugins: [run("va_2", 7, "between")] },
  ]);
  assert.deepEqual([...got], [["va_2", run("va_2", 9, "newer")]], "waiting (0) is no run");
});

test("a phone-only Tasker output is kept and labelled, never ready", () => {
  const a = fromLinear(linear(), { id: "va_1" });
  const tasker = { ...a, steps: [{ id: "send", kind: "tasker", next: [] }] };
  assert.equal(pluginChip(tasker).output, "Send to Tasker (phone only)");
  assert.equal(pluginDoes(tasker), "Send to Tasker (phone only)");
  assert.deepEqual(statusOf(tasker), { ready: false, text: "Sends to Tasker on the phone: it never runs on this PC." });
  assert.deepEqual(tidyAction(tasker).steps, tasker.steps);
});

test("every plugin runs on what is said or on selected text; an older runs_on changes nothing (D190)", () => {
  const plain = fromLinear(linear({ chord: "Win+Shift+Q", primary: { kind: "paste", url: "" }, ai: { prompt: "Fix it.", fields: [{ name: "text" }] } }), { id: "va_2" });
  const old = { ...plain, runs_on: "selection" };
  assert.deepEqual(statusOf(old), statusOf(plain));
  assert.deepEqual(statusOf(old), {
    ready: true,
    text: "On: hold Win+Shift+Q and speak, or select text and tap it. Ask AI, then what it wrote is pasted where you are.",
  });
  assert.equal(triggerLabel(old), "Hold Win+Shift+Q");
  const bare = { ...old, trigger: { kind: "hold", chord: "" } };
  assert.deepEqual(statusOf(bare), { ready: true, text: "On, with no shortcut: the Auto plugin shortcut picks it. Ask AI, then what it wrote is pasted where you are." });
});

test("a phone-app output is kept and labelled phone only, never ready", () => {
  const a = fromLinear(linear(), { id: "va_1" });
  const cal = { ...a, steps: [{ id: "send", kind: "system", action: "calendar", next: [] }] };
  assert.equal(pluginChip(cal).output, "Calendar event (phone only)");
  assert.equal(pluginDoes(cal), "Calendar event (phone only)");
  assert.deepEqual(statusOf(cal), { ready: false, text: "Opens an app on the phone: it never runs on this PC." });
  assert.deepEqual(tidyAction(cal).steps, cal.steps);
  const newer = { ...a, steps: [{ id: "send", kind: "system", action: "notes_app", next: [] }] };
  assert.equal(pluginDoes(newer), "Phone app (phone only)");
});

test("a script sink keeps its full path and says what it runs", () => {
  const script = (path) => ({ kind: "script", url: "", path });
  const l = linear({ primary: script("C:\\Tools\\note.py") });
  const a = fromLinear(l, { id: "va_s1" });
  assert.deepEqual(a.steps[0], { id: "send", kind: "script", path: "C:\\Tools\\note.py", next: [] });
  assert.equal(pluginChip(a).output, "Script");
  assert.match(actionStatus(l).text, /given to note\.py and not pasted/);
  assert.deepEqual(actionStatus(linear({ primary: script(" ") })), { ready: false, text: "Off until you choose a script." });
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

test("an AI step comes first and its fields edge to the sink", () => {
  const ai = { prompt: " A task. ", fields: [{ name: "title" }, { name: "due", hint: "YYYY-MM-DD or null" }] };
  const l = linear({ ai });
  const a = fromLinear(l, { id: "va_t1" });
  assert.deepEqual(a.entry, ["ai"]);
  assert.deepEqual(a.steps[0], {
    id: "ai",
    kind: "interpret",
    prompt: "A task.",
    fields: [{ name: "title" }, { name: "due", hint: "YYYY-MM-DD or null" }],
    next: ["send"],
  });
  assert.equal(a.steps.length, 2);
  assert.match(actionStatus(l).text, /Ask AI, then the text is sent to/);
  // A paste pastes the AI step's text field (D164).
  assert.match(actionStatus(linear({ ai, primary: PASTE })).text, /Ask AI, then what it wrote is pasted where you are\.$/);
  // Switching it off drops the step; the sinks keep their ids.
  const b = fromLinear({ ...l, ai: null }, a);
  assert.deepEqual(b.entry, ["send"]);
  assert.equal(b.steps.length, 1);
  // No fields, or two with one name: not ready.
  assert.equal(actionStatus(linear({ ai: { prompt: "", fields: [] } })).ready, false);
  assert.equal(actionStatus(linear({ ai: { prompt: "", fields: [{ name: "a" }, { name: "a" }] } })).ready, false);
});

test("the fields box reads one field per line with an optional hint", () => {
  const f = parseFields(" title \r\n\ndue: YYYY-MM-DD or null\n where");
  assert.deepEqual(f, [{ name: "title" }, { name: "due", hint: "YYYY-MM-DD or null" }, { name: "where" }]);
  assert.equal(fieldsText(f), "title\ndue: YYYY-MM-DD or null\nwhere");
  assert.deepEqual(parseFields(fieldsText(f)), f);
  // A hint may hold `;`.
  assert.deepEqual(parseFields("until: HH:mm; null if a length was said"), [{ name: "until", hint: "HH:mm; null if a length was said" }]);
});

test("open and save without a change keeps what the editor doesn't show", () => {
  const plugin = (...fields) => ({
    id: "va_1",
    name: "Message",
    enabled: true,
    confirm: true,
    from_a_newer_app: { a: 1 },
    trigger: { kind: "hold", chord: "Ctrl+Alt+M" },
    entry: ["ai"],
    layout: { ai: { x: 222, y: 80 }, send: { x: 444, y: 80 } },
    steps: [
      { id: "ai", kind: "interpret", prompt: "A message.", fields, retries: 2, next: ["send"] },
      { id: "send", kind: "webhook", url: "https://hooks.example.com/in", headers: { "X-Example": "1" }, next: [] },
    ],
  });
  for (const f of [
    { name: "to", contact: true },
    { name: "to", hint: "a first name", contact: true },
    { name: "to", from_a_newer_app: [1] },
  ]) {
    const a = plugin(f, { name: "message" });
    assert.deepEqual(forSave(ensureLayout(tidyAction(ensureLayout(structuredClone(a))))), { action: a, note: "" });
  }
});

test("the fields box keeps a field's other entries by its name, never another's", () => {
  const old = [{ name: "to", contact: true }, { name: "when", hint: "HH:mm", from_a_newer_app: 1 }, { name: "message" }];
  const [to, when, message] = old;
  assert.deepEqual(parseFields(fieldsText(old), old), old);
  // A hint edited, added or cleared; the lines in another order; one deleted.
  assert.deepEqual(parseFields("to: a first name\nwhen\nmessage", old), [{ ...to, hint: "a first name" }, { name: "when", from_a_newer_app: 1 }, message]);
  assert.deepEqual(parseFields("message\nwhen: HH:mm\nto", old), [message, when, to]);
  assert.deepEqual(parseFields("when: HH:mm\nmessage", old), [when, message]);
  // Another name is another field, also in the same line.
  assert.deepEqual(parseFields("recipient\nwhen: HH:mm\nmessage", old), [{ name: "recipient" }, when, message]);
  assert.deepEqual(parseFields("message\nto", old), [message, to]);
});

test("every template's fields survive the fields box", async () => {
  const { CARDS, prefill } = await import("../dist/lib/voice-action-templates.js");
  for (const c of CARDS) {
    const fields = prefill(c).ai?.fields;
    if (fields) assert.deepEqual(parseFields(fieldsText(fields)), fields, c.id);
  }
});

test("W11: each template has its own Use when example and sample", async () => {
  const { CARDS, EXAMPLES, FALLBACK_SAMPLE, sampleFor, useWhenHint } = await import("../dist/lib/voice-action-templates.js");
  const ids = CARDS.map((c) => c.id).filter((id) => id !== "blank");
  assert.deepEqual(Object.keys(EXAMPLES).sort(), ids.sort(), "one entry per template but Blank");
  const samples = Object.values(EXAMPLES).map(([, s]) => s);
  assert.equal(new Set(samples).size, samples.length, "no two templates share a sample");
  assert.equal(useWhenHint("polish", "Polish"), "e.g. I ask to polish selected text");
  assert.equal(sampleFor("polish"), "so um the review moved to thursday i think");
  // A custom plugin: from its name; the sample falls back.
  assert.equal(useWhenHint(undefined, " Meal plan "), "e.g. I ask for “Meal plan”");
  assert.equal(useWhenHint("blank", ""), "e.g. I ask to send it to my notes");
  assert.equal(sampleFor(undefined), FALLBACK_SAMPLE);
});

test("each template opens a laid-out graph core would save", async () => {
  const { CARDS, prefill, templateAction } = await import("../dist/lib/voice-action-templates.js");
  assert.deepEqual(
    CARDS.map((c) => c.id),
    ["blank", "ticktick", "agent", "webhook", "script", "notes", "polish", "prompt_builder"],
  );
  for (const c of CARDS) {
    const l = prefill(c, c.script ? `C:\\Actions\\${c.script}` : "");
    assert.equal(l.chord, "", c.id);
    assert.equal(l.enabled, true, c.id);
    const saved = templateAction(c, c.script ? `C:\\Actions\\${c.script}` : "", "va_t1");
    assert.equal(saved.template, c.id);
    assert.deepEqual(ensureLayout(saved), saved, `${c.id} is laid out`);
    // Blank leaves the name to the user; that is all it lacks.
    const named = c.id === "blank" ? { ...saved, name: "Sample" } : saved;
    assert.equal(draftProblem(tidyAction(named)), null, c.id);
    if (c.id === "blank") assert.equal(draftProblem(saved), "Give the plugin a name.");
    // W16: until Save or leaving the field, a missing name isn't said.
    if (c.id === "blank") assert.equal(draftProblem(saved, false), null);
    const outs = saved.steps.filter((s) => ["paste", "webhook", "script"].includes(s.kind));
    assert.deepEqual(outs.map((s) => s.kind), [l.primary.kind], c.id);
    assert.equal(saved.steps.length, l.ai ? 2 : 1, c.id);
  }
  const by = Object.fromEntries(CARDS.map((c) => [c.id, prefill(c, "C:\\Actions\\x.py")]));
  assert.deepEqual(by.ticktick.primary, { kind: "script", url: "", path: "C:\\Actions\\x.py" });
  assert.deepEqual(by.ticktick.ai.fields.map((f) => f.name), ["title", "due", "list"]);
  assert.equal(by.agent.name, "Start Claude agent");
  // D189: D32's built-in transforms, now selected-text templates.
  const polish = templateAction(CARDS.find((c) => c.id === "polish"), "", "va_t2");
  assert.equal(polish.runs_on, undefined, "D190: no longer written");
  assert.equal(polish.name, "Polish");
  assert.deepEqual(by.webhook.primary, { kind: "webhook", url: "" });
  assert.equal(actionStatus(by.webhook).text, "Off until you set a URL.");
  assert.deepEqual(by.blank, { name: "", enabled: true, chord: "", ai: null, primary: PASTE });
  assert.match(actionStatus(by.notes).text, /^On, with no shortcut/);
});

test("a plugin card's icon and line come from what it does, never its name", () => {
  const step = (id, kind, extra = {}) => ({ id, kind, next: [], ...extra });
  const act = (steps, name = "Anything") => ({ id: "va_x", name, enabled: true, trigger: { kind: "hold", chord: "Ctrl+Alt+K" }, entry: [], steps });
  const ai = step("ai", "interpret", { fields: [{ name: "title" }] });
  assert.equal(pluginIcon(act([step("s", "script")], "Paste me")), "script");
  assert.equal(pluginIcon(act([step("p", "popup")])), "popup");
  assert.equal(pluginIcon(act([step("w", "webhook")])), "webhook");
  assert.equal(pluginIcon(act([step("p", "paste")])), "paste");
  // Several outputs: the first that isn't paste.
  assert.equal(pluginIcon(act([step("p", "paste"), step("w", "webhook"), step("s", "script")])), "webhook");
  // Only paste after an AI step: the AI step.
  assert.equal(pluginIcon(act([ai, step("p", "paste")])), "ai");
  assert.equal(pluginIcon(act([ai, step("s", "script")])), "script");
  assert.equal(pluginIcon(act([])), "flow");
  assert.equal(pluginDoes(act([step("s", "script")])), "Runs a script");
  assert.equal(pluginDoes(act([step("p", "popup")])), "Shows in a card");
  assert.equal(pluginDoes(act([step("p", "paste"), step("w", "webhook")])), "Pastes where you are and sends to a webhook");
  assert.equal(
    pluginDoes(act([ai, step("p", "paste"), step("w", "webhook"), step("s", "script")])),
    "Ask AI, then pastes where you are, sends to a webhook and runs a script",
  );
  assert.equal(pluginDoes(act([ai])), "No output yet");
  assert.equal(pluginChip(act([step("p", "paste"), step("w", "webhook")])).output, "Paste and Webhook");
});

test("a plugin's card colour: stable per id, from the palette, spread over new ids", () => {
  assert.equal(pluginAccent("va_ab12"), pluginAccent("va_ab12"));
  const seen = new Set();
  for (let i = 0; i < 30; i++) {
    const c = pluginAccent(`va_${i.toString(36).padStart(4, "0")}`);
    assert.ok(PLUGIN_ACCENTS.includes(c), c);
    seen.add(c);
  }
  assert.equal(seen.size, PLUGIN_ACCENTS.length, "every colour gets used");
});

test("the plugins file: its name, each row's line and the import counts (D155)", async () => {
  const { importCounts, importWhy, pluginsFileName } = await import("../dist/lib/voice-actions.js");
  assert.equal(pluginsFileName(new Date(2026, 11, 7, 23, 59)), "murmur-plugins-2026-12-07.json");
  const row = (id, match, choices, existing_name = "") => ({ id, name: id, match, existing_id: "", existing_name, choice: choices[0], choices });
  const rows = [
    row("a", "new", ["add", "skip"]),
    row("b", "same_id", ["replace", "skip"], "Notes"),
    row("c", "same_name", ["keep_both", "replace", "skip"], "Lights"),
  ];
  assert.equal(importWhy(rows[1]), "An update of your “Notes”");
  assert.equal(importWhy(rows[2]), "You have another plugin named “Lights”");
  assert.equal(importCounts(rows, {}), "2 new, 1 replaced");
  assert.equal(importCounts(rows, { b: "skip", c: "replace" }), "1 new, 1 replaced, 1 skipped");
  assert.equal(importCounts(rows, { a: "skip", b: "skip", c: "skip" }), "3 skipped");
  assert.equal(importCounts([], {}), "Nothing to import");
});

test("the server's plugins: no button without any, and the updates in its name (D224)", async () => {
  const { serverLabel } = await import("../dist/lib/voice-actions.js");
  const row = (match, choice) => ({ id: "a", name: "a", match, existing_id: "", existing_name: "", choice, choices: [choice] });
  assert.equal(serverLabel([]), null);
  assert.equal(serverLabel([row("new", "add"), row("same_id", "skip")]), "From your Murmur server…");
  assert.equal(serverLabel([row("same_id", "replace")]), "From your Murmur server (1 update)…");
  assert.equal(serverLabel([row("same_id", "replace"), row("same_id", "replace")]), "From your Murmur server (2 updates)…");
});

test("a plugin's icon (D191): a listed id gives its path, none or an unknown id the default", async () => {
  const { PLUGIN_ICONS } = await import("../dist/lib/plugin-icons.js");
  const ids = Object.keys(PLUGIN_ICONS);
  assert.ok(ids.length >= 60 && ids.length <= 120, `${ids.length} icons`);
  assert.ok(ids.every((id) => /^[a-z][a-z0-9_]*$/.test(id)));
  assert.equal(pluginSymbol({ icon: "alarm" }), PLUGIN_ICONS.alarm);
  for (const icon of [undefined, "", "from_a_newer_list", "constructor", "__proto__"]) assert.equal(pluginSymbol({ icon }), null, String(icon));
});

test("the icon search matches word starts, in list order", () => {
  assert.ok(iconMatches("").length > 60);
  assert.ok(iconMatches("cal").includes("calendar_month"));
  assert.ok(iconMatches("do not").includes("do_not_disturb_on"));
  assert.ok(!iconMatches("endar").includes("calendar_month"));
  assert.deepEqual(iconMatches("zzz"), []);
});

test("templates bring a default icon from the list", async () => {
  const { CARDS, templateAction } = await import("../dist/lib/voice-action-templates.js");
  const { PLUGIN_ICONS } = await import("../dist/lib/plugin-icons.js");
  for (const c of CARDS) {
    const a = templateAction(c, "", "va_i1");
    if (c.id === "blank") assert.equal(a.icon, undefined);
    else assert.ok(Object.hasOwn(PLUGIN_ICONS, a.icon), c.id);
  }
});

test("a chord splits into its keys, the + key included", () => {
  assert.deepEqual(chordKeys("Ctrl+Alt+Q"), ["Ctrl", "Alt", "Q"]);
  assert.deepEqual(chordKeys("Ctrl + Win + Shift"), ["Ctrl", "Win", "Shift"]);
  assert.deepEqual(chordKeys("Ctrl++"), ["Ctrl", "+"]);
  assert.deepEqual(chordKeys("Ctrl+Alt++"), ["Ctrl", "Alt", "+"]);
  assert.deepEqual(chordKeys(""), []);
});

test("templates say what they do in plain words and set their variables on the script step (D197)", async () => {
  const { CARDS, setupFor } = await import("../dist/lib/voice-action-templates.js");
  for (const c of CARDS) assert.doesNotMatch(c.desc, /[A-Z]{3,}_|claude -p|POST|JSON/, c.id);
  assert.deepEqual(setupFor("ticktick").map((f) => [f.env, f.kind]), [["TICKTICK_TOKEN", "secret"]]);
  assert.deepEqual(setupFor("agent").map((f) => [f.env, f.kind]), [["MURMUR_AGENT_DIR", "folder"]]);
  assert.deepEqual(setupFor("notes").map((f) => [f.env, f.kind]), [["MURMUR_NOTES_FILE", "file"]]);
  assert.deepEqual(setupFor("blank"), []);
  assert.deepEqual(setupFor(undefined), []);
  // Changing the output's kind drops the script's env.
  const a = { id: "va_1", name: "N", enabled: true, trigger: { kind: "hold", chord: "" }, entry: ["s"], steps: [{ id: "s", kind: "script", path: "C:\\n.py", env: { MURMUR_NOTES_FILE: "C:\\n.md" }, next: [] }] };
  const { editStep } = await import("../dist/lib/voice-actions.js");
  assert.equal(editStep(a, "s", { path: "C:\\m.py" }).steps[0].env.MURMUR_NOTES_FILE, "C:\\n.md");
  assert.equal(editStep(a, "s", { kind: "paste" }).steps[0].env, undefined);
});

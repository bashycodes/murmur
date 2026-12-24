// Plugins (formerly a Settings page): a main page next to Style, old links
// still open it, and the UI never says the old name. Runs on the built
// dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { MAIN_NAV, SETTINGS_NAV } from "../dist/nav.js";
import { router } from "../dist/lib/router.js";
import { pluginsPage } from "../dist/pages/plugins.js";

const SRC = fileURLToPath(new URL("../src/", import.meta.url));

test("the Plugins page is a main page with the id plugins", () => {
  assert.equal(pluginsPage.id, "plugins");
  assert.equal(pluginsPage.area, "main");
});

test("the old settings-voice-actions link opens Plugins", () => {
  router.register({ id: "plugins", area: "main", template: "" });
  router.go("settings-voice-actions");
  assert.equal(router.active(), "plugins");
});

test("the sidebar lists Plugins between Style and Notes, Settings has no entry", () => {
  const main = MAIN_NAV.map((n) => n.page);
  const i = main.indexOf("plugins");
  assert.deepEqual(main.slice(i - 1, i + 2), ["style", "plugins", "scratchpad"]);
  const settings = SETTINGS_NAV.flatMap(([, items]) => items.map((n) => n.page));
  assert.ok(settings.length > 0 && !settings.includes("plugins") && !settings.includes("settings-voice-actions"));
});

test("no UI source says voice action", () => {
  const files = readdirSync(SRC, { recursive: true }).filter((f) => f.endsWith(".ts"));
  for (const f of files) assert.doesNotMatch(readFileSync(join(SRC, f), "utf8"), /voice actions?/i, f);
});

test("one card (a labelled button) per saved plugin, which opens its editor", async () => {
  const { chips } = await import("../dist/pages/plugins.js");
  // Just enough DOM for `el()`: chips are built, never attached.
  const node = (tag) => ({
    tag,
    kids: [],
    attrs: {},
    on: {},
    textContent: "",
    append(...k) {
      this.kids.push(...k);
    },
    setAttribute(k, v) {
      this.attrs[k] = v;
    },
    addEventListener(t, f) {
      this.on[t] = f;
    },
    classList: {
      toggle(c, on) {
        this.set = { ...this.set, [c]: on };
      },
    },
  });
  globalThis.document = { createElement: node };
  const plugin = (id, name, chord, enabled, kind) => ({
    id,
    name,
    enabled,
    trigger: { kind: "hold", chord },
    entry: ["send"],
    steps: [{ id: "send", kind, next: [] }],
  });
  const items = [
    plugin("va_a1", "Notes", "Ctrl+Alt+N", true, "script"),
    plugin("va_b2", "Hook", "", false, "webhook"),
    plugin("va_c3", "Paste", "Ctrl+Alt+P", true, "paste"),
  ];
  items[0].steps[0].path = "C:\\Actions\\note.py";
  items[1].steps[0].url = "https://hooks.example.com/in";
  // D191: its own icon; one this build doesn't have shows the output's.
  items[1].icon = "alarm";
  items[2].icon = "from_a_newer_list";
  const opened = [];
  const toggled = [];
  try {
    const cs = chips(items, (id) => opened.push(id), (a, on) => toggled.push([a.id, on]));
    assert.equal(cs.length, items.length);
    // Each chip: a button that opens the editor, and a switch beside it (not inside).
    const bs = cs.map((c) => c.kids[0]);
    const sw = cs.map((c) => c.kids[1]);
    assert.ok(bs.every((b) => b.tag === "button" && b.type === "button" && !b.kids.some((k) => k.tag === "input")));
    assert.ok(sw.every((s) => s.tag === "input" && s.type === "checkbox" && s.attrs.role === "switch"));
    assert.deepEqual(sw.map((s) => s.checked), [true, false, true]);
    assert.equal(sw[1].attrs["aria-label"], "Hook on");
    assert.equal(bs[0].attrs["aria-label"], "Edit Notes: Ctrl+Alt+N, output Script");
    assert.equal(bs[1].attrs["aria-label"], "Edit Hook: no shortcut, output Webhook");
    const text = (n) => n.textContent + n.kids.map(text).join("");
    assert.equal(text(bs[0]), "NotesRuns a scriptCtrlAltN");
    // Off with no shortcut (D170: no shortcut alone is fine).
    assert.equal(text(bs[1]), "HookSends to a webhookNo shortcut");
    // Icon from what it does, colour from the id; off is a class (grey).
    assert.match(bs[0].kids[0].innerHTML, /<svg class="fl-icon"/);
    assert.match(bs[1].kids[0].innerHTML, /<svg class="fl-icon is-symbol" viewBox="0 -960 960 960"/);
    assert.match(bs[2].kids[0].innerHTML, /<svg class="fl-icon" viewBox="0 0 24 24"/);
    assert.match(bs[0].kids[0].className, /^lw-plugin-chip-icon is-(fathom|dawn|glow)$/);
    assert.deepEqual(cs.map((c) => c.className), ["lw-plugin-chip", "lw-plugin-chip is-off", "lw-plugin-chip"]);
    bs[2].on.click();
    assert.deepEqual(opened, ["va_c3"]);
    sw[1].checked = true;
    sw[1].on.change();
    assert.deepEqual(toggled, [["va_b2", true]]);
    assert.deepEqual(cs[1].classList.set, { "is-off": false }, "the card stops looking off at once");
    assert.deepEqual(opened, ["va_c3"], "the switch doesn't open the editor");
    // D217: a plugin for after meetings says how its last one went.
    const after = { ...items[1], enabled: true, trigger: { kind: "meeting_end" } };
    const run = { id: "va_b2", at_ms: Date.now(), ok: false, text: "Didn't run: the summary failed" };
    const [m, held] = chips([after, items[0]], () => {}, () => {}, new Map([["va_b2", run], ["va_a1", run]])).map((c) => c.kids[0]);
    assert.match(text(m), /^HookSends to a webhookLast meeting, .+: Didn't run: the summary failedWhen a meeting ends$/);
    assert.match(m.attrs["aria-label"], /^Edit Hook: When a meeting ends, output Webhook\. Last meeting, .+failed$/);
    assert.equal(text(held), "NotesRuns a scriptCtrlAltN", "only for that trigger");
  } finally {
    delete globalThis.document;
  }
});

test("the editor is a full view of the page with a way back, not a dialog", () => {
  const t = pluginsPage.template;
  // A dialog's 480px cap squeezed the graph to a sliver.
  assert.match(t, /\bid="va_graph"/);
  for (const [d] of t.matchAll(/<dialog\b[\s\S]*?<\/dialog>/g)) assert.doesNotMatch(d, /\bid="va_graph"/);
  assert.match(t, /<[^>]*\bid="va_home"/);
  assert.match(t, /<[^>]*\bid="va_editor"[^>]*\bhidden\b/);
  assert.match(t, /<button\b[^>]*\bid="va_back"/);
});

test("the name and the on switch sit above the graph, outside the step panel (D139)", () => {
  const t = pluginsPage.template;
  const aside = t.match(/<aside\b[\s\S]*?<\/aside>/)[0];
  for (const id of ["va_name", "va_enabled"]) {
    assert.match(t, new RegExp(`id="${id}"`));
    assert.doesNotMatch(aside, new RegExp(`id="${id}"`), id);
    assert.ok(t.indexOf(`id="${id}"`) < t.indexOf('id="va_graph"'), id);
  }
  // The shortcut stays with the trigger node.
  assert.match(aside, /id="va_chord"/);
  // W11: no example chord, which another plugin may already use.
  assert.match(aside, /id="va_chord" placeholder="Press keys…"/);
  assert.match(t, /id="va_use_warn">Fill this in so Auto knows when to pick it\.</);
});

test("Esc with a test's bubble up only closes the bubble (D139)", async () => {
  const { escTarget } = await import("../dist/pages/plugins.js");
  assert.equal(escTarget(false, true, Infinity), "bubble");
  assert.equal(escTarget(true, true, Infinity), "bubble", "not the menu either");
  // The bar may say it rested before the keydown arrives.
  assert.equal(escTarget(false, false, 40), "bubble");
  assert.equal(escTarget(true, false, Infinity), "menu");
  assert.equal(escTarget(false, false, Infinity), "editor");
});

test("Save keeps the editor open and says Saved; Test runs the draft (D139)", () => {
  const src = readFileSync(join(SRC, "pages/plugins.ts"), "utf8");
  const save = src.slice(src.indexOf("async function saveEditor"), src.indexOf("async function deleteEditing"));
  assert.doesNotMatch(save, /showEditor\(false\)/);
  assert.match(save, /flashSaved\(\)/);
  assert.match(pluginsPage.template, /id="va_saved"[^>]*role="status"/);
  // In its own slot, so "Saved" never moves the buttons.
  assert.match(pluginsPage.template, /<span class="lw-pge-saved-slot"><span class="lw-pge-saved" id="va_saved"/);
  // Test sends the draft itself and never asks to save first.
  assert.match(src, /invoke\("voice_action_test", \{ action,/);
  assert.doesNotMatch(src, /Save (the plugin )?to test/);
});

test("the fields box keeps what it doesn't show of the plugin as opened or last saved, never of a deleted step", () => {
  const src = readFileSync(join(SRC, "pages/plugins.ts"), "utf8");
  const body = (from, to) => src.slice(src.indexOf(from), src.indexOf(to));
  assert.match(src, /listen<HTMLTextAreaElement>\("va_ai_fields", "input", .*parseFields\(t\.value, keptFields\.get\(sel\)\)/);
  assert.match(body("function open(", "function showEditor("), /draft = [\s\S]*\bkeepFields\(\);/);
  assert.match(body("async function saveEditor", "async function deleteEditing"), /draft = [\s\S]*\bkeepFields\(\);/);
  assert.match(src, /keptFields\.delete\(sel\);\s*draft = removeStep\(draft, sel\);/);
});

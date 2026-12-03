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

test("the sidebar lists Plugins between Style and Transforms, Settings has no entry", () => {
  const main = MAIN_NAV.map((n) => n.page);
  const i = main.indexOf("plugins");
  assert.deepEqual(main.slice(i - 1, i + 2), ["style", "plugins", "transforms"]);
  const settings = SETTINGS_NAV.flatMap(([, items]) => items.map((n) => n.page));
  assert.ok(settings.length > 0 && !settings.includes("plugins") && !settings.includes("settings-voice-actions"));
});

test("no UI source says voice action", () => {
  const files = readdirSync(SRC, { recursive: true }).filter((f) => f.endsWith(".ts"));
  for (const f of files) assert.doesNotMatch(readFileSync(join(SRC, f), "utf8"), /voice actions?/i, f);
});

test("one chip (a labelled button) per saved plugin, which opens its editor", async () => {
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
    assert.equal(bs[1].attrs["aria-label"], "Edit Hook: no shortcut, output Webhook. Off until you set a shortcut.");
    const text = (n) => n.textContent + n.kids.map(text).join("");
    assert.equal(text(bs[0]), "NotesCtrlAltNScript");
    // Not ready: said in words, not only by colour.
    assert.equal(text(bs[1]), "HookNo shortcutWebhookOff until you set a shortcut.");
    bs[2].on.click();
    assert.deepEqual(opened, ["va_c3"]);
    sw[1].checked = true;
    sw[1].on.change();
    assert.deepEqual(toggled, [["va_b2", true]]);
    assert.deepEqual(opened, ["va_c3"], "the switch doesn't open the editor");
  } finally {
    delete globalThis.document;
  }
});

test("the editor is a full view of the page with a way back, not a dialog", () => {
  const t = pluginsPage.template;
  // A dialog's 480px cap squeezed the graph to a sliver.
  assert.doesNotMatch(t, /<dialog[^>]*id="va_(dlg|editor)"/);
  assert.match(t, /<div class="lw-page" id="va_home">/);
  assert.match(t, /<div class="lw-pge-page" id="va_editor"[^>]* hidden>/);
  assert.match(t, /id="va_back">← Plugins</);
  const css = readFileSync(fileURLToPath(new URL("../dist/pages/plugins.css", import.meta.url)), "utf8");
  assert.doesNotMatch(css, /\.lw-pge-page[^{]*\{[^}]*max-width/);
});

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
  const opened = [];
  try {
    const bs = chips(items, (id) => opened.push(id));
    assert.equal(bs.length, items.length);
    assert.ok(bs.every((b) => b.tag === "button" && b.type === "button"));
    assert.equal(bs[0].attrs["aria-label"], "Edit Notes: Ctrl+Alt+N, on, output Script");
    assert.equal(bs[1].attrs["aria-label"], "Edit Hook: no shortcut, off, output Webhook");
    const text = (n) => n.textContent + n.kids.map(text).join("");
    assert.equal(text(bs[0]), "NotesCtrlAltNOnScript");
    assert.equal(text(bs[1]), "HookNo shortcutOffWebhook");
    bs[2].on.click();
    assert.deepEqual(opened, ["va_c3"]);
  } finally {
    delete globalThis.document;
  }
});

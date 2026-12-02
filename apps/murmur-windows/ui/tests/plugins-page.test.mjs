// Plugins (formerly a Settings page): a main page next to Style, old links
// still open it, and the UI never says the old name. Runs on the built
// dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { router } from "../dist/lib/router.js";
import { settingsVoiceActionsPage } from "../dist/pages/settings/voice-actions.js";

const SRC = new URL("../src/", import.meta.url).pathname;

test("the Plugins page is a main page with the id plugins", () => {
  assert.equal(settingsVoiceActionsPage.id, "plugins");
  assert.equal(settingsVoiceActionsPage.area, "main");
});

test("the old settings-voice-actions link opens Plugins", () => {
  router.register({ id: "plugins", area: "main", template: "" });
  router.go("settings-voice-actions");
  assert.equal(router.active(), "plugins");
});

test("the sidebar lists Plugins between Style and Transforms, Settings has no entry", () => {
  const shell = readFileSync(join(SRC, "settings.ts"), "utf8");
  const at = (page) => shell.indexOf(`{ page: "${page}"`);
  assert.ok(at("style") > 0 && at("style") < at("plugins") && at("plugins") < at("transforms"));
  assert.equal(at("settings-voice-actions"), -1);
});

test("no UI source says voice action", () => {
  const files = readdirSync(SRC, { recursive: true }).filter((f) => f.endsWith(".ts"));
  for (const f of files) assert.doesNotMatch(readFileSync(join(SRC, f), "utf8"), /voice actions?/i, f);
});

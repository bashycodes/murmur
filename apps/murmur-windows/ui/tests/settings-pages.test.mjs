// The settings that used to sit under General and System, regrouped into
// Dictation, Shortcuts, Read aloud and Appearance and app: every control
// (by its saved id) is on exactly one of those pages. Runs on the built
// dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { settingsAppPage } from "../dist/pages/settings/app.js";
import { settingsDictationPage } from "../dist/pages/settings/dictation.js";
import { settingsReadAloudPage } from "../dist/pages/settings/read-aloud.js";
import { settingsShortcutsPage } from "../dist/pages/settings/shortcuts.js";
import { functionPages, settingsFunctionsPage } from "../dist/pages/settings/functions.js";

const PAGES = [settingsDictationPage, settingsShortcutsPage, settingsReadAloudPage, settingsAppPage, settingsFunctionsPage, ...functionPages];

// Every control the old General and System pages had; features/general.ts
// and features/engines.ts find them by these ids.
const IDS = {
  "settings-shortcuts": [
    "ptt", "hands_free", "command", "translate", "paste_last",
    "copy_last", "auto", "scratchpad", "new_note", "meeting", "open_settings_keys", "keys_help",
  ],
  "settings-dictation": [
    "microphone", "language_pick", "languages", "hands_free_silence_s", "max_dictation_minutes",
    "live_preview", "enable_sounds", "mute_audio_while_dictating", "paste_method",
    "restore_clipboard", "learn_from_edits",
  ],
  "settings-read-aloud": ["read_aloud_speed"],
  // D177, D194: a function's own options sit on its page under Functions.
  "settings-fn-translate": ["translate_to"],
  "settings-fn-read-aloud": ["read_aloud_voice", "read_aloud_server_model", "read_aloud_server_voice"],
  "settings-fn-summaries": ["summary_prompt", "summary_prompt_reset"],
  "settings-app": ["theme", "launch_at_login", "run_setup"],
};

const count = (template, id) => template.split(`id="${id}"`).length - 1;

test("every setting is on exactly one page, the page it is listed under", () => {
  for (const [page, ids] of Object.entries(IDS)) {
    for (const id of ids) {
      const where = PAGES.map((p) => [p.id, count(p.template, id)]).filter(([, n]) => n > 0);
      assert.deepEqual(where, [[page, 1]], id);
    }
  }
});

test("no page saves a field that is not on the list (a new row gets a home here)", () => {
  const listed = new Set(Object.values(IDS).flat());
  for (const p of PAGES) {
    for (const [, id] of p.template.matchAll(/id="([^"]+)"[^>]*data-save=/g)) assert.ok(listed.has(id), `${p.id}: ${id}`);
  }
});

// D138: settings with a fixed value are gone from every settings page, and
// so is the Developer page (its search entries come from the templates).
test("the fixed settings and the Developer page are gone", async () => {
  const dir = new URL("../dist/pages/settings/", import.meta.url);
  const all = [];
  for (const f of readdirSync(fileURLToPath(dir)).filter((f) => f.endsWith(".js"))) {
    for (const v of Object.values(await import(new URL(f, dir).href)).flat()) if (v?.template) all.push(v);
  }
  assert.ok(!all.some((p) => p.id === "settings-developer"));
  const gone = [
    "show_murmur_bar_always", "dev_show_engine_badge", "cancel", "dev_parakeet_decoding", "use_ax_context",
    "or_cleanup_send_app_name", "or_cleanup_send_surrounding_text", "or_cleanup_send_screen_words",
    "or_cleanup_sel_on", "dev_tls", "dev_health_ttl_s", "llm_lib_path",
  ];
  for (const p of all) for (const id of gone) assert.equal(count(p.template, id), 0, `${p.id}: ${id}`);
});

// Murmur 2.0, D194: every engine's address, key, token and fingerprint is
// entered once, on that engine's page under Settings → Engines, which lists
// every engine page.
test("credentials are on their engine's page under Engines only", async () => {
  const dir = new URL("../dist/pages/settings/", import.meta.url);
  const all = [];
  for (const f of readdirSync(fileURLToPath(dir)).filter((f) => f.endsWith(".js"))) {
    for (const v of Object.values(await import(new URL(f, dir).href)).flat()) if (v?.template) all.push(v);
  }
  const creds = {
    "settings-server": ["dev_host", "dev_port", "dev_token", "dev_tls_pin_sha256", "dev_test_conn"],
    "settings-own-ai": ["cu_base_url", "cu_key", "cu_test"],
    "settings-openrouter": ["or_key", "or_key_check"],
  };
  const engines = all.find((p) => p.id === "settings-engines").template;
  for (const [page, ids] of Object.entries(creds)) {
    for (const id of ids) {
      const where = all.map((p) => [p.id, count(p.template, id)]).filter(([, n]) => n > 0);
      assert.deepEqual(where, [[page, 1]], id);
    }
    assert.equal(all.find((p) => p.id === page).parent, "settings-engines", page);
    assert.ok(engines.includes(`data-go="${page}"`), page);
  }
  assert.ok(engines.includes('data-go="settings-engine-pc"'));
  assert.equal(all.find((p) => p.id === "settings-keys").parent, "settings-server");
});

// D177, D194: every function's engine is chosen once, on its page under
// Settings → Functions (a row of the list); the old pickers are gone.
test("engines are chosen on Functions only; the old pickers are gone", async () => {
  const dir = new URL("../dist/pages/settings/", import.meta.url);
  const all = [];
  for (const f of readdirSync(fileURLToPath(dir)).filter((f) => f.endsWith(".js"))) {
    for (const v of Object.values(await import(new URL(f, dir).href)).flat()) if (v?.template) all.push(v);
  }
  const t = settingsFunctionsPage.template;
  for (const f of ["speech", "meetings", "cleanup", "commands", "translate", "read_aloud", "summaries"]) {
    const where = all.filter((p) => count(p.template, `fn_engine_${f}`) > 0);
    assert.equal(where.length, 1, f);
    assert.match(where[0].template, new RegExp(`<label for="fn_engine_${f}">`), f);
    assert.equal(where[0].parent, "settings-functions", f);
    assert.match(t, new RegExp(`data-go="${where[0].id}" id="fn_row_${f}"`), f);
  }
  const gone = ["dev_routes", "meet_routes", "ai_routes", "cmd_route", "dev_allow_client", "dev_allow_server", "or_stt_allow", "or_cleanup_allow", "llm_enabled", "aieng_server_on"];
  for (const p of all) for (const id of gone) assert.equal(count(p.template, id), 0, `${p.id}: ${id}`);
  for (const page of ["settings-speech", "settings-cleanup", "settings-read-aloud"]) {
    assert.ok(all.find((p) => p.id === page).template.includes('data-go="settings-functions"'), page);
  }
});

// D181: What's new is reachable again from Appearance and app (its notes
// come from CHANGELOG.md, W27: src/whats_new.rs tests them).
test("Appearance and app shows what's new again", () => {
  assert.match(settingsAppPage.template, /data-whats-new/);
});

test("every Settings nav item has its own icon, none borrowed from a main page", async () => {
  const { MAIN_NAV, SETTINGS_NAV } = await import("../dist/nav.js");
  const items = SETTINGS_NAV.flatMap(([, list]) => list);
  assert.equal(new Set(items.map((n) => n.icon)).size, items.length);
  const main = new Map(MAIN_NAV.map((n) => [n.icon, n.label]));
  for (const n of items) if (main.has(n.icon)) assert.equal(main.get(n.icon), n.label, `${n.label} uses the ${main.get(n.icon)} icon`);
});

// D201: Settings › Apps holds the Local API switch, port and keys.
test("Settings › Apps has the local API switch, port and New key", async () => {
  const { SETTINGS_NAV } = await import("../dist/nav.js");
  const { settingsAppsPage, baseUrl, lastUsedText } = await import("../dist/pages/settings/apps.js");
  assert.ok(SETTINGS_NAV.flatMap(([, l]) => l).some((n) => n.page === "settings-apps"));
  for (const id of ["api_on", "api_port", "api_new"]) assert.equal(count(settingsAppsPage.template, id), 1, id);
  assert.equal(baseUrl(47201), "http://127.0.0.1:47201/v1");
  assert.equal(lastUsedText({ id: "k", name: "n", created_ms: 0, last_used_ms: null }), "Never");
});

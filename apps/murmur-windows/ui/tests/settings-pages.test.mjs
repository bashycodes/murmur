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
import { settingsFunctionsPage } from "../dist/pages/settings/functions.js";
import { WHATS_NEW } from "../dist/whats-new.js";

const PAGES = [settingsDictationPage, settingsShortcutsPage, settingsReadAloudPage, settingsAppPage, settingsFunctionsPage];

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
  // D177: a function's own options sit on its tile.
  "settings-functions": ["translate_to", "read_aloud_voice", "read_aloud_server_model", "read_aloud_server_voice"],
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
    for (const v of Object.values(await import(new URL(f, dir).href))) if (v?.template) all.push(v);
  }
  assert.ok(!all.some((p) => p.id === "settings-developer"));
  const gone = [
    "show_murmur_bar_always", "dev_show_engine_badge", "cancel", "dev_parakeet_decoding", "use_ax_context",
    "or_cleanup_send_app_name", "or_cleanup_send_surrounding_text", "or_cleanup_send_screen_words",
    "or_cleanup_sel_on", "dev_tls", "dev_health_ttl_s", "llm_lib_path",
  ];
  for (const p of all) for (const id of gone) assert.equal(count(p.template, id), 0, `${p.id}: ${id}`);
});

// Murmur 2.0: every engine's address, key, token and fingerprint is entered
// on Settings → Engines only; the pages that had them link there instead.
test("credentials are on the Engines page only; the old pages link to it", async () => {
  const dir = new URL("../dist/pages/settings/", import.meta.url);
  const all = [];
  for (const f of readdirSync(fileURLToPath(dir)).filter((f) => f.endsWith(".js"))) {
    for (const v of Object.values(await import(new URL(f, dir).href))) if (v?.template) all.push(v);
  }
  const creds = ["dev_host", "dev_port", "dev_token", "dev_tls_pin_sha256", "cu_base_url", "cu_key", "or_key", "dev_test_conn", "cu_test", "or_key_check"];
  for (const id of creds) {
    const where = all.map((p) => [p.id, count(p.template, id)]).filter(([, n]) => n > 0);
    assert.deepEqual(where, [["settings-engines", 1]], id);
  }
  for (const page of ["settings-server", "settings-openrouter", "settings-functions"]) {
    assert.ok(all.find((p) => p.id === page).template.includes('data-go="settings-engines"'), page);
  }
});

// D177: every function's engine is chosen on Settings → Functions only:
// one labelled dropdown per tile, the old pickers gone, their pages link there.
test("engines are chosen on Functions only; the old pickers are gone", async () => {
  const dir = new URL("../dist/pages/settings/", import.meta.url);
  const all = [];
  for (const f of readdirSync(fileURLToPath(dir)).filter((f) => f.endsWith(".js"))) {
    for (const v of Object.values(await import(new URL(f, dir).href))) if (v?.template) all.push(v);
  }
  const t = settingsFunctionsPage.template;
  for (const f of ["speech", "meetings", "cleanup", "commands", "translate", "read_aloud", "summaries"]) {
    assert.match(t, new RegExp(`<label for="fn_engine_${f}">`), f);
    // Compact list: the row opens the function's pane, titled "Functions › …" with a way back.
    assert.match(t, new RegExp(`id="fn_row_${f}" data-fn-open="${f}"`), f);
  }
  // Each function's engine and own options live in its pane.
  const paneOf = (f) => t.slice(t.indexOf(`id="fn_pane_${f}"`)).split(/<div id="fn_pane_/)[0];
  for (const [f, id] of [...["speech", "meetings", "cleanup", "commands", "translate", "read_aloud", "summaries"].map((f) => [f, `fn_engine_${f}`]), ["translate", "translate_to"], ["read_aloud", "read_aloud_voice"], ["read_aloud", "read_aloud_server_model"]]) {
    assert.ok(paneOf(f).includes(`id="${id}"`), id);
    assert.ok(paneOf(f).includes("data-fn-back"), f);
  }
  const gone = ["dev_routes", "meet_routes", "ai_routes", "cmd_route", "dev_allow_client", "dev_allow_server", "or_stt_allow", "or_cleanup_allow", "llm_enabled", "aieng_server_on"];
  for (const p of all) for (const id of gone) assert.equal(count(p.template, id), 0, `${p.id}: ${id}`);
  for (const page of ["settings-speech", "settings-cleanup", "settings-read-aloud"]) {
    assert.ok(all.find((p) => p.id === page).template.includes('data-go="settings-functions"'), page);
  }
});

// D181: What's new in Murmur 2.0 is short and reachable again from Appearance and app.
test("what's new names the 2.0 changes in short lines and Appearance and app shows it again", () => {
  assert.deepEqual(WHATS_NEW.map(([h]) => h), ["Engines.", "Functions.", "Plugins and Auto."]);
  for (const [, line] of WHATS_NEW) assert.ok(line.length <= 140, line);
  assert.match(settingsAppPage.template, /data-whats-new/);
});

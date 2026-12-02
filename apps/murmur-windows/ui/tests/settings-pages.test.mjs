// The settings that used to sit under General and System, regrouped into
// Dictation, Shortcuts, Read aloud and Appearance and app: every control
// (by its saved id) is on exactly one of those pages. Runs on the built
// dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { settingsAppPage } from "../dist/pages/settings/app.js";
import { settingsDictationPage } from "../dist/pages/settings/dictation.js";
import { settingsReadAloudPage } from "../dist/pages/settings/read-aloud.js";
import { settingsShortcutsPage } from "../dist/pages/settings/shortcuts.js";

const PAGES = [settingsDictationPage, settingsShortcutsPage, settingsReadAloudPage, settingsAppPage];

// Every control the old General and System pages had; features/general.ts
// and features/engines.ts find them by these ids.
const IDS = {
  "settings-shortcuts": [
    "ptt", "hands_free", "command", "translate", "translate_to", "cancel", "paste_last",
    "copy_last", "scratchpad", "new_note", "meeting", "open_settings_keys", "keys_help",
  ],
  "settings-dictation": [
    "microphone", "language_pick", "languages", "hands_free_silence_s", "max_dictation_minutes",
    "live_preview", "enable_sounds", "mute_audio_while_dictating", "paste_method",
    "restore_clipboard", "learn_from_edits",
  ],
  "settings-read-aloud": ["read_aloud_speed", "read_aloud_voice", "read_aloud_server_model", "read_aloud_server_voice"],
  "settings-app": ["theme", "show_murmur_bar_always", "dev_show_engine_badge", "launch_at_login", "run_setup"],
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

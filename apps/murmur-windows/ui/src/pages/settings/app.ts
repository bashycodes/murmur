// Settings → Appearance and app: how Murmur looks and starts
// (docs/design/app-design/SettingsSystem.dc.html). Fields:
// features/general.ts (prefs).

import { group, heading, row, select, toggle } from "../../lib/markup.js";
import type { Page } from "../../lib/router.js";

export const settingsAppPage: Page = {
  id: "settings-app",
  area: "settings",
  template: `
${heading("Appearance and app")}
${group(
  "Appearance",
  row(
    "Theme",
    "",
    select("theme", [
      ["light", "Light"],
      ["dark", "Dark"],
      ["system", "System"],
    ]),
  ),
)}
${group(
  "Start and setup",
  row("Start when you sign in to Windows", "", toggle("launch_at_login", "Start when you sign in to Windows", `data-save="prefs"`)) +
    row(
      "Run setup again",
      "Choose where speech runs, the speech model and AI cleanup step by step.",
      `<button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="run_setup" data-run-setup>Run setup</button>`,
    ) +
    row(
      "What's new in Murmur 2.0",
      "Engines, Functions, Plugins and Auto.",
      `<button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="show_whats_new" data-whats-new>Show</button>`,
    ),
)}`,
};

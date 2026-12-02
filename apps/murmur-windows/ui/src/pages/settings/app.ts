// Settings → Appearance and app: how Murmur looks and starts
// (docs/design/app-design/SettingsSystem.dc.html). Fields:
// features/general.ts (prefs) and features/engines.ts (engine badge).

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
  ) +
    row(
      "Keep the Murmur bar on screen",
      "Otherwise it only appears while you dictate.",
      toggle("show_murmur_bar_always", "Keep the Murmur bar on screen", `data-save="prefs"`),
    ) +
    row(
      "Show which engine was used",
      "A small <b>L</b>, <b>S</b> or <b>C</b> on the Murmur bar after each dictation: this PC, your server or the cloud.",
      toggle("dev_show_engine_badge", "Show which engine was used", `data-save="dev"`),
      `data-needs="dev"`,
    ),
)}
${group(
  "Start and setup",
  row("Start when you sign in to Windows", "", toggle("launch_at_login", "Start when you sign in to Windows", `data-save="prefs"`)) +
    row(
      "Run setup again",
      "Choose where speech runs, the speech model and AI cleanup step by step.",
      `<button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="run_setup" data-run-setup>Run setup</button>`,
    ),
)}`,
};

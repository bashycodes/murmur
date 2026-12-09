// Settings → Shortcuts: every global hotkey, plus the fixed Open Settings
// keys (docs/design/app-design/SettingsGeneral.dc.html). Fields and the
// keycap / Change editors: features/general.ts.

import { OPEN_SETTINGS_KEYS } from "../../lib/app-keys.js";
import { group, heading, row, select } from "../../lib/markup.js";
import type { Page } from "../../lib/router.js";
import { NOTETAKER_ENABLED } from "../notetaker.js";

/** Keycaps of the saved shortcut + Change; Change records the keys the
 *  user presses ("Type instead" swaps in the text field). */
const key = (id: string, label: string): string =>
  `<div class="lw-edit" data-edit="${id}">` +
  `<span class="fl-kbd-group lw-edit-view" id="${id}_view"></span>` +
  `<input id="${id}" class="fl-input lw-edit-input" data-save="prefs" spellcheck="false" aria-label="${label} shortcut" hidden />` +
  `<button type="button" class="lw-link lw-edit-type" hidden>Type instead</button>` +
  `<button type="button" class="fl-btn fl-btn-secondary fl-btn-sm lw-edit-btn">Change</button></div>`;

export const settingsShortcutsPage: Page = {
  id: "settings-shortcuts",
  area: "settings",
  template: `
${heading("Shortcuts")}
${group(
  "",
  row("Push to talk", "Hold, speak, let go to paste.", key("ptt", "Push to talk")) +
    row("Hands-free", "Or double-tap push to talk. Stops by itself when you go quiet.", key("hands_free", "Hands-free")) +
    row(
      "Command Mode",
      "Hold and say an instruction: rewrites the selected text (or writes new text at the cursor) with the AI cleanup model.",
      key("command", "Command Mode"),
    ) +
    row(
      "Translate",
      "Hold and speak: pastes what you said cleaned up and translated. Uses your server or the cloud first; the on-device model translates poorly.",
      key("translate", "Translate"),
    ) +
    row(
      "Translate into",
      "Automatic = your other keyboard language: what you say in one is pasted in the other.",
      select("translate_to", [
        ["", "Automatic"],
        ["en", "English"],
        ["he", "Hebrew"],
        ["ar", "Arabic"],
        ["ru", "Russian"],
        ["fr", "French"],
        ["de", "German"],
        ["es", "Spanish"],
      ]),
    ) +
    row(
      "Auto plugin",
      "Hold and say what you want: the AI picks the plugin that fits (by its Use when… line) and runs it. Nothing fits: pasted as a dictation.",
      key("auto", "Auto plugin"),
    ) +
    row("Paste last dictation", "", key("paste_last", "Paste last dictation")) +
    row("Copy last dictation", "", key("copy_last", "Copy last dictation")) +
    row("Open Scratchpad", "", key("scratchpad", "Open Scratchpad")) +
    row("New note and dictate", "", key("new_note", "New note and dictate")) +
    // Kept in the DOM (the form reads it) but hidden with the Notetaker (D51).
    row("Start or stop a meeting recording", "", key("meeting", "Start or stop a meeting recording"), NOTETAKER_ENABLED ? "" : "hidden") +
    // Fixed, and only while the Murmur window has focus (lib/app-keys.ts).
    row(
      "Open Settings",
      "Only in the Murmur window, so it never takes the keys from another app.",
      `<span class="fl-kbd-group" id="open_settings_keys">${OPEN_SETTINGS_KEYS.map((k) => `<kbd class="fl-kbd">${k}</kbd>`).join("")}</span>`,
    ),
)}
<p class="fl-help lw-group-help" id="keys_help" hidden>Type the keys joined by +, e.g. <code>Ctrl+Win</code>. Keys: Ctrl, Win, Alt, Shift, Space, Esc, A–Z, 0–9, F1–F24. Ctrl/Alt/Shift match either side; Left Alt, Right Alt (also Left/Right Ctrl, Shift) match one side only, e.g. Right Alt (the push-to-talk default). Max 3 keys, at least one modifier. Empty = off (Auto plugin, Scratchpad, New note${NOTETAKER_ENABLED ? ", meeting recording" : ""}). Enter saves, Esc cancels.</p>
<p class="fl-help lw-group-help">Send a dictation to a webhook, or paste and send it at once: <span style="white-space:nowrap"><button type="button" class="lw-link" data-go="plugins">Plugins</button>.</span></p>`,
};

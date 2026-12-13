// Settings → Shortcuts: every global hotkey, plus the fixed Open Settings
// keys (docs/design/app-design/SettingsGeneral.dc.html) and, read-only,
// each plugin's keys with a link to edit it (the Plugins page owns them).
// Fields and the keycap / Change editors: features/general.ts.

import { OPEN_SETTINGS_KEYS } from "../../lib/app-keys.js";
import { $, el } from "../../lib/dom.js";
import { group, heading, row } from "../../lib/markup.js";
import { prefsStore, type Prefs } from "../../lib/prefs-store.js";
import type { Page } from "../../lib/router.js";
import { chordKeys, pluginChip } from "../../lib/voice-actions.js";
import { NOTETAKER_ENABLED } from "../notetaker.js";

/** Keycaps of the saved shortcut + Change; Change records the keys the
 *  user presses ("Type instead" swaps in the text field). */
const key = (id: string, label: string): string =>
  `<div class="lw-edit" data-edit="${id}">` +
  `<span class="fl-kbd-group lw-edit-view" id="${id}_view"></span>` +
  `<input id="${id}" class="fl-input lw-edit-input" data-save="prefs" spellcheck="false" aria-label="${label} shortcut" hidden />` +
  `<button type="button" class="lw-link lw-edit-type" hidden>Type instead</button>` +
  `<button type="button" class="fl-btn fl-btn-secondary fl-btn-sm lw-edit-btn">Change</button></div>`;

/** One row per plugin with keys: name, keycaps, Edit → (plugins.ts opens it). */
function showPlugins(p: Prefs): void {
  const rows = (p.voice_actions?.items ?? []).flatMap((a) => {
    const { name, chord, on } = pluginChip(a);
    if (!chord) return [];
    const text = el("div", "fl-row-text");
    text.append(el("div", "fl-row-title", name));
    const keys = el("span", "fl-kbd-group");
    if (on) keys.append(...chordKeys(chord).map((k) => el("kbd", "fl-kbd", k)));
    else keys.append(el("span", "lw-edit-off", "Off"));
    const edit = el("button", "lw-link", "Edit →");
    edit.type = "button";
    edit.dataset.editPlugin = a.id;
    edit.setAttribute("aria-label", `Edit ${name}`);
    const control = el("div", "fl-row-control");
    control.append(keys, edit);
    const r = el("div", "fl-row");
    r.append(text, control);
    return [r];
  });
  $<HTMLElement>("sc_plugins").replaceChildren(...rows);
  $<HTMLElement>("sc_plugins_group").hidden = !rows.length;
}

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
      "Hold and say an instruction: rewrites the selected text.",
      key("command", "Command Mode"),
    ) +
    row(
      "Translate",
      "Hold and speak: pastes it translated.",
      key("translate", "Translate"),
    ) +
    row(
      "Auto plugin",
      "Hold and say what you want: the AI picks a plugin.",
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
      "Only in the Murmur window.",
      `<span class="fl-kbd-group" id="open_settings_keys">${OPEN_SETTINGS_KEYS.map((k) => `<kbd class="fl-kbd">${k}</kbd>`).join("")}</span>`,
    ),
)}
<p class="fl-help lw-group-help" id="keys_help" hidden>Keys joined by +, e.g. <code>Ctrl+Win</code> or <code>Right Alt</code>. Up to 3. Empty = off. Enter saves.</p>
<section class="lw-section" id="sc_plugins_group" hidden><h3 class="fl-group-title">Plugins</h3><div class="fl-group" id="sc_plugins"></div></section>
<p class="fl-help lw-group-help">Send a dictation to a webhook, or paste and send it at once: <span style="white-space:nowrap"><button type="button" class="lw-link" data-go="plugins">Plugins</button>.</span></p>`,
  init(): void {
    prefsStore.subscribe(showPlugins);
    const p = prefsStore.get();
    if (p) showPlugins(p);
  },
};

// Settings → General: shortcuts, voice and theme
// (docs/design/app-design/SettingsGeneral.dc.html). Fields and the
// keycap / Change editors: features/general.ts.

import { OPEN_SETTINGS_KEYS } from "../../lib/app-keys.js";
import { group, heading, row, toggle } from "../../lib/markup.js";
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

const select = (id: string, options: [string, string][], cls = "lw-w160"): string =>
  `<select id="${id}" class="fl-select ${cls}" data-save="prefs">${options
    .map(([v, l]) => `<option value="${v}">${l}</option>`)
    .join("")}</select>`;

export const settingsGeneralPage: Page = {
  id: "settings-general",
  area: "settings",
  template: `
${heading("General")}
${group(
  "Shortcuts",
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
    row("Cancel", "", key("cancel", "Cancel")) +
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
<p class="fl-help lw-group-help" id="keys_help" hidden>Type the keys joined by +, e.g. <code>Ctrl+Win</code>. Keys: Ctrl, Win, Alt, Shift, Space, Esc, A–Z, 0–9, F1–F24. Ctrl/Alt/Shift match either side; Left Alt, Right Alt (also Left/Right Ctrl, Shift) match one side only, e.g. Right Alt (the push-to-talk default). Max 3 keys, at least one modifier. Empty = off (Scratchpad, New note${NOTETAKER_ENABLED ? ", meeting recording" : ""}). Enter saves, Esc cancels.</p>
<p class="fl-help lw-group-help">Send a dictation to a webhook, or paste and send it at once: <button type="button" class="lw-link" data-go="settings-voice-actions">Voice actions</button>.</p>
${group(
  "Voice",
  row("Microphone", "", `<select id="microphone" class="fl-select is-wide" data-save="prefs" aria-label="Microphone"></select>`) +
    row(
      "Languages",
      `<span id="languages_desc"></span><span id="languages_parakeet" hidden> Parakeet only understands English; <button type="button" class="lw-link" data-go="settings-speech">switch to Whisper →</button> for other languages.</span>` +
        `<span id="languages_hebrew" class="lw-status-sub hint err" hidden>No Hebrew model is downloaded, so Hebrew uses your default speech model. <button type="button" class="lw-link" data-go="settings-speech">Download the Hebrew model →</button></span>` +
        `<span id="languages_lid" class="lw-status-sub hint err" hidden><span id="languages_lid_text"></span> <button type="button" class="lw-link" id="languages_lid_dl" hidden></button><button type="button" class="lw-link" id="languages_lid_go" hidden></button></span>`,
      `<select id="language_pick" class="fl-select lw-w160" aria-label="Language">` +
        `<option value="">Automatic</option><option value="keyboard">Keyboard language</option><option value="en">English</option><option value="he">Hebrew</option><option value="other">Other…</option></select>` +
        `<div class="lw-edit" data-edit="languages" id="languages_other" hidden>` +
        `<input id="languages" class="fl-input lw-edit-input" data-save="prefs" spellcheck="false" placeholder="e.g. en, de (empty = detect)" aria-label="Languages" hidden />` +
        `<button type="button" class="fl-btn fl-btn-secondary lw-edit-btn">Change</button></div>`,
    ) +
    row(
      "Hands-free stops after",
      "How long you can pause before dictation ends.",
      select("hands_free_silence_s", [
        ["1", "1 second"],
        ["1.5", "1.5 seconds"],
        ["2", "2 seconds"],
        ["3", "3 seconds"],
        ["5", "5 seconds"],
        ["0", "Never"],
      ]),
    ) +
    row("Live preview", "Show words in the Murmur bar while you speak.", toggle("live_preview", "Live preview", `data-save="prefs"`)) +
    row(
      "Learn from my corrections",
      "After a paste the field is re-read for about 45 s. Words you fix show up in Dictionary as suggestions; nothing is added without your OK.",
      toggle("learn_from_edits", "Learn from my corrections", `data-save="prefs"`),
    ),
)}
${group(
  "Read aloud",
  row(
    "Reading speed",
    "How fast Command Mode reads the selection when you say \"read this to me\".",
    select("read_aloud_speed", [
      ["0.5", "0.5×"],
      ["0.75", "0.75×"],
      ["1", "1× (normal)"],
      ["1.25", "1.25×"],
      ["1.5", "1.5×"],
      ["1.75", "1.75×"],
      ["2", "2×"],
    ]),
  ) +
    row(
      "Voice",
      "Automatic reads each selection with a voice for its language. Only voices installed on this PC are used.",
      `<select id="read_aloud_voice" class="fl-select is-wide" data-save="prefs" aria-label="Voice"><option value="">Automatic by language</option></select>`,
    ) +
    row(
      "Your own AI server's speech model",
      "Optional: read aloud with a voice from your own AI server (Settings → AI provider). Empty = the voice on this PC, which also reads whenever the server fails.",
      `<input id="read_aloud_server_model" class="fl-input lw-w220 lw-mono-input" data-save="prefs" spellcheck="false" autocomplete="off" placeholder="tts-1" aria-label="Own AI server speech model" />`,
    ) +
    row(
      "Server voice",
      "A voice that model offers. Empty = the server's default.",
      `<input id="read_aloud_server_voice" class="fl-input lw-w220 lw-mono-input" data-save="prefs" spellcheck="false" autocomplete="off" placeholder="alloy" aria-label="Own AI server voice" />`,
    ),
)}
${group(
  "",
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
  "Setup",
  row(
    "Run setup again",
    "Choose where speech runs, the speech model and AI cleanup step by step.",
    `<button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="run_setup" data-run-setup>Run setup</button>`,
  ),
)}`,
};

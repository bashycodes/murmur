// Settings → Dictation: what happens while you dictate, from the
// microphone to the paste. Fields: features/general.ts (prefs).

import { group, heading, row, select, toggle } from "../../lib/markup.js";
import type { Page } from "../../lib/router.js";

export const settingsDictationPage: Page = {
  id: "settings-dictation",
  area: "settings",
  template: `
${heading("Dictation")}
${group(
  "Listening",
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
    row(
      "Longest dictation",
      "Recording stops by itself after this.",
      `<select id="max_dictation_minutes" class="fl-select lw-w160" data-save="prefs" aria-label="Longest dictation">
        <option value="2">2 minutes</option>
        <option value="6">6 minutes</option>
        <option value="15">15 minutes</option>
        <option value="20">20 minutes</option>
        <option value="30">30 minutes</option>
      </select>`,
    ) +
    row("Live preview", "Show words in the Murmur bar while you speak.", toggle("live_preview", "Live preview", `data-save="prefs"`)),
)}
${group(
  "Sound",
  row("Dictation sounds", "A soft click when dictation starts and stops.", toggle("enable_sounds", "Dictation sounds", `data-save="prefs"`)) +
    row(
      "Mute other audio while dictating",
      "",
      toggle("mute_audio_while_dictating", "Mute other audio while dictating", `data-save="prefs"`),
    ),
)}
${group(
  "Pasting",
  row(
    "Paste with",
    "Change this if an app ignores Ctrl+V.",
    `<select id="paste_method" class="fl-select lw-w160" data-save="prefs" aria-label="Paste with">
      <option value="ctrl_v">Ctrl+V</option>
      <option value="shift_insert">Shift+Insert</option>
      <option value="type">Typing</option>
    </select>`,
  ) +
    row(
      "Restore clipboard after pasting",
      "Puts back whatever you had copied before dictating.",
      toggle("restore_clipboard", "Restore clipboard after pasting", `data-save="prefs"`),
    ) +
    row(
      "Learn from my corrections",
      "After a paste the field is re-read for about 45 s. Words you fix show up in Dictionary as suggestions; nothing is added without your OK.",
      toggle("learn_from_edits", "Learn from my corrections", `data-save="prefs"`),
    ),
)}`,
};

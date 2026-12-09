// Settings → Functions (D177): one tile per function, each with the one
// engine it runs on (engines set up on Settings → Engines; one not set up
// is listed disabled, with a "Set up" link) and only its own options.
// features/functions.ts fills the dropdowns and saves them. Markup only.

import { group, heading, row, select } from "../../lib/markup.js";
import type { Page } from "../../lib/router.js";
import { NOTETAKER_ENABLED } from "../notetaker.js";

/** Where an engine used to be picked: a short link to this page. */
export const functionsLink = `<button type="button" class="lw-link" data-go="settings-functions">Choose on Functions →</button>`;

const link = (page: string, text: string): string => `<button type="button" class="lw-link" data-go="${page}">${text} →</button>`;

/** One function: its engine dropdown, then `rows` (its own options). */
function tile(f: string, title: string, desc: string, rows = "", attrs = ""): string {
  return group(
    title,
    row(
      `<label for="fn_engine_${f}">Engine</label>`,
      `${desc} <span id="fn_msg_${f}" class="hint" role="status"></span>`,
      `<select id="fn_engine_${f}" class="fl-select lw-w220" data-function="${f}"></select>
       <button type="button" class="lw-link" data-go="settings-engines" id="fn_setup_${f}" hidden>Set up →</button>`,
    ) + rows,
    `id="fn_tile_${f}"${attrs ? ` ${attrs}` : ""}`,
  );
}

export const settingsFunctionsPage: Page = {
  id: "settings-functions",
  area: "settings",
  template: `
${heading("Functions", "Each function runs on one engine. If it fails, you see why; nothing else is tried.")}
<div class="fl-callout fl-callout-peach lw-section" id="fn_notice_box" hidden>
  <div class="fl-grow"><div class="fl-callout-body" id="fn_notice"></div></div>
  <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="fn_notice_ok">OK</button>
</div>
${tile("speech", "Speech to text", `Turns your voice into words. Model: ${link("settings-speech", "Speech to text")}`)}
${tile("meetings", "Meetings", "Transcribes a meeting after it ends.", "", NOTETAKER_ENABLED ? "" : "hidden")}
${tile("cleanup", "AI cleanup", `Cleans up each dictation. Level and model: ${link("settings-cleanup", "AI cleanup")}`)}
${tile("commands", "Commands & plugins", "Command Mode, transforms and plugins.")}
${tile(
  "translate",
  "Translate",
  "The Translate shortcut.",
  row(
    `<label for="translate_to">Translate into</label>`,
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
  ),
)}
${tile(
  "read_aloud",
  "Read aloud",
  `Reads a selection to you. Speed: ${link("settings-read-aloud", "Read aloud")}`,
  row(
    `<label for="read_aloud_voice">Voice</label>`,
    "Automatic picks one for the selection's language. Text your server's voice can't read, such as Hebrew, is read on this PC.",
    `<select id="read_aloud_voice" class="fl-select is-wide" data-save="prefs"><option value="">Automatic</option></select>`,
    `data-fn-voice`,
  ) +
    row(
      `<label for="read_aloud_server_model">Speech model</label>`,
      "A speech model on your own AI server, e.g. tts-1.",
      `<input id="read_aloud_server_model" class="fl-input lw-w220 lw-mono-input" data-save="prefs" spellcheck="false" autocomplete="off" placeholder="tts-1" />`,
      `data-fn-own`,
    ) +
    row(
      `<label for="read_aloud_server_voice">Voice</label>`,
      "A voice that model offers. Empty = its default.",
      `<input id="read_aloud_server_voice" class="fl-input lw-w220 lw-mono-input" data-save="prefs" spellcheck="false" autocomplete="off" placeholder="alloy" />`,
      `data-fn-own`,
    ),
)}
${tile("summaries", "Summaries", "Writes the summary of a meeting or note.")}`,
};

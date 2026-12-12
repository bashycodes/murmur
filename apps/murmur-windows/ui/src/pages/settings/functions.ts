// Settings → Functions (D177): a compact list, one row per function with
// the engine it runs on. A row opens a popover anchored to it with the
// engine dropdown (engines set up on Settings → Engines; one not set up is
// listed disabled, with a "Set up" link) and only that function's own
// options. features/functions.ts fills, saves and places it. Markup only.

import { ICON, iconSvg } from "../../lib/icons.js";
import { heading, row, select } from "../../lib/markup.js";
import type { Page } from "../../lib/router.js";
import { NOTETAKER_ENABLED } from "../notetaker.js";

/** Where an engine used to be picked: a short link to this page. */
export const functionsLink = `<button type="button" class="lw-link" data-go="settings-functions">Choose on Functions →</button>`;

const link = (page: string, text: string): string => `<button type="button" class="lw-link" data-go="${page}">${text} →</button>`;

/** One function: its list row (icon, name, engine) and the popover it
 *  opens: the engine dropdown, `desc`, then `rows` (its own options). */
function tile(f: string, icon: string, title: string, desc: string, rows = "", attrs = ""): string {
  return `<button type="button" class="fl-list-row lw-fn-row" id="fn_row_${f}" popovertarget="fn_pop_${f}" aria-haspopup="dialog"${attrs ? ` ${attrs}` : ""}>
  ${iconSvg(icon)}<span class="fl-row-title fl-grow">${title}</span><span class="lw-fn-value" id="fn_value_${f}"></span>${iconSvg("M9 6l6 6-6 6")}
</button>
<div popover class="fl-dialog lw-fn-pop" id="fn_pop_${f}" role="dialog" aria-label="${title}" data-fn-pop="${f}">
  <h3 class="fl-row-title lw-fn-pop-title">${iconSvg(icon)}${title}</h3>
  ${row(
    `<label for="fn_engine_${f}">Engine</label>`,
    `${desc} <span id="fn_msg_${f}" class="hint" role="status"></span>`,
    `<select id="fn_engine_${f}" class="fl-select lw-w220" data-function="${f}"></select>
     <button type="button" class="lw-link" data-go="settings-engines" id="fn_setup_${f}" hidden>Set up →</button>`,
  )}${rows}
  <div class="lw-dialog-actions"><button type="button" class="fl-btn fl-btn-primary fl-btn-sm" popovertarget="fn_pop_${f}" popovertargetaction="hide">Done</button></div>
</div>`;
}

export const settingsFunctionsPage: Page = {
  id: "settings-functions",
  area: "settings",
  template: `
${heading("Functions", "Each function runs on one engine. If it fails, you see why; nothing else is tried. Click one to change it.")}
<div class="fl-callout fl-callout-peach lw-section" id="fn_notice_box" hidden>
  <div class="fl-grow"><div class="fl-callout-body" id="fn_notice"></div></div>
  <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="fn_notice_ok">OK</button>
</div>
<div class="fl-list lw-section">
${tile("speech", ICON.dictation, "Speech to text", `Turns your voice into words. Model: ${link("settings-speech", "Speech to text")}`)}
${tile("meetings", ICON.notetaker, "Meetings", "Transcribes a meeting after it ends.", "", NOTETAKER_ENABLED ? "" : "hidden")}
${tile("cleanup", ICON.cleanup, "AI cleanup", `Cleans up each dictation. Level and model: ${link("settings-cleanup", "AI cleanup")}`)}
${tile("commands", ICON.plugins, "Commands & plugins", "Command Mode and plugins.")}
${tile(
  "translate",
  "M4 5h10M9 3v2M6 9c1 3 4 6 8 7M12 5c-1 5-4 9-8 11M14 21l4-9 4 9M15.5 18h5",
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
  "M4 9h4l5-4v14l-5-4H4zM16 9a4 4 0 0 1 0 6M19 6a8 8 0 0 1 0 12",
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
${tile("summaries", "M5 4h14v16H5zM8 8h8M8 12h8M8 16h5", "Summaries", "Writes the summary of a meeting or note.")}
</div>`,
};

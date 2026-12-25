// Settings → Functions (D177, D194): a compact list, one row per function
// with the engine it runs on. A row opens that function's sub-page
// ("Functions › Read aloud"): the engine dropdown (engines set up on
// Settings → Engines; one not set up is listed disabled, with a "Set up"
// link) and only that function's own options. Speech to text and AI cleanup
// are their own pages (speech.ts, cleanup.ts) with the same engine group.
// features/functions.ts fills and saves the dropdowns. Markup only.

import { ICON } from "../../lib/icons.js";
import { crumbs, group, heading, linkRow, row, select } from "../../lib/markup.js";
import type { Page } from "../../lib/router.js";
import { NOTETAKER_ENABLED } from "../notetaker.js";

/** Where an engine used to be picked: a short link to this page. */
export const functionsLink = `<button type="button" class="lw-link" data-go="settings-functions">Choose on Functions →</button>`;

const link = (page: string, text: string): string => `<button type="button" class="lw-link" data-go="${page}">${text} →</button>`;

/** A function's engine: what runs it now (and an unencrypted warning), its
 *  dropdown, `desc` (what it does) and the save message. */
export const engineGroup = (f: string, desc: string): string =>
  group(
    "Engine",
    row(
      `<label for="fn_engine_${f}">Engine</label>`,
      `<span class="lw-fn-now" id="fn_now_${f}"></span> <span class="lw-fn-now err" id="fn_warn_${f}"></span> ${desc} <span id="fn_msg_${f}" class="hint" role="status"></span>`,
      `<select id="fn_engine_${f}" class="fl-select lw-w220" data-function="${f}"></select>
     <button type="button" class="lw-link" data-go="settings-engines" id="fn_setup_${f}" hidden>Set up →</button>`,
    ),
  );

/** A function's sub-page under Functions. */
export const functionPage = (id: string, title: string, body: string, intro = ""): Page => ({
  id,
  area: "settings",
  parent: "settings-functions",
  template: `
${crumbs([["settings-functions", "Functions"]], title, intro)}
${body}`,
});

interface Fn {
  f: string;
  /** Its sub-page. */
  page: string;
  icon: string;
  title: string;
  /** What it does, under the engine dropdown (pages here only). */
  desc?: string;
  /** Its own options (rows), if any. */
  options?: string;
  attrs?: string;
}

const FUNCTIONS: Fn[] = [
  { f: "speech", page: "settings-speech", icon: ICON.dictation, title: "Speech to text" },
  { f: "meetings", page: "settings-fn-meetings", icon: ICON.notetaker, title: "Meetings", desc: "Transcribes a meeting after it ends.", attrs: NOTETAKER_ENABLED ? "" : "hidden" },
  { f: "cleanup", page: "settings-cleanup", icon: ICON.cleanup, title: "AI cleanup" },
  { f: "commands", page: "settings-fn-commands", icon: ICON.plugins, title: "Commands &amp; plugins", desc: "Command Mode and plugins." },
  {
    f: "translate",
    page: "settings-fn-translate",
    icon: ICON.translate,
    title: "Translate",
    desc: "The Translate shortcut.",
    options: row(
      `<label for="translate_to">Translate into</label>`,
      "Automatic = your other keyboard language.",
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
  },
  {
    f: "read_aloud",
    page: "settings-fn-read-aloud",
    icon: ICON.readAloud,
    title: "Read aloud",
    desc: `Reads a selection to you. Speed: ${link("settings-read-aloud", "Read aloud")}`,
    options:
      row(
        `<label for="read_aloud_voice">Voice</label>`,
        "Automatic picks one for the language.",
        `<select id="read_aloud_voice" class="fl-select is-wide" data-save="prefs"><option value="">Automatic</option></select>`,
        `data-fn-voice`,
      ) +
      row(
        `<label for="read_aloud_server_model">Speech model</label>`,
        "A speech model on the AI server, e.g. tts-1.",
        `<input id="read_aloud_server_model" class="fl-input lw-w220 lw-mono-input" data-save="prefs" spellcheck="false" autocomplete="off" placeholder="tts-1" />`,
        `data-fn-own`,
      ) +
      row(
        `<label for="read_aloud_server_voice">Voice</label>`,
        "A voice that model offers. Empty = its default.",
        `<input id="read_aloud_server_voice" class="fl-input lw-w220 lw-mono-input" data-save="prefs" spellcheck="false" autocomplete="off" placeholder="alloy" />`,
        `data-fn-own`,
      ),
  },
  {
    f: "summaries",
    page: "settings-fn-summaries",
    icon: ICON.summary,
    title: "Summaries",
    desc: "Writes meeting summaries and answers questions about meetings.",
    options: row(
      `<label for="summary_prompt">Summary prompt</label>`,
      `What a meeting summary should contain. <span id="summary_prompt_msg" class="hint" role="status"></span>`,
      `<textarea id="summary_prompt" class="fl-input" rows="14" dir="auto"></textarea>
     <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="summary_prompt_reset" hidden>Reset</button>`,
      "data-stacked",
    ),
  },
];

export const settingsFunctionsPage: Page = {
  id: "settings-functions",
  area: "settings",
  template: `
${heading("Functions", "Each function runs on one engine.")}
<div class="fl-callout fl-callout-peach lw-section" id="fn_notice_box" hidden>
  <div class="fl-grow"><div class="fl-callout-body" id="fn_notice"></div></div>
  <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="fn_notice_ok">OK</button>
</div>
<div class="fl-list lw-section">${FUNCTIONS.map(({ f, page, icon, title, attrs }) =>
    linkRow(page, icon, title, `<span class="lw-link-value" id="fn_value_${f}"></span>`, `id="fn_row_${f}"${attrs ? ` ${attrs}` : ""}`),
  ).join("")}</div>`,
};

/** The sub-pages of the functions without a page of their own. */
export const functionPages: Page[] = FUNCTIONS.filter((x) => x.desc !== undefined).map(({ f, page, title, desc, options }) =>
  functionPage(page, title, engineGroup(f, desc ?? "") + (options ? group("Options", options) : "")),
);

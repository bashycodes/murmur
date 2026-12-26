// Home's history "Details" panel (D131) as label/value rows, no DOM:
// how a dictation was made. Rows from before a field was recorded say
// NOT_RECORDED instead of failing. Tested in tests/history-details.test.mjs.

export const NOT_RECORDED = "Not recorded";

/** The `history_list` fields the panel reads; every one may be missing on old rows. */
export interface DetailsRow {
  ts: number;
  app?: string | null;
  url?: string | null;
  formatted?: string | null;
  pasted?: string | null;
  duration_ms?: number | null;
  words?: number | null;
  lang?: string | null;
  command?: boolean;
  spoken?: boolean;
  answered?: boolean;
  transform?: string | null;
  stt_model?: string | null;
  llm_model?: string | null;
  /** `<engine>:<outcome>`, e.g. `server:llm_timeout`; missing on older rows. */
  cleanup?: string | null;
  /** `cleanup`'s outcome in words (Rust `llm_outcome_label`). */
  cleanup_label?: string | null;
  level?: string | null;
  style?: string | null;
  total_ms?: number | null;
}

const LEVELS: Record<string, string> = { none: "None", light: "Light", medium: "Medium", high: "High" };
const STYLES: Record<string, string> = {
  default: "Default",
  formal: "Formal",
  casual: "Casual",
  very_casual: "Very casual",
  excited: "Excited",
};

/** What a failed dictation says first (D246, the phone's words); all that an
 *  earlier version without text says. */
export const FAILED = "Not transcribed";

/** A row's text, or why it has none. */
export function shownText(h: { final_text: string; error?: string | null }): string {
  return h.final_text || (h.error ? `${FAILED}. ${h.error}` : "");
}

function kind(h: DetailsRow): string {
  if (h.spoken) return "Command Mode (read aloud)";
  if (h.answered) return "Command Mode (answer)";
  if (h.command) return h.transform ? `Plugin: ${h.transform}` : "Command Mode";
  return h.transform ? `Dictation, then plugin: ${h.transform}` : "Dictation";
}

export const NOT_USED = "Not used";

const ENGINES: Record<string, string> = { server: "the Murmur server", local: "this PC", cloud: "cloud" };

/** With `cleanup`: the model (or engine) that ran, then how it went in the Rust
 *  wording (`cleanup_label`, from `llm_outcome_label`). Older rows, same rule as
 *  Android: the model whose text was used; NOT_USED when the row was recorded
 *  with a level and has no AI text; else NOT_RECORDED. */
function cleanupModel(h: DetailsRow): string {
  if (h.cleanup) {
    const engine = h.cleanup.includes(":") ? h.cleanup.slice(0, h.cleanup.indexOf(":")) : "";
    const who = h.llm_model || ENGINES[engine] || engine || "AI";
    return h.cleanup_label ? `${who} · ${h.cleanup_label}` : who;
  }
  if (h.llm_model) return h.llm_model;
  return h.level && !h.command && h.formatted == null ? NOT_USED : NOT_RECORDED;
}

/** [label, value] rows; `route` = where speech ran, already named (null = unknown). */
export function detailRows(h: DetailsRow, route: string | null, locales?: string | string[]): [string, string][] {
  const app = (h.app ?? "").replace(/\.exe$/i, "");
  const rows: [string, string][] = [
    ["Type", kind(h)],
    ["When", new Date(h.ts).toLocaleString(locales ?? [], { dateStyle: "medium", timeStyle: "short" })],
    ["App", app ? (h.url ? `${app} (${h.url})` : app) : NOT_RECORDED],
    ["Speech ran on", route ?? NOT_RECORDED],
    ["Speech model", h.stt_model || NOT_RECORDED],
    ["AI cleanup model", cleanupModel(h)],
    ["Cleanup level", h.level ? (LEVELS[h.level] ?? h.level) : NOT_RECORDED],
    ["Style", h.style ? (STYLES[h.style] ?? h.style) : NOT_RECORDED],
    ["Language", h.lang || NOT_RECORDED],
    ["Words", h.words != null ? String(h.words) : NOT_RECORDED],
    ["Audio length", h.duration_ms ? `${(h.duration_ms / 1000).toFixed(1)} s` : NOT_RECORDED],
    ["Processing time", h.total_ms ? `${h.total_ms} ms` : NOT_RECORDED],
    ["Pasted", h.pasted === undefined ? NOT_RECORDED : h.pasted === null ? "No" : "Yes"],
  ];
  // A command's timing would cover only its instruction, not the AI call: none is kept.
  return h.command ? rows.filter(([k]) => k !== "Processing time") : rows;
}

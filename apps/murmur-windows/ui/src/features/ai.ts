// AI cleanup: the cleanup level, the local model's file and the time
// limit on the AI cleanup settings page (design: SettingsCleanup.dc.html).
// Its engine is chosen on Settings → Functions (D177); setup still saves
// the D36 cleanup order with `dev_cleanup_set_engines` (engines() below).

import { $, el } from "../lib/dom.js";
import { invoke } from "../lib/ipc.js";
import { prefsStore, type Prefs } from "../lib/prefs-store.js";
import type { Feature } from "../lib/router.js";
import { cloudTimeout, noAiLevel, rulesAfterLevel, seconds, skippedWarning, timeoutNote } from "../lib/model-pages.js";
import type { CleanupEngine, CleanupRoute, CleanupStatus, CloudProvider } from "../lib/types.js";
import { views } from "../lib/views.js";
import { setCloudTimeouts } from "./openrouter.js";

interface ModelInfo {
  default_llm_path: string;
}

/** What each cleanup level does (D27), with the design's example of what is pasted. */
const LEVELS: Record<string, [string, string, string]> = {
  none: [
    "Rules only",
    'Punctuation, fillers, numbers and "scratch that" are handled by fixed rules on this PC. No AI model runs.',
    "So the meeting is on Thursday at 3 and bring the slides.",
  ],
  light: [
    "Light",
    "Removes fillers and fixes grammar and obvious slips. Keeps your wording.",
    "So the meeting is on Thursday at 3, and bring the slides.",
  ],
  medium: [
    "Medium",
    "Also smooths run-on sentences and corrections for clarity.",
    "The meeting is on Thursday at 3. Bring the slides.",
  ],
  high: [
    "High",
    "Also tightens wording and structure. Best for email and docs.",
    "Meeting: Thursday at 3 p.m. Please bring the slides.",
  ],
};

function showLevel(): void {
  const level = $<HTMLSelectElement>("cleanup_level").value;
  for (const b of document.querySelectorAll<HTMLButtonElement>("#level_seg [data-level]")) {
    const on = b.dataset.level === level;
    b.classList.toggle("is-on", on);
    b.setAttribute("aria-checked", String(on));
  }
  const [title, desc, sample] = LEVELS[level] ?? ["", "", ""];
  $<HTMLElement>("level_title").textContent = title;
  $<HTMLElement>("level_desc").textContent = desc;
  $<HTMLElement>("level_sample").textContent = sample;
  showLevelState();
}

/** The D36 default, until the backend's view arrives. */
const DEFAULT_ENGINES: CleanupEngine[] = [
  { route: "local", enabled: true },
  { route: "server", enabled: true },
  { route: "cloud", enabled: false },
];

/** The D36 cleanup order as the backend last sent it (setup reads it too). */
export function engines(): CleanupEngine[] {
  return views.or?.cleanup.engines ?? DEFAULT_ENGINES;
}

/** The engine is in this build (its row is shown). */
function available(r: CleanupRoute): boolean {
  if (r === "cloud") return !!views.or?.supported;
  if (r === "local") return !!views.dev?.caps.local;
  return !!views.dev?.caps.remote;
}

/** The engine's switch is on. */
function engineOn(r: CleanupRoute): boolean {
  if (r === "local") return !!prefsStore.get()?.llm_enabled;
  if (r === "cloud") return !!views.or?.cleanup.allow;
  return engines().some((e) => e.route === r && e.enabled);
}

/** The server could clean now: on, set up, and not known to lack an AI model. */
function serverUsable(): boolean {
  return engineOn("server") && !!views.dev?.form.host && views.or?.cleanup.status.server_llm !== false;
}

/** The warning on the level (an AI engine is on at a level without AI)
 *  and the formatting rules switch, which only means something at an AI level. */
function showLevelState(): void {
  const level = $<HTMLSelectElement>("cleanup_level").value;
  const aiOn = engines().some((e) => available(e.route) && (e.route === "server" ? serverUsable() : engineOn(e.route)));
  const warn = skippedWarning(level, LEVELS[level]?.[0] ?? level, aiOn);
  $<HTMLElement>("ai_warnings").replaceChildren(...(warn ? [el("li", "", warn)] : []));
  $<HTMLElement>("rules_row").hidden = noAiLevel(level);
}

/** The cloud engine's own time limit and provider (null: no cloud cleanup in this build). */
function cloudLimit(): { provider: CloudProvider; ms: number; on: boolean } | null {
  const v = views.or;
  if (!v?.supported) return null;
  const custom = v.cleanup.provider === "custom";
  return {
    provider: v.cleanup.provider,
    ms: custom ? v.cleanup.custom.timeout_ms : v.cleanup.timeout_ms,
    on: v.cleanup.allow,
  };
}

/** One "Give up after" for every engine: both cloud providers' limits
 *  follow it (each within its range; only those two are saved). */
function timeoutPicked(): void {
  const v = views.or;
  const ms = parseInt($<HTMLSelectElement>("llm_timeout_ms").value, 10);
  if (!v?.supported || !Number.isFinite(ms)) return;
  if (cloudTimeout("openrouter", ms) === v.cleanup.timeout_ms && cloudTimeout("custom", ms) === v.cleanup.custom.timeout_ms) return;
  void setCloudTimeouts(ms);
}

/** "The cloud still waits …" while its limit differs from the one shown. */
function showTimeoutNote(): void {
  const c = cloudLimit();
  const ms = parseInt($<HTMLSelectElement>("llm_timeout_ms").value, 10);
  const note = c && Number.isFinite(ms) ? timeoutNote(ms, c.provider, c.on ? c.ms : null) : "";
  const box = $<HTMLElement>("cleanup_timeout_note");
  box.textContent = note;
  box.hidden = !note;
}

function fill(p: Prefs): void {
  $<HTMLSelectElement>("cleanup_level").value = p.cleanup_level;
  showLevel();
  setField("llm_model_path", p.llm_model_path ?? "");
  ensureOption("llm_timeout_ms", String(p.llm_timeout_ms), seconds(p.llm_timeout_ms));
  showTimeoutNote();
  showLevelState();
}

/** Select `value` in a preset list, adding it as a choice when it is not a preset. */
function ensureOption(id: string, value: string, label: string): void {
  const sel = $<HTMLSelectElement>(id);
  if (![...sel.options].some((o) => o.value === value)) {
    const after = [...sel.options].find((o) => Number(o.value) > Number(value));
    sel.add(new Option(label, value), after ?? null);
  }
  sel.value = value;
}

/** Set a field unless the user is typing in it. */
function setField(id: string, v: string): void {
  const i = $<HTMLInputElement>(id);
  if (document.activeElement !== i) i.value = v;
}

/** The prefs fields this module owns. Runs after general's collect,
 *  so Rules only can switch the formatting rules back on. */
export function collectAi(): Partial<Prefs> {
  const next: Partial<Prefs> = {};
  const level = $<HTMLSelectElement>("cleanup_level").value;
  next.cleanup_level = level;
  // D130: never re-save a hidden Verbatim (none with the rules off).
  next.spoken_cleanup = rulesAfterLevel(level, $<HTMLInputElement>("spoken_cleanup").checked);
  // Raw mode only ever skipped the LLM; "No AI" says that now (D27).
  next.raw_mode = false;
  next.llm_model_path = $<HTMLInputElement>("llm_model_path").value.trim() || null;
  next.llm_timeout_ms = Math.min(
    30000,
    Math.max(200, parseInt($<HTMLInputElement>("llm_timeout_ms").value, 10) || 3000),
  );
  return next;
}

/** While the page is on screen the server's answers can change (it was
 *  upgraded, restarted, its circuit closed): re-read the cleanup status.
 *  Cheap: the backend only reconnects when a cached "no AI model" expired. */
const STATUS_POLL_MS = 10_000;
let statusPoll: ReturnType<typeof setInterval> | undefined;

/** Re-read the cleanup status (does the server have an AI model?); setup's cleanup step calls it too. */
export async function pollCleanupStatus(): Promise<void> {
  const v = views.or;
  if (!v || document.hidden) return;
  let st: CleanupStatus;
  try {
    st = await invoke<CleanupStatus>("dev_or_cleanup_status");
  } catch {
    return; // older backend
  }
  const prev = v.cleanup.status;
  if (
    prev.server_llm === st.server_llm &&
    prev.server_llm_model === st.server_llm_model &&
    !!prev.server_circuit?.open === !!st.server_circuit?.open
  )
    return;
  if (views.or !== v) return; // a newer view arrived meanwhile
  views.setOr({ ...v, cleanup: { ...v.cleanup, status: st } });
}

export const ai: Feature = {
  init(): void {
    $<HTMLSelectElement>("llm_timeout_ms").addEventListener("change", timeoutPicked);
    const level = $<HTMLSelectElement>("cleanup_level");
    for (const b of document.querySelectorAll<HTMLButtonElement>("#level_seg [data-level]")) {
      b.addEventListener("click", () => {
        if (level.value === b.dataset.level) return;
        level.value = b.dataset.level ?? "none";
        // Bubbles to the shell, which saves the prefs.
        level.dispatchEvent(new Event("change", { bubbles: true }));
      });
    }
    // D130: Rules only always runs the formatting rules (the switch is
    // shown only at the AI levels).
    level.addEventListener("change", () => {
      const fmt = $<HTMLInputElement>("spoken_cleanup");
      fmt.checked = rulesAfterLevel(level.value, fmt.checked);
    });
    level.addEventListener("change", showLevel);
    views.onOr(() => {
      showTimeoutNote();
      showLevelState();
    });
    views.onDev(showLevelState);
    prefsStore.subscribe(fill);
  },
  async load(): Promise<void> {
    const model = await invoke<ModelInfo>("get_model_status");
    $<HTMLInputElement>("llm_model_path").placeholder = model.default_llm_path;
    const p = prefsStore.get();
    if (p) fill(p);
  },
  shown(page: string, opened: boolean): void {
    if (page !== "settings-cleanup") {
      clearInterval(statusPoll);
      statusPoll = undefined;
      return;
    }
    if (opened) void pollCleanupStatus();
    statusPoll ??= setInterval(() => void pollCleanupStatus(), STATUS_POLL_MS);
  },
};

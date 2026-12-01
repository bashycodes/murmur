// AI cleanup: the local LLM, the cleanup level and (D36) the cleanup
// order — this PC, your server, OpenRouter, each with its switch — on the
// AI cleanup settings page (design: SettingsCleanup.dc.html). Same widget
// as the speech-to-text order (features/engines.ts). The order and the
// server switch save with `dev_cleanup_set_engines`; this PC's switch is
// the `llm_enabled` pref; OpenRouter's switch (with its consent) belongs to
// features/openrouter.ts. Setup's "Your server" cleanup choice
// (onboarding/index.ts) saves the same order with the same command.

import { $, el, setStatus } from "../lib/dom.js";
import { invoke, onEvent } from "../lib/ipc.js";
import { prefsStore, type Prefs } from "../lib/prefs-store.js";
import { moveShown, onMove, rankRows } from "../lib/ranked-list.js";
import type { Feature } from "../lib/router.js";
import { withEngine } from "../lib/cleanup-order.js";
import { cloudTimeout, noAiLevel, rulesAfterLevel, seconds, serverCleanupLine, skippedWarning, timeoutNote } from "../lib/model-pages.js";
import type { CleanupEngine, CleanupRoute, CleanupStatus, CloudProvider, CommandRoute, OrView } from "../lib/types.js";
import { views } from "../lib/views.js";
import { cleanupTarget, setCloudTimeouts, showOr } from "./openrouter.js";
import { providerModelLabel } from "../lib/provider-names.js";

type LlmStatus =
  | { state: "off" }
  | { state: "loading"; path: string }
  | { state: "ready"; path: string; plugin: string; load_ms: number; backend?: { backend: string; device: string; gpu_error?: string } }
  | { state: "missing"; path: string }
  | { state: "plugin_missing"; path: string; message: string }
  | { state: "failed"; path: string; message: string };

interface ModelInfo {
  llm: LlmStatus;
  default_llm_path: string;
  llm_plugin: string;
}

/** What each cleanup level does (D27), with the design's example of what is pasted. */
const LEVELS: Record<string, [string, string, string]> = {
  verbatim: [
    "Verbatim",
    "Exactly what you said. No punctuation or fixes.",
    "um so the meeting is on tuesday no wait thursday at 3 and uh bring the the slides",
  ],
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

let llm: LlmStatus = { state: "off" };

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

function llmText(st: LlmStatus): string {
  switch (st.state) {
    case "off":
      return "Off: the formatting rules only.";
    case "loading":
      return `Loading ${st.path}… (can take a minute; dictation works meanwhile, without cleanup)`;
    case "ready":
      return `${fileStem(st.path)}. Private; ${where(st.backend)}loaded in ${(st.load_ms / 1000).toFixed(1)} s.`;
    case "missing":
      return `Model file not found: ${st.path}. Dictation keeps working without cleanup.`;
    case "plugin_missing":
      return `The cleanup engine is missing next to the app: ${st.message}`;
    case "failed":
      return `Model failed to load (${st.path}): ${st.message}`;
  }
}

/** "on the GPU (Intel Arc 140V); " / "on the CPU; " / "" (older engine). */
function where(b: { backend: string; device: string; gpu_error?: string } | undefined): string {
  if (!b) return "";
  if (b.backend.toLowerCase() !== "cpu") return `on the graphics chip (${b.device}); `;
  return b.gpu_error ? "on the CPU (the graphics chip failed to load it); " : "on the CPU; ";
}

function fileStem(path: string): string {
  return (path.split(/[\\/]/).pop() ?? path).replace(/\.gguf$/i, "");
}

function showLlm(st: LlmStatus): void {
  llm = st;
  const e = $<HTMLElement>("aieng_desc_local");
  e.textContent = llmText(st);
  e.classList.toggle("err", st.state === "missing" || st.state === "plugin_missing" || st.state === "failed");
  renderEngines();
}

type Kind = "success" | "warning" | "destructive" | "light";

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
  if (r === "local") return $<HTMLInputElement>("llm_enabled").checked;
  if (r === "cloud") return !!views.or?.cleanup.allow;
  return engines().some((e) => e.route === r && e.enabled);
}

/** The server could clean now: on, set up, and not known to lack an AI model. */
function serverUsable(): boolean {
  return engineOn("server") && !!views.dev?.form.host && views.or?.cleanup.status.server_llm !== false;
}

function setBadge(r: CleanupRoute, text: string, kind: Kind): void {
  const b = $<HTMLElement>(`aieng_badge_${r}`);
  b.textContent = text;
  b.className = `fl-badge fl-badge-${kind}`;
}

function goLink(page: string, text: string): HTMLButtonElement {
  const b = el("button", "lw-link", text);
  b.type = "button";
  b.dataset.go = page;
  return b;
}

/** One line + badge per engine: what it is and whether it can clean now. */
function describe(r: CleanupRoute): void {
  const on = engineOn(r);
  if (r === "local") {
    if (!on) setBadge(r, "Off", "light");
    else if (llm.state === "ready") setBadge(r, "Ready", "success");
    else if (llm.state === "loading" || llm.state === "off") setBadge(r, "Loading", "light");
    else if (llm.state === "plugin_missing") setBadge(r, "Not installed", "destructive");
    else if (llm.state === "missing") setBadge(r, "Model missing", "destructive");
    else setBadge(r, "Failed", "destructive");
  } else if (r === "server") {
    const host = views.dev?.form.host;
    const st = views.or?.cleanup.status;
    const d = $<HTMLElement>("aieng_desc_server");
    if (!host) d.replaceChildren("Not set up yet. ", goLink("settings-server", "Set up →"));
    else d.textContent = serverCleanupLine(host, st?.server_llm, st?.server_llm_model);
    if (!on) setBadge(r, "Off", "light");
    else if (!host) setBadge(r, "Not set up", "warning");
    else if (st?.server_llm === false) setBadge(r, "No AI model", "warning");
    else if (st?.server_circuit?.open) setBadge(r, "Paused", "warning");
    else if (st?.server_llm === true) setBadge(r, "Ready", "success");
    else setBadge(r, "On", "light");
  } else {
    const v = views.or;
    const custom = v?.cleanup.provider === "custom";
    const model = providerModelLabel(v, "cleanup");
    $<HTMLElement>("aieng_desc_cloud").textContent = on
      ? `Sends the transcript as text to ${cleanupTarget(v)} · ${model}.`
      : `Sends the transcript as text to ${cleanupTarget(v)}. Asks first.`;
    const st = v?.cleanup.status;
    const cu = v?.cleanup.custom;
    if (!on) setBadge(r, "Off", "light");
    // D52: Custom is saved when picked; until its address and model are set it is skipped.
    else if (custom && cu?.base_url === "") setBadge(r, "Enter the address", "warning");
    else if (custom && cu?.model === "") setBadge(r, "Pick a model", "warning");
    else if (st?.blocked) setBadge(r, "Not set up", "warning");
    else if (st?.circuit?.open) setBadge(r, "Paused", "warning");
    else setBadge(r, "On", "success");
  }
}

/** The cleanup order: rows in the saved order, ranked among the shown ones. */
function renderEngines(): void {
  const list = $<HTMLElement>("ai_routes");
  $<HTMLInputElement>("aieng_server_on").checked = engineOn("server");
  const shown = rankRows(
    {
      list,
      row: (r: CleanupRoute) => $<HTMLElement>(`aieng_row_${r}`),
      shown: available,
      on: engineOn,
      before: list.querySelector(".lw-foot-row"),
    },
    engines().map((e) => e.route),
  );
  shown.forEach(describe);
  showLevelState();
}

/** Save the order and the server switch; the answer is shown everywhere. */
async function saveEngines(list: CleanupEngine[]): Promise<void> {
  try {
    showOr(await invoke<OrView>("dev_cleanup_set_engines", { engines: list }));
    $<HTMLElement>("cleanup_order_msg").textContent = "";
  } catch (e) {
    setStatus("cleanup_order_msg", String(e), false);
    renderEngines();
  }
}

/** D125: who runs commands and transforms; a refusal (no consent) shows next to it. */
async function saveCommandRoute(): Promise<void> {
  const route = $<HTMLSelectElement>("cmd_route").value as CommandRoute;
  try {
    showOr(await invoke<OrView>("dev_command_route_set", { route }));
    $<HTMLElement>("cmd_route_msg").textContent = "";
  } catch (e) {
    setStatus("cmd_route_msg", String(e), false);
    showCommandRoute();
  }
}

function showCommandRoute(): void {
  $<HTMLSelectElement>("cmd_route").value = views.or?.cleanup.command_route ?? "cleanup";
}

/** Swap with the next shown engine up or down. */
function moveEngine(r: CleanupRoute, dir: -1 | 1): void {
  const list = moveShown(engines().map((e) => ({ ...e })), (e: CleanupEngine) => e.route, available, r, dir);
  if (list) void saveEngines(list);
}

function serverToggled(): void {
  const on = $<HTMLInputElement>("aieng_server_on").checked;
  void saveEngines(withEngine(engines(), "server", on));
}

/** D27: cleanup "None" = No AI (formatting still runs); Verbatim = Auto-format off too. */
function cleanupChoice(p: Prefs): string {
  return p.cleanup_level === "none" && !p.spoken_cleanup ? "verbatim" : p.cleanup_level;
}

/** The warning under the engines (an AI engine is on at a level without AI)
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
  $<HTMLInputElement>("llm_enabled").checked = Boolean(p.llm_enabled);
  $<HTMLSelectElement>("cleanup_level").value = cleanupChoice(p);
  shownLevel = cleanupChoice(p);
  showLevel();
  setField("llm_model_path", p.llm_model_path ?? "");
  setField("llm_lib_path", p.llm_lib_path ?? "");
  ensureOption("llm_timeout_ms", String(p.llm_timeout_ms), seconds(p.llm_timeout_ms));
  showTimeoutNote();
  renderEngines();
}

/** The level before the one being picked (the formatting rules follow the move, D27). */
let shownLevel = "";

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
 *  so Verbatim can switch Auto-format off. */
export function collectAi(): Partial<Prefs> {
  const next: Partial<Prefs> = {};
  next.llm_enabled = $<HTMLInputElement>("llm_enabled").checked;
  const level = $<HTMLSelectElement>("cleanup_level").value;
  next.cleanup_level = level === "verbatim" ? "none" : level;
  if (level === "verbatim") next.spoken_cleanup = false;
  // Raw mode only ever skipped the LLM; "No AI" says that now (D27).
  next.raw_mode = false;
  next.llm_model_path = $<HTMLInputElement>("llm_model_path").value.trim() || null;
  next.llm_lib_path = $<HTMLInputElement>("llm_lib_path").value.trim() || null;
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
    $<HTMLInputElement>("llm_enabled").addEventListener("change", renderEngines);
    $<HTMLSelectElement>("llm_timeout_ms").addEventListener("change", timeoutPicked);
    $<HTMLInputElement>("aieng_server_on").addEventListener("change", serverToggled);
    $<HTMLSelectElement>("cmd_route").addEventListener("change", () => void saveCommandRoute());
    onMove<CleanupRoute>($<HTMLElement>("ai_routes"), "cleanup", moveEngine);
    const level = $<HTMLSelectElement>("cleanup_level");
    for (const b of document.querySelectorAll<HTMLButtonElement>("#level_seg [data-level]")) {
      b.addEventListener("click", () => {
        if (level.value === b.dataset.level) return;
        level.value = b.dataset.level ?? "none";
        // Bubbles to the shell, which saves the prefs.
        level.dispatchEvent(new Event("change", { bubbles: true }));
      });
    }
    // D27: Verbatim is Rules only with the formatting rules off, so the
    // rules switch follows the level (it is shown only at the AI levels).
    level.addEventListener("change", () => {
      const fmt = $<HTMLInputElement>("spoken_cleanup");
      fmt.checked = rulesAfterLevel(level.value, shownLevel, fmt.checked);
      shownLevel = level.value;
    });
    level.addEventListener("change", showLevel);
    views.onOr(() => {
      showTimeoutNote();
      renderEngines();
      showCommandRoute();
    });
    views.onDev(renderEngines);
    prefsStore.subscribe(fill);
    void onEvent<LlmStatus>("llm:status", (e) => showLlm(e.payload));
  },
  async load(): Promise<void> {
    const model = await invoke<ModelInfo>("get_model_status");
    showLlm(model.llm);
    $<HTMLElement>("llm_plugin").textContent = model.llm_plugin;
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

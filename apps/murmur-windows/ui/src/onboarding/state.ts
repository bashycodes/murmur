// First-run setup: the state its steps share and the helpers they all use.

import { $ } from "../lib/dom.js";
import { downloadSource, hasServer, models } from "../features/models.js";
import { invoke } from "../lib/ipc.js";
import { sourceView, type ModelSource, type SourceView } from "../lib/model-source.js";
import { prefsStore, type Prefs } from "../lib/prefs-store.js";
import { setupSteps, type SetupStep, type SpeechRow } from "../lib/setup-model.js";
import { CARD_OF, type SetupConfig } from "../lib/setup-diff.js";
import type { TryLineSource } from "../lib/setup-try.js";
import type { CleanupEngine, DevView, Engine as FnEngine, FieldError, FunctionTile, KeyState, ModelStatus, OrView } from "../lib/types.js";
import { initialCleanup, serverOption, startCleanup, type ServerFacts, type SetupCleanup } from "../lib/setup-cleanup.js";
import { views } from "../lib/views.js";
import { engines as cleanupEngines } from "../features/ai.js";

export type Engine = "pc" | "server" | "cloud";
/** "org" is a way around the numbered steps (org.ts). */
export type Step = SetupStep | "org";

export interface LlmStatus {
  state: string;
  path?: string;
  message?: string;
}
export interface ModelInfo {
  status: ModelStatus;
  default_path: string;
  default_parakeet_dir: string;
  models_dir: string;
  llm: LlmStatus;
  default_llm_path: string;
}

export const st = {
  step: "welcome" as Step,
  engine: "pc" as Engine,
  cleanup: "rules" as SetupCleanup,
  /** The user picked a cleanup option on this run (else it follows the saved settings and the server). */
  cleanupPicked: false,
  /** Step 2's Recommended card, decided when setup opens (setup-engine.ts). */
  recEngine: null as Engine | null,
  model: null as ModelStatus | null,
  info: null as ModelInfo | null,
  openedAt: 0,
  /** Who set the try step's line (setup-try.ts). */
  line: "none" as TryLineSource,
  /** When a finished dictation's result was last shown (ms). */
  resultAt: 0,
  busy: false,
  /** "Download from" as picked on this run (null = as the backend has it). */
  pick: null as ModelSource | null,
  /** Step 3's picked row (preselected: the model in use). */
  modelPick: "parakeet" as SpeechRow,
  /** The user picked a row on this run (else it follows the table once `machine_fit` answers). */
  modelPicked: false,
  /** Step 3's "More languages" is open. */
  moreOpen: false,
  /** The cloud card was the AI server when setup opened (engine.ts `cloudIsOwn`). */
  cloudOwn: false,
  /** A re-run (setup was finished before): the settings it opened with (null: a first run). */
  rerunSnapshot: null as Before | null,
  /** What Keep couldn't put back, shown until the step changes. */
  keepFailed: "",
  /** Server tokens saved on this run (D95 says "Murmur key replaced"; it is never read back). */
  tokenSaves: 0,
  /** The same for the AI server's key (D253). */
  aiKeySaves: 0,
  /** D121: the AI server the Murmur server named in this run's Test / Connect. */
  serverAiUrl: "",
};

/** Step 4's own AI server (D121): the last good test and what it listed. */
export const own = {
  /** Address and typed key of the last good test (`""` = none yet). */
  tested: "",
  speech: [] as string[],
  /** The user edited the address field this session (a recommendation never replaces it, even cleared). */
  typed: false,
};

/** Nothing typed or ticked is left from an earlier run, or from before Keep:
 *  what the fields show is what is saved (their pages fill them from it). */
export function cleanForm(): void {
  Object.assign(own, { tested: "", speech: [], typed: false });
  st.serverAiUrl = "";
  for (const id of ["ob_token", "ob_stt_key", "ob_ai_key"]) $<HTMLInputElement>(id).value = "";
  $<HTMLInputElement>("ob_host").value = views.dev?.form.host ?? "";
  // On the AI server `stt.consent` is that server's, never a yes to OpenRouter.
  $<HTMLInputElement>("ob_stt_consent").checked = views.or?.stt.provider !== "custom" && !!views.or?.stt.consent;
  $<HTMLInputElement>("ob_clean_consent").checked = !!views.or?.cleanup.consent;
  $<HTMLInputElement>("ob_ai_stt").checked = false;
  $<HTMLSelectElement>("ob_ai_model").replaceChildren();
  $<HTMLElement>("ob_ai_model_row").hidden = $<HTMLElement>("ob_ai_stt_row").hidden = true;
  for (const id of ["ob_server_status", "ob_cloud_status", "ob_cleanup_status"]) status(id, "");
}

/**
 * The saved settings a re-run opened with (D95): its choices as setup names
 * them, and the values Keep puts back for a choice that changed.
 */
export interface Before {
  cfg: SetupConfig;
  /** D177: Speech to text's and AI cleanup's chosen engines (`null` = off). */
  functions: Partial<Record<"speech" | "cleanup", FnEngine | null>>;
  stt: OrView["stt"] | null;
  cleanup: { allow: boolean; consent: boolean; engines: CleanupEngine[] } | null;
  prefs: Partial<Prefs>;
  /** Why the servers and engines couldn't be remembered ("" = they were): no Keep then (D253). */
  lost: string;
}

// ------------------------------------------------------------ capabilities

export function has(e: Engine): boolean {
  const caps = views.dev?.caps;
  if (e === "pc") return caps ? caps.local : true;
  if (e === "server") return !!caps?.remote;
  return !!views.or?.supported;
}

/** The server as step 4 sees it: saved in step 2 (`hasServer`) and whether it can clean (D36). */
export function serverFacts(): ServerFacts {
  return { build: has("server"), saved: hasServer(), llm: views.or?.cleanup.status.server_llm };
}

export function hasCleanup(c: SetupCleanup): boolean {
  if (c === "rules") return true;
  if (c === "pc") return views.dev ? views.dev.caps.local || views.dev.capabilities.llm : true;
  if (c === "server") return !serverOption(serverFacts()).disabled;
  // Cloud (OpenRouter) and the AI server both need the cloud client.
  return !!views.or?.supported;
}

/** Step 4's selection from the saved settings (Cloud on, the level, the D36 order). */
export function savedCleanup(): SetupCleanup {
  const p = prefsStore.get();
  const c = initialCleanup(
    {
      cloudAllow: !!views.or?.cleanup.allow,
      provider: views.or?.cleanup.provider,
      aiLevel: !!p && p.cleanup_level !== "none",
      llmEnabled: !!p?.llm_enabled,
      engines: cleanupEngines(),
      // A first run has no choice yet: a server saved in step 2 counts.
      chosen: p?.onboarded ? views.fns?.find((t) => t.function === "cleanup")?.engine : undefined,
    },
    hasServer(),
  );
  return hasCleanup(c) ? c : "rules";
}

/** Step 4's starting option: the table's pick on a fresh install, else the saved one (D117). */
export function firstCleanup(): SetupCleanup {
  const pcFits = models.machine()?.cleanup !== null;
  return startCleanup(savedCleanup(), !!prefsStore.get()?.onboarded, hasCleanup("pc"), pcFits);
}

/** Steps shown: the model step only with speech on this PC (and a build that has it). */
export function steps(): Step[] {
  return setupSteps(has("pc"), st.engine);
}

// ------------------------------------------------------------ helpers

/** D177: a step changes one function, through Settings → Functions' own
 *  write. `consented` = the step's own OpenRouter tick or click, which
 *  answers that consent. */
export async function chooseFunction(fn: string, engine: FnEngine | null, consented = false): Promise<void> {
  const set = (answered: string): Promise<FunctionTile[]> => invoke("dev_function_set", { function: fn, engine, answered });
  try {
    views.setFns(await set(""));
  } catch (e) {
    const msg = String(e);
    if (consented && msg.startsWith("Accept sending")) views.setFns(await set(msg));
    else throw e;
  }
  // Step 2's card follows speech, or its Continue would move it back.
  if (fn === "speech" && engine) st.engine = CARD_OF[engine];
  await refreshDev();
}

/** Speech to text's and AI cleanup's choices, `null` = off (`dev_functions_get`; none = an older backend). */
export function chosenFunctions(): Promise<Before["functions"]> {
  return readFunctions().catch(() => ({}));
}

/** The same, or why they can't be read. */
export async function readFunctions(): Promise<Before["functions"]> {
  const tiles = await invoke<FunctionTile[]>("dev_functions_get");
  if (tiles.length) views.setFns(tiles);
  return Object.fromEntries(tiles.filter((t) => (t.function === "speech" || t.function === "cleanup") && !t.automatic).map((t) => [t.function, t.engine]));
}

export const panel = (s: Step): HTMLElement => document.querySelector<HTMLElement>(`#onboarding [data-ob-step="${s}"]`) as HTMLElement;

export function status(id: string, text: string, ok?: boolean): void {
  const e = $<HTMLElement>(id);
  e.textContent = text;
  e.classList.toggle("ok", ok === true);
  e.classList.toggle("err", ok === false);
}

export function nextBtn(s: Step): HTMLButtonElement {
  return panel(s).querySelector<HTMLButtonElement>('[data-ob="next"]') as HTMLButtonElement;
}

export function keySet(): boolean {
  return !!views.or?.key.set;
}

/** Fill both "OpenRouter API key" rows: a saved key is not asked for again. */
export function showKeyRows(): void {
  for (const r of document.querySelectorAll<HTMLElement>("#onboarding [data-ob-key-row]")) {
    const input = r.querySelector<HTMLInputElement>("[data-ob-key]") as HTMLInputElement;
    const desc = r.querySelector<HTMLElement>("[data-ob-key-desc]") as HTMLElement;
    if (keySet()) {
      input.placeholder = `saved ${views.or?.key.masked ?? ""}`;
      desc.textContent = "A key is saved. Paste a new one only to replace it.";
    }
  }
}

/** Save a typed OpenRouter key; true when a key is (now) saved. */
export async function saveKey(inputId: string, statusId: string): Promise<boolean> {
  const typed = $<HTMLInputElement>(inputId).value.trim();
  if (typed) {
    try {
      await invoke<KeyState>("dev_cloud_set_key", { key: typed });
      $<HTMLInputElement>(inputId).value = "";
      views.setOr(await invoke<OrView>("dev_or_get"));
      showKeyRows();
    } catch (e) {
      status(statusId, String(e), false);
      return false;
    }
  }
  if (!keySet()) {
    status(statusId, "Paste your OpenRouter API key first.", false);
    return false;
  }
  return true;
}

export async function refreshDev(): Promise<void> {
  views.setDev(await invoke<DevView>("dev_get"));
}

export function errText(e: unknown): string {
  if (Array.isArray(e)) return (e as FieldError[]).map((x) => x.message).join("; ");
  return String(e);
}

/** "Download from" over where downloads come from (the backend's catalogue). */
export function srcView(): SourceView {
  return sourceView({ pick: st.pick, effective: downloadSource(), remote: !!views.dev?.caps.remote, serverSet: hasServer() });
}

/** "Step n of N" on the open step (N follows step 2's pick: no model step off this PC). */
export function showCounter(): void {
  const list = steps();
  const over = panel(st.step).querySelector<HTMLElement>(".lw-ob-head .fl-overline");
  if (over) over.textContent = `Step ${list.indexOf(st.step) + 1} of ${list.length}`;
}

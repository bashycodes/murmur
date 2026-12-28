// A re-run of setup (D95): the line saying what Finish changes, and Keep to put it back.

import { $ } from "../lib/dom.js";
import { hebrewEntry, models } from "../features/models.js";
import { invoke } from "../lib/ipc.js";
import { languageNames } from "../lib/model-pages.js";
import { prefsStore, type Prefs } from "../lib/prefs-store.js";
import { PARAKEET_TITLE, whisperRow } from "../lib/setup-model.js";
import { CARD_OF, changesLine, savedEngine, setupChanges, type Labels, type SetupChange, type SetupConfig, type SpeechModel } from "../lib/setup-diff.js";
import type { DevView, Engine as FnEngine, OrView } from "../lib/types.js";
import { engineLabel } from "../lib/engine-status.js";
import { providerOf } from "../lib/provider-names.js";
import { views } from "../lib/views.js";
import { engines as cleanupEngines } from "../features/ai.js";
import { type Before, type Engine, chooseFunction, chosenFunctions, cleanForm, errText, has, readFunctions, savedCleanup, st } from "./state.js";
import { activeModel } from "./model.js";
import { cleanupForm, cloudConsent } from "./cleanup.js";
import { renderTry } from "./try.js";

/** The engine speech is on now (an address counts trimmed, as everywhere). */
export function speechEngine(): FnEngine | null {
  const dev = views.dev?.form;
  if (!dev) return null;
  const chosen = views.fns?.find((t) => t.function === "speech")?.engine;
  return savedEngine({ route_order: dev.route_order, allow_client: dev.allow_client, allow_server: dev.allow_server, host: dev.host, cloudStt: !!views.or?.stt.allow, own: providerOf(views.or) === "custom", chosen });
}

/** Its card on step 2. */
export function savedSpeech(): Engine | null {
  const e = speechEngine();
  return e && CARD_OF[e];
}

/** Names for the line only; choices are compared as saved. */
const LABELS: Labels = {
  modelName: (m: SpeechModel) => (m.asr_engine === "parakeet" ? PARAKEET_TITLE : whisperRow(m.model_path, models.catalog()).title),
  hebrewName: (model: string) => hebrewEntry(model)?.title ?? model,
  languageNames,
};

/** Setup's choices as the saved settings have them now. */
function savedConfig(): SetupConfig {
  const p = prefsStore.get();
  const ai = views.or?.supported ? views.or.cleanup.custom : undefined;
  return {
    engine: speechEngine(),
    host: views.dev?.form.host.trim() ?? "",
    tokenSaves: st.tokenSaves,
    model: has("pc") && p ? { asr_engine: p.asr_engine, model_path: p.model_path, parakeet_model_dir: p.parakeet_model_dir } : null,
    source: p?.model_source ?? "",
    cleanup: savedCleanup(),
    cleanupOff: views.fns?.find((t) => t.function === "cleanup")?.engine === null,
    llmPath: p?.llm_model_path ?? null,
    ai: ai && { url: ai.base_url, models: [ai.model, views.or?.stt.custom_model ?? ""], consent: ai.consent, key: `${st.aiKeySaves} ${ai.key.masked}` },
    ptt: p?.shortcuts.ptt || "Right Alt",
    mic: p?.microphone ?? null,
    // Setup's folder import (features/model-folder.ts) sets these too.
    hebrew: p ? { model: p.hebrew_model ?? "", dir: p.hebrew_model_dir ?? null } : undefined,
    lid: p?.lid_model_path ?? null,
    language: p ? { codes: [...p.languages], keyboard: p.keyboard_language === true } : undefined,
  };
}

export async function snapshot(): Promise<Before> {
  const or = views.or;
  const p = prefsStore.get();
  // Both saved servers with their keys are kept by the backend, so Keep can put them back without a key ever reaching this page.
  let lost = "";
  const functions = await invoke("setup_server_snapshot")
    .then(readFunctions)
    .catch((e): Before["functions"] => {
      lost = errText(e);
      return {};
    });
  return {
    lost,
    cfg: savedConfig(),
    functions,
    stt: or?.supported ? { ...or.stt } : null,
    cleanup: or?.supported
      ? { allow: or.cleanup.allow, consent: cloudConsent(), engines: cleanupEngines().map((e) => ({ ...e })) }
      : null,
    prefs: p
      ? {
          asr_engine: p.asr_engine,
          model_path: p.model_path,
          parakeet_model_dir: p.parakeet_model_dir,
          model_source: p.model_source,
          llm_enabled: p.llm_enabled,
          cleanup_level: p.cleanup_level,
          raw_mode: p.raw_mode,
          llm_model_path: p.llm_model_path,
          shortcuts: { ...p.shortcuts },
          microphone: p.microphone,
          hebrew_model: p.hebrew_model,
          hebrew_model_dir: p.hebrew_model_dir ?? null,
          lid_model_path: p.lid_model_path ?? null,
          languages: [...p.languages],
          keyboard_language: p.keyboard_language === true,
        }
      : {},
  };
}

export function changes(): SetupChange[] {
  return st.rerunSnapshot ? setupChanges(st.rerunSnapshot.cfg, savedConfig(), LABELS) : [];
}

/** Step 5 on a re-run: the line saying what Finish leaves changed, with Keep / Change. */
export function renderSummary(): void {
  const box = $<HTMLElement>("ob_summary");
  box.hidden = !st.rerunSnapshot;
  if (!st.rerunSnapshot) return;
  const list = changes();
  const { lost } = st.rerunSnapshot;
  const noKeep = lost && list.length ? ` Your old setup can't be put back: ${sentence(lost)}` : "";
  $<HTMLElement>("ob_summary_text").textContent = st.keepFailed || changesLine(list) + noKeep;
  $<HTMLElement>("ob_summary_keep").hidden = !list.length || !!lost;
  $<HTMLElement>("ob_summary_change").hidden = !list.length;
}

const USES: Record<FnEngine, string> = { device: "This PC", server: "the Murmur server", own_ai: "the AI server", openrouter: "OpenRouter" };

/** `e` as a sentence. */
const sentence = (e: unknown): string => errText(e).replace(/\.?$/, ".");

/**
 * Keep: put back what each changed choice had when setup opened. Every part is
 * tried whatever became of the others; what can't go back is said in the
 * summary. Speech comes before all but the servers it may need. Speech or AI
 * cleanup that can't go back, or whose server can't, stays on this PC or is off:
 * audio and text never go on to an engine or address being undone (D252, D253).
 */
export async function keepBefore(): Promise<void> {
  const b = st.rerunSnapshot;
  if (!b || b.lost) return;
  const keys = new Set(changes().map((c) => c.key));
  const savedPrefs = <K extends keyof Prefs>(...ks: K[]): Partial<Prefs> =>
    Object.fromEntries(ks.filter((k) => k in b.prefs).map((k) => [k, b.prefs[k]])) as Partial<Prefs>;
  const failed: string[] = [];
  const part = (run: () => Promise<unknown>): Promise<unknown> => run().catch((e) => failed.push(errText(e)));
  // The servers that still have this run's address or key.
  const wrong = new Set<FnEngine>();
  const address = (engine: FnEngine, run: () => Promise<void>): Promise<void> =>
    run().catch((e) => {
      wrong.add(engine);
      failed.push(`The ${engineLabel(engine)} isn't back: ${sentence(e)}`);
    });
  if (keys.has("host") || keys.has("token")) {
    await address("server", async () => {
      views.setDev(await invoke<DevView>("setup_server_restore"));
      st.tokenSaves = 0;
    });
  }
  if (keys.has("aiHost") || keys.has("aiKey") || keys.has("aiModels")) {
    await address("own_ai", async () => {
      const or = await invoke<OrView>("setup_ai_server_restore");
      st.aiKeySaves = 0;
      views.setOr(or);
    });
  }
  // D177: the functions as they were, `null` = off. A yes to OpenRouter that was
  // there is given again; the AI server's audio consent is never one (D252).
  const now = await chosenFunctions();
  const functionBack = async (fn: "speech" | "cleanup", name: string, consented: boolean): Promise<void> => {
    const was = b.functions[fn];
    const at = now[fn];
    const gone = !!was && wrong.has(was);
    if (was === undefined || (at === was && !gone)) return;
    let why = "";
    if (!gone) {
      try {
        return await chooseFunction(fn, was, consented);
      } catch (e) {
        why = `: ${sentence(e)}`;
      }
    }
    const again = (left: string): number => failed.push(`${name} ${left}${why || "."} Choose it again under Settings → Functions.`);
    if (at === "device") return void again("stays on This PC");
    try {
      if (at !== null) await chooseFunction(fn, null);
      again("is off now");
    } catch (e) {
      failed.push(`${name} can't be turned off: ${sentence(e)} It still uses ${at ? USES[at] : "the engine"}${!at || wrong.has(at) ? " from this run" : ""}.`);
    }
  };
  await functionBack("speech", "Speech to text", !!b.stt?.consent && b.stt.provider !== "custom");
  await functionBack("cleanup", "AI cleanup", !!b.cleanup?.consent);
  // After the functions: whose consent the old list needs follows AI cleanup's engine.
  await part(async () => {
    if (!views.or?.supported) return;
    views.setOr(await invoke<OrView>("dev_or_get"));
    if (!keys.has("cleanup") || !b.cleanup) return;
    // An old switch left on without a yes needs none: Functions decides (D177).
    if (views.or.cleanup.allow !== b.cleanup.allow && (!b.cleanup.allow || b.cleanup.consent)) {
      views.setOr(await invoke<OrView>("dev_or_set_cleanup", { form: cleanupForm(b.cleanup.allow, b.cleanup.consent) }));
    }
    views.setOr(await invoke<OrView>("dev_cleanup_set_engines", { engines: b.cleanup.engines }));
  });
  const back: Partial<Prefs> = {};
  if (keys.has("model")) Object.assign(back, savedPrefs("asr_engine", "model_path", "parakeet_model_dir"));
  if (keys.has("hebrew")) Object.assign(back, savedPrefs("hebrew_model", "hebrew_model_dir"));
  if (keys.has("lid")) Object.assign(back, savedPrefs("lid_model_path"));
  if (keys.has("language")) Object.assign(back, savedPrefs("languages", "keyboard_language"));
  if (keys.has("source")) Object.assign(back, savedPrefs("model_source"));
  if (keys.has("cleanup") || keys.has("llmPath")) Object.assign(back, savedPrefs("llm_enabled", "cleanup_level", "raw_mode", "llm_model_path"));
  if (keys.has("ptt")) Object.assign(back, savedPrefs("shortcuts"));
  if (keys.has("mic")) Object.assign(back, savedPrefs("microphone"));
  if (Object.keys(back).length) await part(() => prefsStore.save(back));
  // The engine speech is on now (it may have stayed on This PC); off: the old one's card.
  const card = savedSpeech() ?? (b.cfg.engine && CARD_OF[b.cfg.engine]);
  if (card) st.engine = card;
  st.cleanup = savedCleanup();
  st.cleanupPicked = false;
  st.modelPick = activeModel();
  st.pick = null;
  cleanForm();
  st.keepFailed = failed.join(" ");
  renderTry();
  renderSummary();
}

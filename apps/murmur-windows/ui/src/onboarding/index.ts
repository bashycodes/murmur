// First-run setup: a full-window overlay over the app shell, shown while
// prefs.onboarded is false or when the user asks for it again (Settings →
// Appearance and app). Five steps: welcome, where speech runs (engine.ts),
// the speech model (model.ts), AI cleanup (cleanup.ts) and try it (try.ts).
// Each step saves its choice with the existing commands on Continue; Finish
// sets onboarded = true. Nothing downloads by itself (D9/D31), and a server
// test or OpenRouter consent happens only on the user's own click.
// This module: moving between the steps, and the public init/open.

import { hasServer, models, setDownloadSource } from "../features/models.js";
import { $, html } from "../lib/dom.js";
import { invoke, onEvent } from "../lib/ipc.js";
import type { ModelSource } from "../lib/model-source.js";
import { prefsStore } from "../lib/prefs-store.js";
import { providerOf } from "../lib/provider-names.js";
import { fileState, initialModel, type SpeechRow } from "../lib/setup-model.js";
import { STEP_OF } from "../lib/setup-diff.js";
import { arrived, pillLine, type NewestRow, type PillState } from "../lib/setup-try.js";
import type { ModelStatus, RouteView } from "../lib/types.js";
import { initialEngine, recommendedEngine } from "../lib/setup-engine.js";
import type { SetupCleanup } from "../lib/setup-cleanup.js";
import { views } from "../lib/views.js";
import { pollCleanupStatus } from "../features/ai.js";
import { TEMPLATE } from "./templates.js";
import { type Engine, errText, firstCleanup, has, hasCleanup, type LlmStatus, type ModelInfo, chosenFunctions, cleanForm, nextBtn, own, panel, showCounter, showKeyRows, st, status, type Step, steps } from "./state.js";
import { applyEngine, cloudIsOwn, connectServer, pickEngine, placeServerForm, renderEngine, testServer } from "./engine.js";
import { activeModel, applyModel, folder, initModelStep, pickModelRow, recRow, renderModel, rowEntry } from "./model.js";
import { applyCleanup, llmEntry, llmLine, pickCleanup, pickLlm, renderCleanup, renderCleanupOptions, renderCloudConsent, renderLlmModel, renderOwn, testOwn } from "./cleanup.js";
import { orgStep } from "./org.js";
import { checkReady, pressLine, recheckReady, recordPtt, renderTry, showResult, tryOpen, typePtt } from "./try.js";
import { changes, keepBefore, renderSummary, savedSpeech, snapshot } from "./rerun.js";

/** The organization screen was opened from Settings, not from the first screen: Back closes it. */
let orgFromSettings = false;
let onDone: () => Promise<void> = async () => {};
/** The window was closed since setup started to open: the backend dropped the old servers. */
let windowClosed = false;

/** Re-draw the open step after the server, the catalogue or a download changed. */
function rerender(): void {
  if (st.step === "try") renderSummary();
  if (st.step === "model") renderModel();
  else if (st.step === "engine") placeServerForm();
  else if (st.step === "cleanup") {
    // The table answers after the step opened: an untouched fresh install follows it (D117).
    const before = st.cleanup;
    if (!st.cleanupPicked && !prefsStore.get()?.onboarded) st.cleanup = firstCleanup();
    if (st.cleanup !== before) renderCleanup();
    else {
      renderCleanupOptions();
      renderCloudConsent();
      renderOwn();
      renderLlmModel();
    }
  }
}

// ------------------------------------------------------------ navigation

function show(s: Step): void {
  st.step = s;
  st.keepFailed = "";
  for (const p of document.querySelectorAll<HTMLElement>("#onboarding [data-ob-step]")) p.hidden = p.dataset.obStep !== s;
  const scroller = panel(s).querySelector<HTMLElement>("[data-ob-scroll]");
  if (scroller) scroller.scrollTop = 0;
  if (s === "org") return;
  if (s === "engine") renderEngine();
  else showCounter();
  if (s === "model") {
    renderModel();
    // A fresh listing for "Not on the Murmur server" each time the step opens.
    if (models.fromServer()) void models.refreshServer();
  }
  if (s === "cleanup") {
    // A server saved in step 2 on this run counts; a pick made here stays.
    if (!st.cleanupPicked || !hasCleanup(st.cleanup)) st.cleanup = firstCleanup();
    renderCleanup();
    if (models.fromServer()) void models.refreshServer();
    // Whether the server has an AI model (D36), for "Recommended"; the answer redraws through views.onOr.
    void pollCleanupStatus();
  }
  if (s === "try") {
    renderTry();
    st.openedAt = Date.now();
    st.line = "none";
    $<HTMLElement>("ob_result").hidden = true;
    void checkReady();
    renderSummary();
    $<HTMLTextAreaElement>("ob_try_box").focus();
  }
  // The first screen: its heading, because a focus ring on the first choice would look like a pick.
  panel(s).querySelector<HTMLElement>(s === "welcome" ? "h1" : '[data-ob="next"]')?.focus({ preventScroll: true });
  if (s === "try") $<HTMLTextAreaElement>("ob_try_box").focus();
}

async function next(): Promise<void> {
  if (st.step === "org") return orgStep.next();
  if (st.busy) return;
  st.busy = true;
  const btn = nextBtn(st.step);
  btn.disabled = true;
  try {
    let ok = true;
    if (st.step === "engine") ok = await applyEngine().catch((e) => {
      $<HTMLElement>("ob_engine_hint").textContent = errText(e);
      return false;
    });
    if (st.step === "model") ok = await applyModel();
    if (st.step === "cleanup") ok = await applyCleanup();
    if (!ok) return;
    if (st.step === "try") {
      await finish();
      return;
    }
    const list = steps();
    show(list[list.indexOf(st.step) + 1]);
  } finally {
    st.busy = false;
    btn.disabled = false;
    if (st.step === "model") renderModel();
  }
}

/** "Download from": the pick shows at once; the backend switches after the save. */
function pickSource(src: ModelSource): void {
  st.pick = src;
  status("ob_server_status", "");
  rerender();
  void setDownloadSource(src).catch((err) => console.error("model_source", err));
}

function back(): void {
  if (st.step === "org") return orgStep.back();
  const list = steps();
  const i = list.indexOf(st.step);
  if (i > 0) show(list[i - 1]);
}

async function finish(): Promise<void> {
  try {
    await prefsStore.save({ onboarded: true });
  } catch (e) {
    console.error("onboarded save failed", e);
  }
  if (st.rerunSnapshot) void invoke("setup_server_forget").catch((e) => console.error("setup_server_forget", e));
  st.rerunSnapshot = null;
  $<HTMLElement>("onboarding").hidden = true;
  document.body.classList.remove("lw-ob-open");
  void onDone();
}

function noKeepOnceClosed(): void {
  if (!windowClosed || !st.rerunSnapshot) return;
  st.rerunSnapshot.lost ||= "the window was closed.";
  renderSummary();
}

function openOrg(go: boolean): void {
  show("org");
  void orgStep.open(go);
}

/** Change: back to the step of the first choice that changed. */
function changeFirst(): void {
  const first = changes()[0];
  if (!first) return;
  const to = STEP_OF[first.key];
  show(steps().includes(to) ? to : "engine");
}

// ------------------------------------------------------------ choices from the saved settings

function initialChoices(): void {
  const dev = views.dev?.form;
  const or = views.or;
  const p = prefsStore.get();
  // Once per run: a server saved on this run (Test / Connect) doesn't move the badge.
  const facts = { has, serverSaved: hasServer() };
  st.recEngine = recommendedEngine(facts);
  st.engine = initialEngine(savedSpeech(), !!p?.onboarded, facts);
  st.cloudOwn = providerOf(or) === "custom";
  // Speech's own engine wins over the view.
  st.cloudOwn = cloudIsOwn();
  st.cleanup = firstCleanup();
  st.cleanupPicked = false;
  st.modelPick = initialModel(activeModel(), !!p?.onboarded, fileState(st.model), recRow());
  st.modelPicked = false;
  st.moreOpen = false;
  cleanForm();
  $<HTMLInputElement>("ob_token").placeholder = dev?.token_saved ? "Saved" : "Paste the key";
  $<HTMLElement>("ob_token_desc").textContent = dev?.token_saved
    ? "A Murmur key is saved. Paste a new one only to replace it."
    : "Shown when you set up the Murmur server.";
  showKeyRows();
}

// ------------------------------------------------------------ public

export const onboarding = {
  /** Mount the overlay (hidden) once at boot. `done` runs after Finish / Set up later. */
  init(done: () => Promise<void>): void {
    onDone = done;
    document.body.append(html(TEMPLATE));
    const root = $<HTMLElement>("onboarding");
    initModelStep();
    orgStep.init({
      reload: () => onDone(),
      finish: () => void finish(),
      general: () => {
        initialChoices();
        show("engine");
      },
      back: (wrote) => {
        // A re-run compares with the settings it opened with (D95), and they are not those anymore.
        if (orgFromSettings || (wrote && st.rerunSnapshot)) return void finish();
        if (wrote) initialChoices();
        show("welcome");
      },
    });
    root.addEventListener("click", (e) => {
      const t = e.target as HTMLElement;
      const act = t.closest<HTMLElement>("[data-ob]")?.dataset.ob;
      if (act === "next") void next();
      else if (act === "back") back();
      else if (act === "skip") void finish();
      else if (act === "org") openOrg(false);
      const eng = t.closest<HTMLElement>("[data-ob-engine]")?.dataset.obEngine;
      if (eng) pickEngine(eng as Engine);
      const cl = t.closest<HTMLElement>("[data-ob-cleanup]")?.dataset.obCleanup;
      if (cl) pickCleanup(cl as SetupCleanup);
      // A speech model row: a click anywhere on it picks it (Download too).
      const row = t.closest<HTMLElement>("[data-ob-model]")?.dataset.obModel;
      if (row && !t.closest("[data-ob-dl-cancel]")) pickModelRow(row as SpeechRow);
      if (t.closest("[data-ob-pick=llm]")) void pickLlm();
      const src = t.closest<HTMLElement>("[data-ob-src]")?.dataset.obSrc;
      if (src) pickSource(src as ModelSource);
      const dl = t.closest<HTMLElement>("[data-ob-dl]")?.dataset.obDl;
      const dlEntry = dl ? rowEntry(dl as SpeechRow) : undefined;
      if (dlEntry) void models.confirmAndStart(dlEntry.id);
      const stop = t.closest<HTMLElement>("[data-ob-dl-cancel]")?.dataset.obDlCancel;
      const stopEntry = stop ? rowEntry(stop as SpeechRow) : undefined;
      if (stopEntry) void models.cancel(stopEntry.id);
    });
    // Space / Enter on a focused speech model row picks it, as on a radio.
    for (const r of root.querySelectorAll<HTMLElement>("[data-ob-model]")) {
      r.addEventListener("keydown", (e) => {
        if (e.target !== r || (e.key !== " " && e.key !== "Enter")) return;
        e.preventDefault();
        pickModelRow(r.dataset.obModel as SpeechRow);
      });
    }
    $<HTMLButtonElement>("ob_model_more").addEventListener("click", () => {
      st.moreOpen = !st.moreOpen;
      // Folding it away while Whisper is picked goes back to the recommended one.
      if (!st.moreOpen && st.modelPick === "whisper") st.modelPick = "parakeet";
      renderModel();
    });
    $<HTMLInputElement>("ob_stt_consent").addEventListener("change", () => status("ob_cloud_status", ""));
    $<HTMLInputElement>("ob_clean_consent").addEventListener("change", () => status("ob_cleanup_status", ""));
    // D121: the own AI server is tested once its address or key is typed (leaving the field).
    $<HTMLInputElement>("ob_ai_url").addEventListener("input", () => {
      own.typed = true;
      renderOwn();
    });
    for (const id of ["ob_ai_url", "ob_ai_key"]) $<HTMLInputElement>(id).addEventListener("change", () => void testOwn());
    $<HTMLButtonElement>("ob_test_conn").addEventListener("click", () => void (st.step === "engine" ? testServer() : connectServer()));
    $<HTMLButtonElement>("ob_llm_dl_start").addEventListener("click", () => {
      const e = llmEntry();
      if (e) void models.confirmAndStart(e.id);
    });
    $<HTMLButtonElement>("ob_llm_dl_cancel").addEventListener("click", () => {
      const e = llmEntry();
      if (e) void models.cancel(e.id);
    });
    $<HTMLSelectElement>("ob_mic").addEventListener("change", () => {
      void prefsStore.save({ microphone: $<HTMLSelectElement>("ob_mic").value || null });
    });
    $<HTMLButtonElement>("ob_ptt_change").addEventListener("click", () => void recordPtt());
    $<HTMLButtonElement>("ob_summary_keep").addEventListener("click", () => void keepBefore());
    $<HTMLButtonElement>("ob_summary_change").addEventListener("click", changeFirst);
    $<HTMLButtonElement>("ob_ptt_type").addEventListener("click", typePtt);
    $<HTMLInputElement>("ob_ptt").addEventListener("change", async () => {
      const p = prefsStore.get();
      const v = $<HTMLInputElement>("ob_ptt").value.trim();
      if (!p || !v) return;
      try {
        await prefsStore.save({ shortcuts: { ...p.shortcuts, ptt: v } });
        $<HTMLInputElement>("ob_ptt").hidden = true;
        $<HTMLButtonElement>("ob_ptt_change").hidden = false;
      } catch (e) {
        $<HTMLElement>("ob_shortcut_desc").textContent = String(e);
        return;
      }
      renderTry();
    });
    // Download progress, and the prefs the backend saved when one finished.
    models.onChange(rerender);
    prefsStore.subscribe(rerender);
    views.onDev(rerender);
    views.onOr(rerender);
    void onEvent<{ id: string; state: string }>("model:download", (e) => {
      if (e.payload.state !== "done") return;
      void invoke<ModelInfo>("get_model_status").then((i) => {
        st.info = i;
        st.model = i.status;
        if (st.step === "model") renderModel();
        recheckReady();
      });
    });
    void onEvent<ModelStatus>("model:status", (e) => {
      st.model = e.payload;
      if (st.step === "model") renderModel();
      recheckReady();
    });
    void onEvent<null>("setup:forgotten", () => {
      windowClosed = true;
      noKeepOnceClosed();
    });
    void onEvent<LlmStatus>("llm:status", (e) => {
      if (st.info) st.info.llm = e.payload;
      if (st.step === "cleanup") $<HTMLElement>("ob_llm_status").textContent = llmLine(e.payload);
    });
    void onEvent<RouteView>("dev:route", (e) => showResult(e.payload));
    // D75: the pill's state, so a press shows here too: listening, working,
    // and why it failed (no model, server unreachable) instead of nothing.
    void onEvent<PillState>("dictation:status", (e) => {
      if (!tryOpen()) return;
      const line = pillLine(e.payload);
      if (line) pressLine(line);
    });
    void onEvent<null>("history:changed", () => {
      if (!tryOpen()) return;
      // Builds whose dictations bypass the router still say it arrived.
      // A route result just before or just after this one wins.
      const at = Date.now();
      setTimeout(async () => {
        const [row] = await invoke<NewestRow[]>("history_list", { query: "", limit: 1 }).catch(() => []);
        if (st.resultAt >= at - 2000 || !tryOpen() || !arrived(row, st.openedAt)) return;
        st.resultAt = Date.now();
        pressLine({ text: "It works. Your dictation arrived.", bad: false });
      }, 300);
    });
  },

  isOpen(): boolean {
    return !$<HTMLElement>("onboarding").hidden;
  },

  /** Show setup from the first step, choices filled from the saved settings.
   *  `org`: at "Set up with my organization"; "reset" also starts it. */
  async open(org?: "org" | "reset"): Promise<void> {
    try {
      const [info, mics] = await Promise.all([
        invoke<ModelInfo>("get_model_status"),
        invoke<string[]>("list_microphones"),
        models.refresh().catch(() => []),
      ]);
      st.info = info;
      st.model = info.status;
      $<HTMLSelectElement>("ob_mic").replaceChildren(new Option("System default", ""), ...mics.map((m) => new Option(m, m)));
    } catch (e) {
      console.error("setup: model status failed", e);
    }
    await chosenFunctions();
    initialChoices();
    folder?.reset();
    // A re-run keeps the current setup and says before Finish what it changes (D95).
    st.tokenSaves = 0;
    st.aiKeySaves = 0;
    windowClosed = false;
    st.rerunSnapshot = prefsStore.get()?.onboarded ? await snapshot() : null;
    noKeepOnceClosed();
    st.pick = null;
    $<HTMLElement>("onboarding").hidden = false;
    document.body.classList.add("lw-ob-open");
    document.querySelector<HTMLElement>('#onboarding [data-ob="org"]')!.hidden = !has("server");
    orgFromSettings = !!org;
    if (org) openOrg(org === "reset");
    else show("welcome");
  },
};

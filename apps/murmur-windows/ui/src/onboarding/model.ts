// Setup step 3: the speech model (shown only when speech runs on this PC).

import { $ } from "../lib/dom.js";
import { FolderChecklist } from "../features/model-folder.js";
import { mb, models, progressLine, type CatalogEntry } from "../features/models.js";
import { invoke } from "../lib/ipc.js";
import { prefsStore } from "../lib/prefs-store.js";
import { fitText, fitWarning, recommendedRow } from "../lib/machine-fit.js";
import { chip, fileState, initialModel, PARAKEET_TITLE, whisperRow, type FileState, type SpeechRow, type WhisperRow } from "../lib/setup-model.js";
import { errText, type ModelInfo, nextBtn, st, status } from "./state.js";

/** The Parakeet row's model (model_catalog id). */
const PARAKEET_ID = "parakeet-tdt-0.6b-v2-int8";
/** Catalogue models the Parakeet row stands for, for the table's pick (D117). */
const PARAKEET_IDS = [PARAKEET_ID, "parakeet-unified-en-0.6b-int8"];

/** Step 3's recommended row: the machine-class table's pick for this PC (Parakeet until it answers). */
export function recRow(): SpeechRow {
  return recommendedRow(models.machine(), PARAKEET_IDS);
}

/** Step 3's "Use model files on this PC" checklist (made at init). */
export let folder: FolderChecklist | null = null;
/** Step 3's side note as the template has it (folder mode says something else). */
let modelNote = "";

export function activeModel(): SpeechRow {
  return prefsStore.get()?.asr_engine === "parakeet" ? "parakeet" : "whisper";
}

/** The Whisper row: the model the prefs' file stands for. */
function whisper(): WhisperRow {
  return whisperRow(prefsStore.get()?.model_path, models.catalog());
}

/** The catalogue model behind a row (the Whisper row follows the prefs' file). */
export function rowEntry(id: SpeechRow, w: WhisperRow = whisper()): CatalogEntry | undefined {
  if (id === "parakeet") return models.entry(PARAKEET_ID);
  return w.id ? models.entry(w.id) : undefined;
}

/**
 * Whether the row's model is on this PC: the one in use as the backend
 * found its file, else the catalogue's `installed`. A file nothing knows
 * about (the backend said nothing, no catalogue entry) is "unknown": never
 * shown Installed or saved on a guess.
 */
function rowFile(id: SpeechRow, e: CatalogEntry | undefined): FileState {
  const known = id === activeModel() ? fileState(st.model) : "unknown";
  if (known !== "unknown") return known;
  return e ? (e.installed ? "present" : "missing") : "unknown";
}

/** Percent of a running download (or check) of `e`, else null. */
function downloadPct(e: CatalogEntry | undefined): number | null {
  if (!e || !models.busy(e.id)) return null;
  const p = models.progress(e.id);
  return p?.total ? Math.round((p.received / p.total) * 100) : 0;
}

export function pickModelRow(id: SpeechRow): void {
  st.modelPick = id;
  st.modelPicked = true;
  renderModel();
}

/** Step 3 with a folder picked: its checklist instead of the download rows. */
function renderFolderMode(): boolean {
  const on = !!folder?.open;
  $<HTMLElement>("ob_model_rows").hidden = on;
  $<HTMLElement>("ob_files_line").hidden = on || !models.canImport();
  $<HTMLElement>("ob_files_back").hidden = !on || !!folder?.busy;
  $<HTMLElement>("ob_model_note").textContent = on
    ? "The models are copied from that folder and checked against fingerprints built into Murmur. Nothing is downloaded unless you press Download."
    : modelNote;
  if (!on) return false;
  status("ob_model_status", "");
  const next = nextBtn("model");
  next.disabled = !!folder?.busy;
  $<HTMLElement>("ob_model_hint").textContent = folder?.busy ? "Copying the models…" : "";
  return true;
}

export function renderModel(): void {
  if (renderFolderMode()) return;
  const w = whisper();
  const other = $<HTMLElement>("ob_model_other");
  const more = $<HTMLButtonElement>("ob_model_more");
  // The Whisper row picked (a re-run with Whisper in use) keeps "More languages" open.
  if (st.modelPick === "whisper") st.moreOpen = true;
  other.hidden = !st.moreOpen;
  more.setAttribute("aria-expanded", String(st.moreOpen));
  (more.querySelector(".lw-ob-chev") as HTMLElement).textContent = st.moreOpen ? "▾" : "▸";
  // The table answers after the step opened: an untouched new install follows it.
  if (!st.modelPicked) st.modelPick = initialModel(activeModel(), !!prefsStore.get()?.onboarded, fileState(st.model), recRow());
  const rec = recRow();
  const machine = models.machine();
  let picked = { installed: false, busy: false, canDownload: false, why: "" };
  for (const r of document.querySelectorAll<HTMLElement>("#onboarding [data-ob-model]")) {
    const id = r.dataset.obModel as SpeechRow;
    const e = rowEntry(id, w);
    const on = id === st.modelPick;
    r.classList.toggle("is-on", on);
    r.setAttribute("aria-checked", String(on));
    (r.querySelector("[data-ob-rec]") as HTMLElement).hidden = id !== rec;
    (r.querySelector("[data-ob-model-title]") as HTMLElement).textContent = id === "parakeet" ? PARAKEET_TITLE : w.title;
    const size = e ? `${mb(e.size)} · ` : "";
    const fits = fitText(machine, e?.id);
    (r.querySelector("[data-ob-model-desc]") as HTMLElement).textContent =
      (id === "parakeet" ? `${size}English only, the quickest` : `${size}Many languages${e ? "" : " · your own file"}`) + (fits ? ` · ${fits}` : "");
    const pct = downloadPct(e);
    const file = rowFile(id, e);
    const installed = file === "present";
    const c = chip(file, pct);
    const badge = r.querySelector<HTMLElement>("[data-ob-chip]") as HTMLElement;
    badge.hidden = !c;
    badge.textContent = c?.text ?? "";
    badge.className = `fl-badge fl-badge-${c?.kind ?? "light"}`;
    badge.dataset.state = c?.state ?? "unknown";
    const busy = pct !== null;
    const canStart = !!e && models.canStart(e);
    const dl = r.querySelector<HTMLButtonElement>("[data-ob-dl]") as HTMLButtonElement;
    dl.hidden = installed || busy || !canStart;
    dl.disabled = models.busy();
    dl.textContent = e && models.progress(e.id)?.state === "error" ? "Try again" : "Download";
    (r.querySelector("[data-ob-dl-cancel]") as HTMLElement).hidden = !busy;
    renderProgress(
      r.querySelector("[data-ob-dl-box]") as HTMLElement,
      r.querySelector("[data-ob-dl-bar]") as HTMLElement,
      r.querySelector("[data-ob-dl-line]") as HTMLElement,
      e,
      busy,
    );
    if (on) {
      const why =
        installed || busy || canStart
          ? ""
          : e && models.notOnServer(e)
            ? "Your server doesn't have this model. After setup, download it from the internet in Settings → Functions → Speech to text."
            : "This version of Murmur can't download it. Copy the model to this PC and press Use model files on this PC… below.";
      // A pick that doesn't fit this PC warns but is still allowed (D117).
      picked = { installed, busy, canDownload: canStart, why: why || fitWarning(machine, e?.id, id === "parakeet" ? PARAKEET_TITLE : w.title) };
    }
  }
  const m = st.model;
  const failed = m?.state === "failed" && st.modelPick === activeModel();
  status("ob_model_status", failed ? `It didn't load: ${m?.message ?? ""}` : picked.why, failed ? false : undefined);
  // Continue once the picked model is there or downloading. One this setup
  // can't fetch is added in Settings, so setup never gets stuck here.
  const next = nextBtn("model");
  next.disabled = !picked.installed && !picked.busy && picked.canDownload;
  $<HTMLElement>("ob_model_hint").textContent = next.disabled
    ? "Download it to continue"
    : picked.busy
      ? "You can carry on. It finishes in the background."
      : "";
}

/** Continue on the model step: the picked model becomes the one in use (a download sets it when done). */
export async function applyModel(): Promise<boolean> {
  // A folder's models were set up by their import (or skipped on purpose).
  if (folder?.open) return true;
  const pick = st.modelPick;
  if (pick === activeModel() || rowFile(pick, rowEntry(pick)) !== "present") return true;
  try {
    await prefsStore.save({ asr_engine: pick });
    st.model = (await invoke<ModelInfo>("get_model_status")).status;
    return true;
  } catch (e) {
    status("ob_model_status", errText(e), false);
    return false;
  }
}

/** A download's progress bar and line (3b), shared by the speech and cleanup rows. */
export function renderProgress(box: HTMLElement, bar: HTMLElement, line: HTMLElement, e: CatalogEntry | undefined, busy: boolean): void {
  const p = e ? models.progress(e.id) : undefined;
  const shown = !!p && p.state !== "done";
  box.hidden = !shown;
  box.classList.toggle("is-err", p?.state === "error");
  bar.hidden = !busy;
  if (!p || !shown) return;
  const pct = p.total ? Math.round((p.received / p.total) * 100) : 0;
  bar.setAttribute("aria-valuenow", String(pct));
  (bar.firstElementChild as HTMLElement).style.width = `${pct}%`;
  line.textContent = progressLine(p, e);
}

/** Step 3's folder checklist and its buttons (once, at init). */
export function initModelStep(): void {
  modelNote = $<HTMLElement>("ob_model_note").textContent ?? "";
  folder = new FolderChecklist($<HTMLElement>("ob_folder"));
  folder.onChange(() => {
    if (st.step === "model") renderFolderMode();
  });
  $<HTMLButtonElement>("ob_files").addEventListener("click", () => {
    void folder?.choose().then((picked) => picked && renderModel());
  });
  $<HTMLButtonElement>("ob_files_back").addEventListener("click", () => {
    folder?.reset();
    renderModel();
  });
}

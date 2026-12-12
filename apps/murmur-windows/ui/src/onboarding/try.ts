// Setup step 5: try a dictation, change the push-to-talk keys, pick the microphone.

import { models } from "../features/models.js";
import { $, el } from "../lib/dom.js";
import { invoke } from "../lib/ipc.js";
import { captureChord, stopCapture } from "../lib/keycapture.js";
import { prefsStore } from "../lib/prefs-store.js";
import { readinessErrorLine, readinessLine, RECHECK_MS, type Readiness, type TryLine } from "../lib/setup-try.js";
import type { RouteView } from "../lib/types.js";
import { cloudWhere, providerOf } from "../lib/provider-names.js";
import { views } from "../lib/views.js";
import { st } from "./state.js";

let recordingPtt = false;

function showRecording(on: boolean): void {
  recordingPtt = on;
  $<HTMLElement>("ob_ptt_rec").hidden = !on;
  $<HTMLElement>("ob_ptt_type").hidden = !on;
  $<HTMLButtonElement>("ob_ptt_change").textContent = on ? "Cancel" : "Change";
}

/** Change: hold the new push-to-talk keys and let go (keyboard hook,
 *  lib/keycapture.ts); it saves through the field's `change`. */
export async function recordPtt(): Promise<void> {
  if (recordingPtt) {
    showRecording(false);
    stopCapture();
    return;
  }
  showRecording(true);
  const r = await captureChord();
  if (!recordingPtt) return; // Cancel / Type instead
  showRecording(false);
  if ("chord" in r) {
    const i = $<HTMLInputElement>("ob_ptt");
    i.value = r.chord;
    i.dispatchEvent(new Event("change"));
  } else if (r.message) {
    $<HTMLElement>("ob_shortcut_desc").textContent = r.message;
  }
}

/** Type instead: the text field, for keys that can't be pressed. */
export function typePtt(): void {
  showRecording(false);
  stopCapture();
  const i = $<HTMLInputElement>("ob_ptt");
  i.hidden = false;
  $<HTMLButtonElement>("ob_ptt_change").hidden = true;
  i.focus();
  i.select();
}

export function renderTry(): void {
  const p = prefsStore.get();
  const ptt = p?.shortcuts.ptt || "Right Alt";
  $<HTMLElement>("ob_keys").replaceChildren(...ptt.split("+").map((k) => el("kbd", "fl-kbd", k.trim())));
  const hf = p?.shortcuts.hands_free;
  $<HTMLElement>("ob_shortcut_desc").textContent = `Hold ${ptt.replace(/\+/g, " + ")} to talk.${hf ? ` ${hf.replace(/\+/g, " + ")} = hands-free.` : ""}`;
  const pttInput = $<HTMLInputElement>("ob_ptt");
  if (document.activeElement !== pttInput) pttInput.value = ptt;
  const mic = $<HTMLSelectElement>("ob_mic");
  mic.value = p?.microphone ?? "";
}

const WHERE: Record<string, string> = {
  local: "on this PC",
  client: "on this PC",
  remote: "by your server",
  server: "by your server",
};

/** Where the try-it dictation ran; the cloud route by the saved provider (D96). */
const whereRan = (engine: string): string | undefined => (engine === "cloud" ? cloudWhere(providerOf(views.or)) : WHERE[engine]);

function setResult(line: TryLine): void {
  const r = $<HTMLElement>("ob_result");
  r.hidden = false;
  r.classList.toggle("is-bad", line.bad);
  $<HTMLElement>("ob_result_text").textContent = line.text;
}

export function tryOpen(): boolean {
  return st.step === "try" && !$<HTMLElement>("onboarding").hidden;
}

export function showResult(v: RouteView): void {
  const last = v.last;
  if (!last || last.at_ms < st.openedAt || !tryOpen()) return;
  st.resultAt = Date.now();
  const good = last.status === "FORMATTED" || last.status === "RAW_TRANSCRIPT";
  const where = whereRan(last.engine ?? "") ?? (last.engine ? `by ${last.engine}` : "");
  const secs = (ms: number): string => `${(ms / 1000).toFixed(1)} s`;
  pressLine({
    bad: !good,
    text: good
      ? `It works. Heard ${where} in ${secs(last.asr_ms)}${last.total_ms > last.asr_ms ? `, ready in ${secs(last.total_ms)}` : ""}.`
      : `That didn't work: ${last.notice ?? last.empty_reason ?? last.status}. Try again, or check Settings → Functions → Speech to text after setup.`,
  });
}

let recheckTimer: ReturnType<typeof setTimeout> | undefined;

/** D75: say up front when a press cannot work (no model, no server) instead
 *  of leaving the step silent. A press that already reached the pill wins.
 *  While the line is shown it is checked again every RECHECK_MS, so a server
 *  that comes up or a model that finishes clears it. */
export async function checkReady(): Promise<void> {
  clearTimeout(recheckTimer);
  const opened = st.openedAt;
  let line: TryLine | null;
  try {
    line = readinessLine(await invoke<Readiness>("setup_readiness"), models.busy());
  } catch (e) {
    line = readinessErrorLine(e);
  }
  if (!tryOpen() || st.openedAt !== opened || st.line === "press") return;
  if (line) {
    setResult(line);
    st.line = "check";
    recheckTimer = setTimeout(recheckReady, RECHECK_MS);
  } else {
    if (st.line === "check") $<HTMLElement>("ob_result").hidden = true; // ready now
    st.line = "none";
  }
}

/** Check again while the "can't work yet" line is up (timer, model events). */
export function recheckReady(): void {
  if (tryOpen() && st.line === "check") void checkReady();
}

/** A press reached the pill or a dictation finished: it owns the line now. */
export function pressLine(line: TryLine): void {
  clearTimeout(recheckTimer);
  st.line = "press";
  setResult(line);
}

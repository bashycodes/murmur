// Setup's "Now try it" step (D75): the line under the practice box. A press
// that cannot start (no speech model, no server) says why here too, not only
// on the pill. Pure, so `npm test` runs it on the
// built dist without a page.

import type { LastDictation } from "./types.js";

/** `setup_readiness`: can a dictation start now (router_adapter::Readiness). */
export type Readiness =
  | { state: "ready"; engine: "local" | "remote" | "cloud" }
  | { state: "not_ready"; message: string };

/** What the line under the box shows now. `check`: the readiness check's
 *  "can't work yet" (re-checked while shown); `press`: a press reached the
 *  pill or a dictation finished (a later check never covers it). */
export type TryLineSource = "none" | "check" | "press";

/** While the check's line is shown, look again this often (a server that
 *  comes up, a model that finishes loading clears it). */
export const RECHECK_MS = 5000;

/** The pill's state (dictation::OverlayState, `dictation:status`). */
export interface PillState {
  state: string;
  message?: string;
}

/** A backend sentence without its final full stop, to put inside ours. */
const bare = (m: string): string => m.trim().replace(/\.+$/, "");

export interface TryLine {
  text: string;
  bad: boolean;
}

/** Before the user talks: `null` = ready, nothing to say. `downloading`: a
 *  speech model download started in the model step is still running. */
export function readinessLine(r: Readiness, downloading = false): TryLine | null {
  if (r.state === "ready") return null;
  if (downloading) {
    return { text: "The speech model is still downloading. Hold the shortcut once it's done.", bad: false };
  }
  return {
    text: `Dictation can't work yet. ${r.message} You can fix it later in Settings.`,
    bad: true,
  };
}

/** A failed readiness call (e.g. the app is still starting). */
export function readinessErrorLine(e: unknown): TryLine {
  return { text: `Couldn't check whether dictation is ready: ${String(e)}`, bad: true };
}

/** The newest History row, as far as setup needs it. */
export interface NewestRow {
  ts: number;
  error?: string | null;
}

/** A dictation made since setup opened arrived; not one that failed (its row says why), nor a change to an older one. */
export const arrived = (row: NewestRow | undefined, openedAt: number): boolean => !!row && row.ts >= openedAt && !row.error;

/** Why a finished dictation gave no text. */
export const notHeard = (l: Pick<LastDictation, "notice" | "empty_reason" | "error" | "status">): string =>
  `That didn't work: ${bare(l.notice ?? l.empty_reason ?? l.error ?? l.status)}. Try again.`;

/** While and after the user holds the shortcut. `null` = keep the current line
 *  (resting, or a finished dictation, which `dev:route` / history report). */
export function pillLine(s: PillState): TryLine | null {
  switch (s.state) {
    case "active_ptt":
      return { text: "Listening… let go when you're done.", bad: false };
    case "active_locked":
      return { text: "Listening…", bad: false };
    case "processing":
      return { text: "Turning your words into text…", bad: false };
    case "error":
      return {
        text: `That didn't work: ${bare(s.message ?? "unknown error")}. Try again.`,
        bad: true,
      };
    case "notice":
      return { text: `${bare(s.message ?? "Nothing came through")}. Hold the shortcut, speak, then let go.`, bad: true };
    default:
      return null;
  }
}

// What the Murmur bar's bubble shows for a pill state (src/overlay.ts).
// Pure, so `npm test` checks it on the built dist.

import { fixFor, type Fix } from "./fix-for.js";

/** error / notice: a dot + one message; answer: Command Mode's answer to
 *  a question about the selection, a multi-line card (nothing was pasted);
 *  speaking: the selection being read aloud, with Pause / Resume and Stop. */
export type BubbleKind = "error" | "notice" | "answer" | "speaking";

/** How much of the selection the "Reading aloud" bubble shows. */
export const READING_CHARS = 80;

/** `lead` ("Reading aloud", or "Paused") and the start of `text` on one line. */
export function reading(text: string, lead = "Reading aloud"): string {
  const t = text.trim().replace(/\s+/g, " ");
  return `${lead}: ${t.length > READING_CHARS ? `${t.slice(0, READING_CHARS).trimEnd()}…` : t}`;
}

export interface Bubble {
  text: string;
  kind: BubbleKind;
  /** The settings page that fixes it; never on an answer (its text is the
   *  AI's, not ours, so "server" in it means nothing). */
  fix: Fix | null;
  /** Read aloud: the card's Pause / Resume control (the status says
   *  whether the voice is held; the page keeps no state of its own); none
   *  while generating (only Stop). */
  pause?: "pause" | "resume";
  /** Read aloud before its first audio: a spinner, "Generating…" and Stop. */
  generating?: boolean;
}

/** The bubble of a pill state; null = none of its own (the live transcript
 *  or a cloud notice may use the bubble then). */
export function bubbleFor(s: {
  state: string;
  message?: string;
  paused?: boolean;
  notice?: string;
  generating?: boolean;
}): Bubble | null {
  const text = s.message ?? "";
  if (!text) return null;
  if (s.state === "answer") return { text, kind: "answer", fix: null };
  if (s.state === "speaking") {
    if (s.generating) return { text: "Generating…", kind: "speaking", fix: null, generating: true };
    return s.paused
      ? { text: reading(text, "Paused"), kind: "speaking", fix: null, pause: "resume" }
      : // A missing voice ("No Hebrew voice installed") leads while the default one reads.
        { text: reading(text, s.notice ? `${s.notice} · Reading aloud` : undefined), kind: "speaking", fix: null, pause: "pause" };
  }
  if (s.state === "error" || s.state === "notice") return { text, kind: s.state, fix: fixFor(text) };
  return null;
}

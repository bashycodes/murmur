// Setup's "Set up with my organization" (D222, src/org_setup.rs): what the
// page shows for each state of its three steps. Pure, so `npm test` runs it
// on the built dist without a page.

/** Why a step stopped: the backend's line, and its code. */
export interface OrgFailure {
  code: string;
  text: string;
}

export interface OrgState {
  /** The step that runs next, runs or failed: connection, settings, speech model; 3 = all done. */
  step: 0 | 1 | 2 | 3;
  running: boolean;
  failed: OrgFailure | null;
  /** The organization setup names a speech model (known after step 2). */
  model: boolean;
  /** Setup was finished before: this is a change to a working app. */
  onboarded: boolean;
}

export interface OrgView {
  /** The one main button. */
  next: string;
  /** Back; Cancel on a question; Stop while the speech model comes in. */
  back: string;
  backOff: boolean;
  /** "Connect anyway", beside the main button: the server's or the AI server's address is public and not encrypted. */
  anyway: boolean;
  /** The certificate fingerprint is asked for only when it is the way on. */
  fingerprint: boolean;
  /** The steps' marks; null = not shown (nothing started, or no model named). */
  marks: (string | null)[];
}

/** An error of `invoke` as a failure (Tauri's own errors are plain text). */
export function asFailure(e: unknown): OrgFailure {
  const f = e as Partial<OrgFailure> | null;
  return typeof f?.text === "string" ? { code: f.code ?? "", text: f.text } : { code: "", text: String(e) };
}

export function orgView(s: OrgState): OrgView {
  const code = s.failed?.code ?? "";
  const asks = code === "plaintext" || code === "ai_plaintext";
  const started = s.step > 0 || s.running || !!s.failed;
  const mark = (i: number): string | null => {
    if (!started || (i === 2 && s.step > 1 && !s.model)) return null;
    if (s.step > i) return "Done";
    if (s.step < i) return "";
    if (s.running) return "Working…";
    return ["folder", "size", "no_setup"].includes(code) ? "" : "Not done";
  };
  let next = "Connect";
  if (s.running) next = s.step === 0 ? "Connecting…" : "Setting up…";
  else if (s.step === 3) next = "Finish";
  else if (code === "folder") next = "Open folder";
  else if (code === "size") next = "Download";
  else if (code === "no_setup") next = s.onboarded ? "Close" : "Continue";
  else if (s.failed) next = "Try again";
  return {
    next,
    back: s.running && s.step === 2 ? "Stop" : asks ? "Cancel" : "Back",
    backOff: s.running && s.step < 2,
    anyway: asks,
    fingerprint: code === "cert_untrusted" || code === "cert_mismatch",
    marks: [0, 1, 2].map(mark),
  };
}

/** What is left to do after the last step, all of it; empty = ready. */
export function leftLine(notes: string[], ask: number): string {
  return [...notes, ...(ask ? ["Your organization uses OpenRouter. Allow it, or finish without it."] : [])].join(" ");
}

/** Red, or only the next question or what the person asked for. */
export function isError(f: OrgFailure): boolean {
  return !["folder", "size", "no_setup", "cancelled"].includes(f.code);
}

/** The line for a failure; a folder, a download's size or an AI server is named before the yes to it. */
export function failureLine(f: OrgFailure): string {
  if (f.code === "folder") return `The speech model is in ${f.text}. Open it only if you know this folder.`;
  if (f.code === "size") return `Download ${Math.max(1, Math.round(Number(f.text) / 1e6))} MB of speech models from your Murmur server?`;
  if (f.code === "ai_plaintext") return `AI server ${f.text} isn't encrypted: others could read your key and text.`;
  return f.text;
}

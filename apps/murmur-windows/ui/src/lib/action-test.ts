// A test run on the plugin editor's graph, its pure part: the step results
// the backend reports (`voice-action:steps`, src/action_run.rs), how a
// retry folds into them, and the badge each result puts on its node.

import { STT_NODE, TRIGGER_NODE } from "./voice-actions.js";

/** One step of a run (`StepResult` in src/voice_actions.rs). */
export interface StepResult {
  id: string;
  ok: boolean;
  ms: number;
  /** The text (AI step) or the envelope JSON (a sink) it got. */
  input: string;
  output: string;
  error: string | null;
}

/** Who ran it (the event's `source`): the held shortcut, or a typed test. */
export type RunSource = "typed" | "spoken";

/** A node's badge: `ok` null is neither (Speech to text). */
export interface Badge {
  ok: boolean | null;
  text: string;
}

/** A run's steps after a report: a retry replaces its step's result (or
 *  adds it), anything else is a new run. */
export function mergeSteps(shown: StepResult[], steps: StepResult[], retry: boolean): StepResult[] {
  if (!retry) return steps;
  const out = [...shown];
  for (const s of steps) {
    const at = out.findIndex((x) => x.id === s.id);
    if (at >= 0) out[at] = s;
    else out.push(s);
  }
  return out;
}

/** The node a result belongs to: its step, or the trigger (the plugin)
 *  for a refused run, which has no step id. */
export function resultNode(s: StepResult): string {
  return s.id || TRIGGER_NODE;
}

function jsonObject(text: string): Record<string, unknown> | null {
  try {
    const v: unknown = JSON.parse(text);
    if (v && typeof v === "object" && !Array.isArray(v)) return v as Record<string, unknown>;
  } catch {
    // not JSON
  }
  return null;
}

/** The node badges for `steps`: one per result (`ok · 120 ms`), plus
 *  Speech to text's: the raw transcript of a spoken run, else "skipped".
 *  A pop-up step (id in `popups`) that ran shows its text instead: what
 *  the bubble shows (D139; a dry run shows no bubble, so this is where its
 *  text shows). */
export function nodeBadges(steps: StepResult[], source: RunSource, popups: ReadonlySet<string> = new Set()): Map<string, Badge> {
  const out = new Map<string, Badge>();
  for (const s of steps) {
    const text = s.ok && popups.has(s.id) ? `“${s.output.replace(/\n/g, " · ")}”` : `${s.ok ? "ok" : "failed"} · ${s.ms} ms`;
    out.set(resultNode(s), { ok: s.ok, text });
  }
  const first = steps.find((s) => s.id);
  if (!first) return out;
  if (source === "typed") {
    out.set(STT_NODE, { ok: null, text: "skipped" });
    return out;
  }
  // A sink's envelope carries the raw transcript. shortcut: when the AI step
  // failed no sink ran, so this falls back to the cleaned text it got.
  const raw = steps.map((s) => jsonObject(s.input)?.raw).find((r) => typeof r === "string");
  out.set(STT_NODE, { ok: null, text: `“${typeof raw === "string" ? raw : first.input}”` });
  return out;
}

/** What "Retry" gives step `id`: what it got, except that a sink's
 *  envelope takes the fields of the latest earlier result (a retried AI
 *  step). `null` when it has no result. */
export function retryInput(shown: StepResult[], id: string): string | null {
  const at = shown.findIndex((s) => s.id === id);
  if (at < 0) return null;
  const input = shown[at].input;
  const env = jsonObject(input);
  if (!env || !("fields" in env)) return input;
  for (const s of shown.slice(0, at).reverse()) {
    const fields = s.ok ? jsonObject(s.output) : null;
    if (fields) return JSON.stringify({ ...env, fields });
  }
  return input;
}

/** The live region's line for a finished run. */
export function runSummary(steps: StepResult[], name: (id: string) => string): string {
  const bad = steps.find((s) => !s.ok);
  if (bad) return `Test failed${bad.id ? ` at ${name(bad.id)}` : ""}: ${bad.error ?? "no reason given"}`;
  return `Test passed: ${steps.length} ${steps.length === 1 ? "step" : "steps"} ok`;
}

/** JSON shown indented, anything else as it came. */
export function pretty(text: string): string {
  try {
    const v: unknown = JSON.parse(text);
    if (v && typeof v === "object") return JSON.stringify(v, null, 2);
  } catch {
    // not JSON
  }
  return text;
}

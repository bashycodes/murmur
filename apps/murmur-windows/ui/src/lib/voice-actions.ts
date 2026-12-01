// Voice actions (Settings → Voice actions): the stored model
// (`murmur_core::actions`, src/voice_actions.rs) and the linear editor's
// view of it. Pure, so tests/voice-actions.test.mjs can run it.
//
// The stored model is a graph (steps with ids and `next` edges, `entry` =
// the trigger's edges) so a node editor can load the same actions later.
// This editor draws only one shape: the trigger, then a primary sink and
// at most one "also" sink, both sent the same dictation. Any other shape
// opens read-only (`toLinear` returns null) and is saved back untouched.

/** One step (`murmur_core::actions::Step`); unknown keys are kept. */
export interface ActionStep {
  id: string;
  kind: string;
  url?: string;
  path?: string;
  next?: string[];
  [k: string]: unknown;
}

/** One saved action (`murmur_core::actions::Action`); unknown keys are kept. */
export interface VoiceAction {
  id: string;
  name: string;
  enabled: boolean;
  template?: string;
  /** `hold` + `chord`, or a newer build's trigger (kept, never run here). */
  trigger: { kind: string; chord?: string; [k: string]: unknown };
  entry: string[];
  layout?: Record<string, unknown>;
  steps: ActionStep[];
  [k: string]: unknown;
}

/** `prefs.voice_actions`. */
export interface VoiceActions {
  v: number;
  items: VoiceAction[];
}

/** Most actions (`murmur_core::actions::MAX_ACTIONS`; the backend checks again). */
export const MAX_ACTIONS = 20;
export const MAX_NAME = 40;

export type SinkKind = "paste" | "webhook" | "script";

export interface Sink {
  kind: SinkKind;
  /** Webhook only. */
  url: string;
  /** Script only: the full path of the file it runs. */
  path?: string;
}

/** What the linear editor shows and edits. */
export interface Linear {
  name: string;
  enabled: boolean;
  chord: string;
  primary: Sink;
  also: Sink | null;
}

function isSink(s: ActionStep | undefined): s is ActionStep {
  return !!s && ["paste", "webhook", "script"].includes(s.kind) && (s.next ?? []).length === 0;
}

/** The editor's view of `a`, or null when it is a shape the editor can't draw. */
export function toLinear(a: VoiceAction): Linear | null {
  if (a.trigger.kind !== "hold") return null;
  const n = a.entry.length;
  if (n < 1 || n > 2 || a.steps.length !== n) return null;
  const sinks = a.entry.map((id) => a.steps.find((s) => s.id === id));
  if (!sinks.every(isSink)) return null;
  const [p, also] = (sinks as ActionStep[]).map((s) => ({
    kind: s.kind as SinkKind,
    url: s.url ?? "",
    ...(s.kind === "script" ? { path: s.path ?? "" } : {}),
  }));
  return { name: a.name, enabled: a.enabled, chord: a.trigger.chord ?? "", primary: p, also: also ?? null };
}

/** `s` as a step: `old`'s id, and its other keys while the kind stays. */
function step(s: Sink, old: ActionStep | undefined, id: string): ActionStep {
  const rest: ActionStep = { ...(old && old.kind === s.kind ? old : { id, kind: s.kind }) };
  delete rest.url;
  delete rest.path;
  if (s.kind === "webhook") return { ...rest, id, kind: "webhook", url: s.url.trim(), next: [] };
  if (s.kind === "script") return { ...rest, id, kind: "script", path: (s.path ?? "").trim(), next: [] };
  return { ...rest, id, kind: "paste", next: [] };
}

/** The stored action for an editor's `l`. Everything else of `base` stays:
 *  its id, template, layout, unknown keys, and each step's id (so a graph
 *  editor's positions still match); only a new step gets a new id. */
export function fromLinear(l: Linear, base: Pick<VoiceAction, "id"> & Partial<VoiceAction>): VoiceAction {
  const old = (base.entry ?? []).map((id) => base.steps?.find((s) => s.id === id));
  const taken = (base.steps ?? []).map((s) => s.id);
  const fresh = (want: string): string => {
    let id = want;
    for (let k = 2; taken.includes(id); k++) id = `${want}_${k}`;
    taken.push(id);
    return id;
  };
  const sinks = [l.primary, ...(l.also ? [l.also] : [])];
  const steps = sinks.map((s, i) => step(s, old[i], old[i]?.id ?? fresh(i ? "also" : "send")));
  return {
    ...base,
    id: base.id,
    name: l.name.trim(),
    enabled: l.enabled,
    trigger: { kind: "hold", chord: l.chord.trim() },
    entry: steps.map((s) => s.id),
    steps,
  };
}

/** Two sinks that would paste twice, POST to one URL or run one script twice. */
export function sameSink(a: Sink, b: Sink): boolean {
  if (a.kind !== b.kind) return false;
  if (a.kind === "script") return (a.path ?? "").trim().toLowerCase() === (b.path ?? "").trim().toLowerCase();
  return a.kind === "paste" || a.url.trim() === b.url.trim();
}

/** The file name of a script path (Windows or / separators). */
export function fileName(path: string): string {
  return path.trim().split(/[\\/]/).pop() ?? "";
}

/** A new action id (`va_` + 4 characters) none of `taken` has. */
export function newActionId(taken: string[], random: () => number = Math.random): string {
  for (;;) {
    const id = `va_${Math.floor(random() * 36 ** 4)
      .toString(36)
      .padStart(4, "0")}`;
    if (!taken.includes(id)) return id;
  }
}

/** The URL without its query string: never shown in full (it may hold a token). */
export function redactUrl(url: string): string {
  const u = url.trim();
  const cut = u.search(/[?#]/);
  return cut < 0 ? u : `${u.slice(0, cut)}?…`;
}

/** A URL the backend will at least try to check (https:// or http://). */
export function looksLikeUrl(url: string): boolean {
  return /^https?:\/\/\S+$/i.test(url.trim());
}

/** Where one sink sends, in a few words. */
export function sinkLabel(s: Sink): string {
  if (s.kind === "paste") return "Paste where you are";
  if (s.kind === "script") return s.path?.trim() ? `Script ${fileName(s.path)}` : "Script (no file yet)";
  return s.url.trim() ? `Webhook ${redactUrl(s.url)}` : "Webhook (no URL yet)";
}

/** One line for the list: where the action sends. */
export function summary(a: VoiceAction): string {
  const l = toLinear(a);
  if (!l) return "Made elsewhere: open it to see its steps";
  return [l.primary, ...(l.also ? [l.also] : [])].map(sinkLabel).join(" + ");
}

/** The line under the editor: what is missing, or what happens. */
export function actionStatus(l: Linear): { ready: boolean; text: string } {
  const sinks = [l.primary, ...(l.also ? [l.also] : [])];
  if (l.also && sameSink(l.primary, l.also)) {
    return { ready: false, text: "“Also send to” is the same as “Send to”: pick another place or nothing." };
  }
  const bad = sinks.find((s) => s.kind === "webhook" && s.url.trim() && !looksLikeUrl(s.url));
  if (bad) return { ready: false, text: "The URL must start with https:// or http://." };
  if (sinks.some((s) => s.kind === "webhook" && !s.url.trim())) return { ready: false, text: "Off until you set a URL." };
  if (sinks.some((s) => s.kind === "script" && !s.path?.trim())) return { ready: false, text: "Off until you choose a script." };
  const k = l.chord.trim();
  if (!k) return { ready: false, text: "Off until you set a shortcut." };
  if (!l.enabled) return { ready: false, text: "Switched off." };
  const where = sinks.map((s) =>
    s.kind === "paste" ? "pasted where you are" : s.kind === "script" ? `given to ${fileName(s.path ?? "")}` : `sent to ${redactUrl(s.url)}`,
  );
  const pasted = sinks.some((s) => s.kind === "paste");
  return {
    ready: true,
    text: `On: hold ${k}, speak and let go. The text is ${where.join(" and ")}${pasted ? "" : " and not pasted"}.`,
  };
}

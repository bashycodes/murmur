// Plugins (the Plugins page; code keeps the old voice-action names): the stored model
// (`murmur_core::actions`, src/voice_actions.rs) and the linear editor's
// view of it. Pure, so tests/voice-actions.test.mjs can run it.
//
// The stored model is a graph (steps with ids and `next` edges, `entry` =
// the trigger's edges) so a node editor can load the same actions later.
// This editor draws only one shape: the trigger, an optional AI step that
// reads fields out of the dictation, then one sink (D133: one output per
// plugin). Any other shape opens read-only (`toLinear` returns null) and
// is saved back untouched.

import { Serial } from "./serial.js";

/** One step (`murmur_core::actions::Step`); unknown keys are kept. */
export interface ActionStep {
  id: string;
  kind: string;
  url?: string;
  path?: string;
  /** AI step only. */
  prompt?: string;
  fields?: Field[];
  next?: string[];
  [k: string]: unknown;
}

/** One field an AI step reads (`murmur_core::actions::Field`). */
export interface Field {
  name: string;
  /** What the value looks like (`YYYY-MM-DD or null`). */
  hint?: string;
}

/** The AI step the editor draws. */
export interface AiStep {
  prompt: string;
  fields: Field[];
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
  /** Step 2: read fields with AI first (null = off). */
  ai: AiStep | null;
  primary: Sink;
}

function isSink(s: ActionStep | undefined): s is ActionStep {
  return !!s && ["paste", "webhook", "script"].includes(s.kind) && (s.next ?? []).length === 0;
}

/** The editor's view of `a`, or null when it is a shape the editor can't draw. */
export function toLinear(a: VoiceAction): Linear | null {
  if (a.trigger.kind !== "hold") return null;
  const first = a.entry.length === 1 ? a.steps.find((s) => s.id === a.entry[0]) : undefined;
  const aiStep = first?.kind === "interpret" ? first : undefined;
  const ids = aiStep ? (aiStep.next ?? []) : a.entry;
  const n = ids.length;
  if (n !== 1 || a.steps.length !== n + (aiStep ? 1 : 0)) return null;
  const s = a.steps.find((x) => x.id === ids[0]);
  if (!isSink(s)) return null;
  const p = { kind: s.kind as SinkKind, url: s.url ?? "", ...(s.kind === "script" ? { path: s.path ?? "" } : {}) };
  const ai = aiStep ? { prompt: aiStep.prompt ?? "", fields: (aiStep.fields ?? []).map((f) => ({ ...f })) } : null;
  return { name: a.name, enabled: a.enabled, chord: a.trigger.chord ?? "", ai, primary: p };
}

/** The fields box's text: one field per line, `name: hint`. */
export function fieldsText(fields: Field[]): string {
  return fields.map((f) => (f.hint?.trim() ? `${f.name}: ${f.hint.trim()}` : f.name)).join("\n");
}

/** The fields typed in the box (one per line or `;`-separated, `name: hint`). */
export function parseFields(text: string): Field[] {
  return text
    .split(/[\n;]/)
    .map((line) => {
      const at = line.indexOf(":");
      const name = (at < 0 ? line : line.slice(0, at)).trim();
      const hint = at < 0 ? "" : line.slice(at + 1).trim();
      return hint ? { name, hint } : { name };
    })
    .filter((f) => f.name);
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
  const oldAi = base.steps?.find((s) => s.kind === "interpret");
  const old = (oldAi?.next ?? base.entry ?? []).map((id) => base.steps?.find((s) => s.id === id));
  const taken = (base.steps ?? []).map((s) => s.id);
  const fresh = (want: string): string => {
    let id = want;
    for (let k = 2; taken.includes(id); k++) id = `${want}_${k}`;
    taken.push(id);
    return id;
  };
  const steps = [step(l.primary, old[0], old[0]?.id ?? fresh("send"))];
  const entry = steps.map((s) => s.id);
  if (l.ai) {
    const ai: ActionStep = {
      ...(oldAi ?? {}),
      id: oldAi?.id ?? fresh("ai"),
      kind: "interpret",
      prompt: l.ai.prompt.trim(),
      fields: l.ai.fields.map((f) => (f.hint?.trim() ? { name: f.name.trim(), hint: f.hint.trim() } : { name: f.name.trim() })),
      next: entry,
    };
    return {
      ...base,
      id: base.id,
      name: l.name.trim(),
      enabled: l.enabled,
      trigger: { kind: "hold", chord: l.chord.trim() },
      entry: [ai.id],
      steps: [ai, ...steps],
    };
  }
  return {
    ...base,
    id: base.id,
    name: l.name.trim(),
    enabled: l.enabled,
    trigger: { kind: "hold", chord: l.chord.trim() },
    entry,
    steps,
  };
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
  if (!l) return a.steps.length === 1 ? "1 step, shown below" : `${a.steps.length} steps, shown below`;
  const sink = sinkLabel(l.primary);
  return l.ai ? `AI reads ${l.ai.fields.map((f) => f.name).join(", ") || "fields"}, then ${sink}` : sink;
}

/** The line under the editor: what is missing, or what happens. */
export function actionStatus(l: Linear): { ready: boolean; text: string } {
  const s = l.primary;
  if (s.kind === "webhook" && s.url.trim() && !looksLikeUrl(s.url)) return { ready: false, text: "The URL must start with https:// or http://." };
  if (s.kind === "webhook" && !s.url.trim()) return { ready: false, text: "Off until you set a URL." };
  if (s.kind === "script" && !s.path?.trim()) return { ready: false, text: "Off until you choose a script." };
  if (l.ai && !l.ai.fields.length) return { ready: false, text: "Off until you list the fields for the AI step." };
  const names = l.ai?.fields.map((f) => f.name) ?? [];
  if (new Set(names).size < names.length) return { ready: false, text: "Two fields share a name." };
  const k = l.chord.trim();
  if (!k) return { ready: false, text: "Off until you set a shortcut." };
  if (!l.enabled) return { ready: false, text: "Switched off." };
  const where =
    s.kind === "paste" ? "pasted where you are" : s.kind === "script" ? `given to ${fileName(s.path ?? "")}` : `sent to ${redactUrl(s.url)}`;
  const pasted = s.kind === "paste";
  return {
    ready: true,
    text: `On: hold ${k}, speak and let go. ${l.ai ? "AI reads the fields, then the text is" : "The text is"} ${where}${pasted ? "" : " and not pasted"}.`,
  };
}

// ------------------------------------------------------------ graph view
// The Plugins page draws each action as a graph (pages/plugins.ts). Two
// fixed nodes come first and are never stored: the trigger and Speech to
// text. Each step's position is `layout[step id]` = integer {x, y}, the
// node's top-left corner in pixels.

export const NODE_W = 184;
export const NODE_H = 56;
export const COL_W = 232;
export const ROW_H = 80;
/** The fixed nodes' ids; `@` never starts a step id (`va_`, `send`, …). */
export const TRIGGER_NODE = "@trigger";
export const STT_NODE = "@stt";

export interface Point {
  x: number;
  y: number;
}

export const FIXED: Record<string, Point> = { [TRIGGER_NODE]: { x: 0, y: 0 }, [STT_NODE]: { x: COL_W, y: 0 } };

/** A stored position, or null when it isn't integer {x, y}. */
export function layoutPoint(v: unknown): Point | null {
  const p = v as Partial<Point> | null;
  return p && typeof p === "object" && Number.isInteger(p.x) && Number.isInteger(p.y) ? { x: p.x!, y: p.y! } : null;
}

/** Two nodes at `a` and `b` would cover each other. */
export function overlaps(a: Point, b: Point): boolean {
  return Math.abs(a.x - b.x) < NODE_W && Math.abs(a.y - b.y) < NODE_H;
}

/** Each step's column: its longest path from the trigger (unreachable = 0;
 *  a cycle stops after as many waves as there are steps). */
function depths(a: VoiceAction): Map<string, number> {
  const d = new Map<string, number>();
  let wave = a.entry;
  for (let k = 0; wave.length && k <= a.steps.length; k++) {
    for (const id of wave) d.set(id, k);
    wave = [...new Set(wave.flatMap((id) => a.steps.find((s) => s.id === id)?.next ?? []))];
  }
  return d;
}

/** `a` with an integer {x, y} in `layout` for every step that has none
 *  (or a broken one): in its column, in the first row free of other nodes.
 *  Entries of steps that are gone are dropped. Nothing else changes; an
 *  action already laid out comes back as is. */
export function ensureLayout(a: VoiceAction): VoiceAction {
  const old = a.layout ?? {};
  const layout: Record<string, unknown> = {};
  const placed: Point[] = Object.values(FIXED);
  const missing: ActionStep[] = [];
  for (const s of a.steps) {
    const p = layoutPoint(old[s.id]);
    if (p) {
      placed.push(p);
      layout[s.id] = old[s.id];
    } else missing.push(s);
  }
  if (!missing.length && Object.keys(old).length === Object.keys(layout).length) return a;
  const d = depths(a);
  for (const s of missing) {
    const p = { x: (2 + (d.get(s.id) ?? 0)) * COL_W, y: 0 };
    while (placed.some((q) => overlaps(p, q))) p.y += ROW_H;
    placed.push(p);
    layout[s.id] = p;
  }
  return { ...a, layout };
}

/** `a` with step `step` at `p`, or null when it is there already. */
export function moveTo(a: VoiceAction, step: string, p: Point): VoiceAction | null {
  const laid = ensureLayout(a);
  const at = layoutPoint(laid.layout?.[step]);
  if (at && at.x === p.x && at.y === p.y) return null;
  return { ...laid, layout: { ...laid.layout, [step]: { x: p.x, y: p.y } } };
}

/** Saves of moved steps, one at a time: each reads `get()` when its turn
 *  comes, so a second quick move builds on what the first saved. Resolves
 *  to whether anything moved (an unmoved step saves nothing). */
export function layoutSaver(
  get: () => VoiceAction[],
  put: (items: VoiceAction[]) => Promise<unknown>,
): (id: string, step: string, p: Point) => Promise<boolean> {
  const turns = new Serial();
  return (id, step, p) =>
    turns.run(async () => {
      let moved = false;
      const items = get().map((x) => {
        const m = x.id === id ? moveTo(x, step, p) : null;
        moved ||= !!m;
        return m ?? x;
      });
      if (moved) await put(items);
      return moved;
    });
}

/** A graph node's role and label: the fixed nodes are pictures, a step
 *  is a button that can be moved. */
export function nodeAria(id: string, label: string): Record<string, string> {
  return id === TRIGGER_NODE || id === STT_NODE
    ? { role: "img", "aria-label": label }
    : { role: "button", "aria-roledescription": "plugin step", "aria-label": label };
}

/** What a step does, in a few words (an unknown kind says so). */
export function stepLabel(s: ActionStep): string {
  if (s.kind === "interpret") return `AI reads ${(s.fields ?? []).map((f) => f.name).join(", ") || "fields"}`;
  if (s.kind === "paste" || s.kind === "webhook" || s.kind === "script") {
    return sinkLabel({ kind: s.kind, url: s.url ?? "", path: s.path });
  }
  return `Step “${s.kind}” (newer app)`;
}

/** The trigger node's text. */
export function triggerLabel(a: VoiceAction): string {
  if (a.trigger.kind !== "hold") return `Trigger “${a.trigger.kind}” (newer app)`;
  return a.trigger.chord?.trim() ? `Hold ${a.trigger.chord.trim()}` : "Hold (no shortcut yet)";
}

/** The graph's edges [from, to], fixed nodes included; an edge to a step
 *  that doesn't exist is left out. */
export function graphEdges(a: VoiceAction): [string, string][] {
  const ids = new Set(a.steps.map((s) => s.id));
  return [
    [TRIGGER_NODE, STT_NODE],
    ...a.entry.filter((id) => ids.has(id)).map((id): [string, string] => [STT_NODE, id]),
    ...a.steps.flatMap((s) => (s.next ?? []).filter((id) => ids.has(id)).map((id): [string, string] => [s.id, id])),
  ];
}

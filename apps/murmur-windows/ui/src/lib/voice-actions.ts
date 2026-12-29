// Plugins (the Plugins page; code keeps the old voice-action names): the stored model
// (`murmur_core::actions`, src/voice_actions.rs), the graph editor's pure
// commands (add, connect, disconnect, remove, edit a step) and the graph
// view's layout. Pure, so tests/voice-actions.test.mjs and
// tests/plugins-graph.test.mjs can run it.
//
// The stored model is a graph: steps with ids and `next` edges, `entry` =
// the trigger's edges. The editor edits any shape core's `validate`
// accepts; its commands refuse what validate would: a second output
// (D133), a second AI step (D127), a loop, or an edge out of the output.

import { PLUGIN_ICONS } from "./plugin-icons.js";

/** One step (`murmur_core::actions::Step`); unknown keys are kept. */
export interface ActionStep {
  id: string;
  kind: string;
  url?: string;
  /** Webhook only: a JSON template for what it sends (D210); none = everything. */
  body?: string;
  /** Webhook only: the header its key goes in (D256); the key is never here. */
  key_header?: string;
  path?: string;
  /** AI step only. */
  prompt?: string;
  fields?: Field[];
  next?: string[];
  [k: string]: unknown;
}

/** One field an AI step reads (`murmur_core::actions::Field`); unknown keys are kept. */
export interface Field {
  name: string;
  /** What the value looks like (`YYYY-MM-DD or null`). */
  hint?: string;
  /** D211: the phone looks the name up in its contacts; not shown here. */
  contact?: boolean;
  [k: string]: unknown;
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
  /** D170: one line telling the Auto plugin shortcut what this plugin is for. */
  use_when?: string;
  /** D187's "Runs on" an older build saved; kept, no longer read (D190). */
  runs_on?: string;
  /** D191: a plugin icon id (lib/plugin-icons.ts); none = the output's icon. */
  icon?: string;
  /** `hold` + `chord`, `MEETING_END` alone, or a newer build's trigger
   *  (kept, never run here). */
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

/** D217: the trigger that starts a plugin by itself once a meeting's summary
 *  is ready. Stored with no other key: core reads one as a newer build's. */
export const MEETING_END = "meeting_end";

/** `a` starts when a meeting ends. */
export const afterMeeting = (a: Pick<VoiceAction, "trigger">): boolean =>
  a.trigger.kind === MEETING_END && Object.keys(a.trigger).length === 1;

/** Text, or left out. */
const isText = (v: unknown): boolean => v === undefined || typeof v === "string";

/** `a` starts with a held shortcut, or only through Auto. */
export const held = (a: VoiceAction): boolean => a.trigger.kind === "hold" && isText(a.trigger.chord);

const newerTrigger = (a: VoiceAction): boolean => !held(a) && !afterMeeting(a);

/** Each kind's own entries that core takes only as text. */
const TEXTS: Partial<Record<string, string[]>> = { webhook: ["url", "body", "key_header"], script: ["path"], interpret: ["prompt"] };

/** Core can't read step `s` (`StepKind::Unknown`), so its plugin never runs
 *  here: a newer app's kind, or a known one with entries of another shape. */
export function newerStep(s: ActionStep): boolean {
  if (s.kind !== "interpret" && !isSinkKind(s.kind)) return true;
  if (TEXTS[s.kind]?.some((k) => !isText(s[k]))) return true;
  const { fields = [] }: { fields?: unknown } = s;
  return s.kind === "interpret" && !(Array.isArray(fields) && fields.every((f) => typeof f?.name === "string" && isText(f.hint) && ["undefined", "boolean"].includes(typeof f.contact)));
}

/** What the steps work on: the fixed node after the trigger. */
export const sourceName = (a: VoiceAction): string => (afterMeeting(a) ? "Meeting summary" : "Speech to text");

/** One plugin's run after a meeting (`meetings::plugins::PluginRun`);
 *  `at_ms` 0 = it waits for the summary. */
export interface PluginRun {
  id: string;
  at_ms: number;
  ok: boolean;
  text: string;
}

/** Each plugin's newest run, from the meetings list (`meeting_list`). */
export function lastRuns(meetings: { plugins?: PluginRun[] }[]): Map<string, PluginRun> {
  const out = new Map<string, PluginRun>();
  for (const r of meetings.flatMap((m) => m.plugins ?? [])) {
    if (r.at_ms > (out.get(r.id)?.at_ms ?? 0)) out.set(r.id, r);
  }
  return out;
}

/** Most actions (`murmur_core::actions::MAX_ACTIONS`; the backend checks again). */
export const MAX_ACTIONS = 20;
export const MAX_NAME = 40;
/** `murmur_core::actions::MAX_USE_WHEN_CHARS`. */
export const MAX_USE_WHEN = 200;

export type SinkKind = "paste" | "webhook" | "script" | "popup";

export interface Sink {
  kind: SinkKind;
  /** Webhook only. */
  url: string;
  /** Script only: the full path of the file it runs. */
  path?: string;
}

/** A template's pre-fill (lib/voice-action-templates.ts), made into
 *  an action by `fromLinear`. */
export interface Linear {
  name: string;
  enabled: boolean;
  chord: string;
  /** Step 2: read fields with AI first (null = off). */
  ai: AiStep | null;
  primary: Sink;
}

/** The fields box's text: one field per line, `name: hint`. */
export function fieldsText(fields: Field[]): string {
  return fields.map((f) => (f.hint?.trim() ? `${f.name}: ${f.hint.trim()}` : f.name)).join("\n");
}

/** `f` as saved: name and hint trimmed, no empty hint; its other keys stay. */
function tidyField({ name, hint, ...rest }: Field): Field {
  const h = hint?.trim();
  return { name: name.trim(), ...(h ? { hint: h } : {}), ...rest };
}

/** The fields typed in the box (one per line, `name: hint`; a hint may hold `;`).
 *  A field gets the keys the box doesn't show from the one of `old` with its
 *  name; a renamed field is a new one, so it never gets another's. */
export function parseFields(text: string, old: Field[] = []): Field[] {
  return text
    .split(/\r?\n/)
    .map((line) => {
      const at = line.indexOf(":");
      const name = (at < 0 ? line : line.slice(0, at)).trim();
      const hint = at < 0 ? "" : line.slice(at + 1).trim();
      return tidyField({ ...old.find((f) => f.name.trim() === name), name, hint });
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
  return { ...rest, id, kind: s.kind === "popup" ? "popup" : "paste", next: [] };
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
      fields: l.ai.fields.map(tidyField),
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
  if (s.kind === "popup") return POPUP_LABEL;
  if (s.kind === "script") return s.path?.trim() ? `Script ${fileName(s.path)}` : "Script (no file yet)";
  return s.url.trim() ? `Webhook ${redactUrl(s.url)}` : "Webhook (no URL yet)";
}

/** D139: the pop-up output (D135) shows in Command Mode's answer bubble;
 *  its own window is shelved. Mirrors `POPUP_WINDOW_ENABLED` in
 *  src/voice_actions.rs (`popup_window_switch_matches_the_ui`). */
export const POPUP_WINDOW_ENABLED = false;

/** Where the pop-up output shows, in a few words (D198: "a card", as on Android). */
export const POPUP_WHERE = "a card";

/** The pop-up output, as the menu, the graph and the inspector name it. */
export const POPUP_LABEL = `Show in ${POPUP_WHERE}`;

const SINK_KINDS: string[] = ["paste", "webhook", "script", "popup"];

/** A paste, webhook, script or pop-up step: the plugin's output, always last. */
export function isSinkKind(kind: string): kind is SinkKind {
  return SINK_KINDS.includes(kind);
}

function sinkOf(s: ActionStep): Sink {
  return { kind: s.kind as SinkKind, url: s.url ?? "", path: s.path };
}

const OUTPUT: Record<SinkKind, string> = { paste: "Paste", webhook: "Webhook", script: "Script", popup: "Card" };

/** What a sink does, as the plugin card's line under the name says it. */
const DOES: Record<SinkKind, string> = {
  paste: "pastes where you are",
  webhook: "sends to a webhook",
  script: "runs a script",
  popup: `shows in ${POPUP_WHERE}`,
};

/** A plugin card's icon kind. */
export type PluginIcon = SinkKind | "ai" | "flow";

/** The card colours, from the app palette (theme.css). */
export const PLUGIN_ACCENTS = ["fathom", "dawn", "glow"] as const;

/** A plugin's card colour: a stable hash of its id, so it keeps its colour
 *  and a new plugin gets one without asking. */
export function pluginAccent(id: string): (typeof PLUGIN_ACCENTS)[number] {
  let h = 0;
  for (const c of id) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return PLUGIN_ACCENTS[h % PLUGIN_ACCENTS.length];
}

/** D165: the phone's Tasker output. The PC keeps it as saved and labels
 *  it, but never runs or offers it. */
export const TASKER_LABEL = "Send to Tasker (phone only)";

/** D169: the phone-app outputs, which open the phone's own app pre-filled. */
const SYSTEM_LABELS: Record<string, string> = {
  calendar: "Calendar event",
  timer: "Timer",
  alarm: "Alarm",
  contact: "Contact",
  email: "Email draft",
  sms: "Text message draft",
};

/** A phone-only output's label (Tasker, D165; a phone app, D169), or null. */
function phoneLabel(s: ActionStep): string | null {
  if (s.kind === "tasker") return TASKER_LABEL;
  if (s.kind !== "system") return null;
  return `${SYSTEM_LABELS[String(s.action)] ?? "Phone app"} (phone only)`;
}

function phoneOnly(a: VoiceAction): string | null {
  for (const s of a.steps) {
    const l = phoneLabel(s);
    if (l) return l;
  }
  return null;
}

/** The plugin's outputs in step order, each kind once. */
function sinkKinds(a: VoiceAction): SinkKind[] {
  return [...new Set(a.steps.map((s) => s.kind).filter(isSinkKind))];
}

/** A plugin card's icon, from what the plugin does (never its name): the
 *  first output that isn't paste, else the AI step, else paste, else a
 *  generic flow. */
export function pluginIcon(a: VoiceAction): PluginIcon {
  const kinds = sinkKinds(a);
  const other = kinds.find((k) => k !== "paste");
  if (other) return other;
  if (a.steps.some((s) => s.kind === "interpret")) return "ai";
  return kinds[0] ?? "flow";
}

/** The card's line under the name: what the plugin does, every output
 *  ("Ask AI, then pastes where you are and sends to a webhook"). */
export function pluginDoes(a: VoiceAction): string {
  const does = sinkKinds(a).map((k) => DOES[k]);
  if (!does.length) return phoneOnly(a) ?? "No output yet";
  const list = does.length > 1 ? `${does.slice(0, -1).join(", ")} and ${does[does.length - 1]}` : does[0];
  const line = a.steps.some((s) => s.kind === "interpret") ? `Ask AI, then ${list}` : list;
  return line[0].toUpperCase() + line.slice(1);
}

/** A saved plugin's chip on the Plugins page: its name, shortcut, on/off,
 *  output type, what keeps it from running (`needs`, "" when nothing but
 *  its switch does) and the label a screen reader reads for its button. */
/** A chord's keys: "Ctrl+Alt++" is Ctrl, Alt and the + key itself. */
export function chordKeys(chord: string): string[] {
  return chord
    .split(/\+(?=.)/)
    .map((k) => k.trim())
    .filter(Boolean);
}

export function pluginChip(a: VoiceAction): {
  name: string;
  chord: string;
  on: boolean;
  output: string;
  needs: string;
  label: string;
} {
  const kinds = sinkKinds(a);
  const output = kinds.length ? kinds.map((k) => OUTPUT[k]).join(" and ") : (phoneOnly(a) ?? "No output yet");
  const chord = held(a) ? (a.trigger.chord ?? "").trim() : "";
  const shortcut = held(a) ? chord || "no shortcut" : triggerLabel(a);
  const st = actionStatus({ ...a, enabled: true });
  const needs = st.ready ? "" : st.text;
  const label = `Edit ${a.name}: ${shortcut}, output ${output}${needs ? `. ${needs}` : ""}`;
  return { name: a.name, chord, on: a.enabled, output, needs, label };
}

const cap = (t: string): string => t.charAt(0).toUpperCase() + t.slice(1);

/** The line under the editor: what is missing, or what happens. */
export function actionStatus(a: VoiceAction): { ready: boolean; text: string } {
  if (newerTrigger(a)) return { ready: false, text: "Its trigger needs a newer version of the app." };
  const phone = phoneOnly(a);
  if (phone) {
    const does = phone === TASKER_LABEL ? "Sends to Tasker" : "Opens an app";
    return { ready: false, text: `${does} on the phone: it never runs on this PC.` };
  }
  const out = a.steps.find((x) => isSinkKind(x.kind));
  if (!out) return { ready: false, text: "Off until you add an output: + Add step." };
  if (a.steps.some(newerStep)) return { ready: false, text: "A step needs a newer version of the app." };
  const s = sinkOf(out);
  const meeting = afterMeeting(a);
  // Nobody is at the keyboard for these.
  if (meeting && (s.kind === "paste" || s.kind === "popup")) return { ready: false, text: "Off until the output is a webhook or a script." };
  if (s.kind === "webhook" && s.url.trim() && !looksLikeUrl(s.url)) return { ready: false, text: "The URL must start with https:// or http://." };
  if (s.kind === "webhook" && !s.url.trim()) return { ready: false, text: "Off until you set a URL." };
  if (s.kind === "script" && !s.path?.trim()) return { ready: false, text: "Off until you choose a script." };
  const ai = a.steps.find((x) => x.kind === "interpret");
  if (ai && !(ai.fields ?? []).length) return { ready: false, text: "Off until you list the fields for the AI step." };
  const names = (ai?.fields ?? []).map((f) => f.name);
  if (new Set(names).size < names.length) return { ready: false, text: "Two fields share a name." };
  const k = (a.trigger.chord ?? "").trim();
  if (!a.enabled) return { ready: false, text: "Switched off." };
  if (meeting) return { ready: true, text: `On: starts once after each meeting. ${meetingDoes(a)}.` };
  // D170: on without a shortcut of its own: the Auto plugin shortcut runs it.
  // D190: with text selected, a tap (or a hold) runs it on that text.
  const on = k ? `On: hold ${k} and speak, or select text and tap it.` : "On, with no shortcut: the Auto plugin shortcut picks it.";
  if (s.kind === "popup") {
    const what = ai ? "Ask AI; its fields are" : "The text is";
    return { ready: true, text: `${on} ${what} shown in ${POPUP_WHERE}, not typed or sent.` };
  }
  const where =
    s.kind === "paste"
      ? "pasted where you are"
      : s.kind === "script"
        ? `given to ${fileName(s.path ?? "")}`
        : `sent to ${redactUrl(s.url)}`;
  const pasted = s.kind === "paste";
  const not = pasted ? "" : " and not pasted";
  return {
    ready: true,
    text: `${on} ${ai ? `Ask AI, then ${pasted ? "what it wrote" : "the text"} is` : "The text is"} ${where}${not}.`,
  };
}

/** What `a` gives of a meeting, and to what (D217), on or off; "" = it doesn't
 *  start after one, or can't. */
export function meetingDoes(a: VoiceAction): string {
  const out = a.steps.find((x) => isSinkKind(x.kind));
  if (!afterMeeting(a) || !out) return "";
  const s = sinkOf(out);
  if (s.kind !== "webhook" && s.kind !== "script") return "";
  const what =
    s.kind === "script"
      ? `gives everything but its Context, the transcript too, to ${fileName(s.path ?? "") || "a script"}`
      : `sends ${meetingSends(a, out)} to ${redactUrl(s.url) || "a webhook"}`;
  return a.steps.some((x) => x.kind === "interpret") ? `Asks AI, then ${what}` : cap(what);
}

/** `s` without the white space at its ends, as core trims: unlike
 *  JavaScript's `trim`, U+0085 is white space and U+FEFF isn't. */
function coreTrim(s: string): string {
  const space = /[^\S\ufeff]|\x85/;
  let [i, j] = [0, s.length];
  while (i < j && space.test(s[i])) i++;
  while (i < j && space.test(s[j - 1])) j--;
  return s.slice(i, j);
}

/** What a webhook's Body can name (`murmur_core::actions::placeholder`). */
const BODY_VALUES: Record<string, string> = {
  "fields.meeting.title": "title",
  "fields.meeting.start": "start time",
  "fields.meeting.summary": "summary",
  text: "summary",
  raw: "summary",
  "fields.meeting.action_items": "action items",
  "fields.meeting.transcript": "transcript",
  app: "app",
  time: "send time",
  id: "send ID",
  timezone: "time zone",
  source: "platform",
};

/** What webhook step `s` of `a` sends after a meeting (D217): what its Body
 *  names, or without one everything but the transcript and app (`Runner::run`). */
export function meetingSends(a: VoiceAction, s: ActionStep): string {
  const ai = (a.steps.find((x) => x.kind === "interpret")?.fields ?? []).map((f) => `fields.${coreTrim(f.name)}`);
  const body = coreTrim(s.body ?? "");
  // Each `{{` up to the next `}}`; a regex for it takes minutes on a file's 1 MB of `{{`.
  const open = body.split("}}").slice(0, -1).filter((t) => t.includes("{{"));
  const named = open.map((t) => coreTrim(t.slice(t.indexOf("{{") + 2)));
  const parts = body
    ? named.map((n) => (ai.includes(n) ? "AI fields" : BODY_VALUES[n])).filter(Boolean)
    : ["title", "start time", "summary", "action items", ...(ai.length ? ["AI fields"] : []), "send time"];
  const said = [...new Set(parts)];
  if (!said.length) return "only the Body's own text";
  const last = said.pop();
  return `the ${said.length ? `${said.join(", ")} and ${last}` : last}`;
}

// ------------------------------------------------------------ graph view
// The Plugins page draws each action as a graph (pages/plugins.ts). Two
// fixed nodes come first and are never stored: the trigger and Speech to
// text, under it. Each step's position is `layout[step id]` = integer
// {x, y}, the node's top-left corner in pixels. Cards are NODE_W wide and as
// tall as their content; the layout plans with cardHeight, an estimate per
// kind, and NODE_H before a card is on screen.

export const NODE_W = 200;
export const NODE_H = 120;
export const COL_W = 222;
/** Speech to text's top, under the trigger. */
export const STT_Y = 180;
/** Room between two cards stacked in a column. */
export const GAP = 24;
/** The fixed nodes' ids; `@` never starts a step id (`va_`, `send`, …). */
export const TRIGGER_NODE = "@trigger";
export const STT_NODE = "@stt";

export interface Point {
  x: number;
  y: number;
}

export const FIXED: Record<string, Point> = { [TRIGGER_NODE]: { x: 0, y: 0 }, [STT_NODE]: { x: 0, y: STT_Y } };

const CARD_H: Record<string, number> = { [TRIGGER_NODE]: 100, [STT_NODE]: 96, interpret: 122, webhook: 140, script: 196, paste: 80, popup: 104 };
/** A card's height as drawn (pages/plugins.ts), about: by node id for the
 *  fixed nodes, else by step kind; a script with a long path is the
 *  tallest. Only the layout uses it; edges use the measured height. */
export function cardHeight(idOrKind: string): number {
  return CARD_H[idOrKind] ?? 80;
}

/** The middle of the first column (trigger over Speech to text): the steps'
 *  columns are centred on it. */
const MID_Y = (STT_Y + cardHeight(STT_NODE)) / 2;

/** The scale (at most 1) that fits a graph `width` px wide into a box
 *  `room` px wide; 1 while the box isn't laid out yet. */
export function fitScale(width: number, room: number): number {
  return room > 0 && width > 0 ? Math.min(1, room / width) : 1;
}

/** Where a node dragged from `from` lands after the pointer moved (dx, dy)
 *  screen px over a graph drawn at `scale`: integer, never negative. */
export function dragTo(from: Point, dx: number, dy: number, scale: number): Point {
  return { x: Math.max(0, Math.round(from.x + dx / scale)), y: Math.max(0, Math.round(from.y + dy / scale)) };
}

/** The edge from a node at `p` (`hp` tall) to one at `q` (`hq` tall): a
 *  cubic bezier from the middle of `p`'s right side to the middle of `q`'s
 *  left side; `down` (trigger → Speech to text): from the middle of `p`'s
 *  bottom to the middle of `q`'s top. */
export function edgePath(p: Point, hp: number, q: Point, hq: number, down = false): string {
  if (down) {
    const [x1, y1, x2, y2] = [p.x + NODE_W / 2, p.y + hp, q.x + NODE_W / 2, q.y];
    const c = Math.max(30, Math.abs(y2 - y1) / 2);
    return `M${x1} ${y1} C${x1} ${y1 + c} ${x2} ${y2 - c} ${x2} ${y2}`;
  }
  const [x1, y1, x2, y2] = [p.x + NODE_W, p.y + hp / 2, q.x, q.y + hq / 2];
  // A backward edge (target left of the source) loops out at least 40px; a
  // forward one never overshoots the gap, which would kink it.
  const c = Math.max(Math.abs(x2 - x1) / 2, x2 > x1 ? 0 : 40);
  return `M${x1} ${y1} C${x1 + c} ${y1} ${x2 - c} ${y2} ${x2} ${y2}`;
}

/** What runs a script step's file (action_script.rs), or "" for a program. */
export function scriptRunner(path: string): string {
  const ext = path.trim().toLowerCase().split(".").pop();
  return ext === "py" ? "Python" : ext === "ps1" ? "PowerShell" : ext === "js" ? "Node.js" : "";
}

/** `a`'s stored layout is exactly what the automatic layout before the node
 *  graph gave it (a row of 184x56 nodes after the trigger and Speech to
 *  text, steps 232 apart by column, a clash moved 80 down): never moved by
 *  hand, so it gets the current layout. */
export function oldAutoLayout(a: VoiceAction): boolean {
  const d = depths(a);
  const placed: Point[] = [
    { x: 0, y: 0 },
    { x: 232, y: 0 },
  ];
  return a.steps.every((s) => {
    const p = { x: (2 + (d.get(s.id) ?? 0)) * 232, y: 0 };
    while (placed.some((q) => Math.abs(p.x - q.x) < 184 && Math.abs(p.y - q.y) < 56)) p.y += 80;
    placed.push(p);
    const at = layoutPoint(a.layout?.[s.id]);
    return !!at && at.x === p.x && at.y === p.y;
  });
}

/** `json` holds `v`, whatever the order of the keys: a settings reload gives
 *  them in another order than the editor does. */
export function sameJson(json: string, v: unknown): boolean {
  const sorted = (x: unknown): string =>
    JSON.stringify(x, (_, o) => (o && typeof o === "object" && !Array.isArray(o) ? Object.fromEntries(Object.entries(o).sort(([a], [b]) => (a < b ? -1 : 1))) : o));
  return sorted(JSON.parse(json)) === sorted(v);
}

/** Why Save must not store the editor's plugin `id` (null = a new one):
 *  the saved one is gone, or no longer what the editor opened (`openedAs`,
 *  its JSON then). Null when saving is safe. */
export function staleEdit(openedAs: string | null, items: VoiceAction[], id: string | null): string | null {
  if (!id) return null;
  const now = items.find((x) => x.id === id);
  if (!now) return "This plugin was deleted while you were editing it.";
  return openedAs && sameJson(openedAs, now) ? null : "This plugin changed since you opened it: go back and open it again.";
}

/** A stored position, or null when it isn't integer {x, y}. */
export function layoutPoint(v: unknown): Point | null {
  const p = v as Partial<Point> | null;
  return p && typeof p === "object" && Number.isInteger(p.x) && Number.isInteger(p.y) ? { x: p.x!, y: p.y! } : null;
}

/** Two cards at `a` (`ha` tall) and `b` (`hb` tall) would cover each other. */
export function overlaps(a: Point, b: Point, ha = NODE_H, hb = NODE_H): boolean {
  return Math.abs(a.x - b.x) < NODE_W && a.y < b.y + hb && b.y < a.y + ha;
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
 *  (or a broken one, or all of them when they are the old automatic layout):
 *  in its column, centred on the first column, in the first row free of
 *  other nodes. Entries of steps that are gone are dropped. Nothing else
 *  changes; an action already laid out comes back as is. */
export function ensureLayout(a: VoiceAction): VoiceAction {
  const old = a.layout && !oldAutoLayout(a) ? a.layout : {};
  const layout: Record<string, unknown> = {};
  const placed: (Point & { h: number })[] = Object.entries(FIXED).map(([id, p]) => ({ ...p, h: cardHeight(id) }));
  const missing: ActionStep[] = [];
  for (const s of a.steps) {
    const p = layoutPoint(old[s.id]);
    if (p) {
      placed.push({ ...p, h: cardHeight(s.kind) });
      layout[s.id] = old[s.id];
    } else missing.push(s);
  }
  if (!missing.length && Object.keys(old).length === Object.keys(layout).length) return a;
  const d = depths(a);
  const col = (s: ActionStep): number => d.get(s.id) ?? 0;
  for (const s of missing) {
    // The column's new steps stacked GAP apart, the stack centred on MID_Y;
    // below any card already in the way.
    const same = missing.filter((x) => col(x) === col(s));
    const stack = same.reduce((t, x) => t + cardHeight(x.kind), 0) + GAP * (same.length - 1);
    const above = same.slice(0, same.indexOf(s)).reduce((t, x) => t + cardHeight(x.kind) + GAP, 0);
    const h = cardHeight(s.kind);
    const p = { x: (1 + col(s)) * COL_W, y: Math.max(0, Math.round(MID_Y - stack / 2 + above)) };
    for (let q = placed.find((q) => overlaps(p, q, h, q.h)); q; q = placed.find((q) => overlaps(p, q, h, q.h))) p.y = q.y + q.h + GAP;
    placed.push({ ...p, h });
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

/** A graph node's role and label in the editor: every node is a toggle
 *  button that selects it; a step can also be moved. */
export function nodeAria(id: string, label: string, selected: boolean): Record<string, string> {
  const fixed = id === TRIGGER_NODE || id === STT_NODE;
  return {
    role: "button",
    ...(fixed ? {} : { "aria-roledescription": "plugin step" }),
    "aria-label": label,
    "aria-pressed": String(selected),
  };
}

/** What a step does, in a few words (an unknown kind says so). */
export function stepLabel(s: ActionStep): string {
  if (s.kind === "interpret" && !newerStep(s)) return "Ask AI";
  if (isSinkKind(s.kind) && !newerStep(s)) {
    return sinkLabel({ kind: s.kind, url: s.url ?? "", path: s.path });
  }
  const phone = phoneLabel(s);
  if (phone) return phone;
  return `Step “${s.kind}” (newer app)`;
}

/** The trigger node's text. */
export function triggerLabel(a: VoiceAction): string {
  if (afterMeeting(a)) return "When a meeting ends";
  if (newerTrigger(a)) return `Trigger “${a.trigger.kind}” (newer app)`;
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

// ------------------------------------------------------------ graph editor
// The editor's commands. Each returns the edited action, or the short
// reason it refuses (a string), and never changes its input. `from` may be
// STT_NODE, whose edges are `entry`.

/** A step kind "+ Add step" offers. */
export type NewStep = "interpret" | SinkKind;

/** An action with no steps yet ("New plugin"). */
export function blankAction(id: string): VoiceAction {
  return { id, name: "", enabled: true, trigger: { kind: "hold", chord: "" }, entry: [], steps: [] };
}

/** `want`, or `want_2`, `want_3` … when a step has it. */
function freeStepId(a: VoiceAction, want: string): string {
  let id = want;
  for (let k = 2; a.steps.some((s) => s.id === id); k++) id = `${want}_${k}`;
  return id;
}

/** `a` with a new `kind` step (last in `steps`), wired in: an AI step goes
 *  first (speech to text → AI → what speech to text fed before), the
 *  output after the first step that leads nowhere yet, or straight after
 *  speech to text when nothing does. */
export function addStep(a: VoiceAction, kind: NewStep): VoiceAction | string {
  if (kind === "interpret" && a.steps.some((s) => s.kind === "interpret")) return "A plugin has at most one AI step.";
  if (isSinkKind(kind) && a.steps.some((s) => isSinkKind(s.kind))) {
    return "A plugin sends to one place: change or delete its output instead.";
  }
  const id = freeStepId(a, kind === "interpret" ? "ai" : "send");
  if (kind === "interpret") {
    const ai: ActionStep = { id, kind, prompt: "", fields: [], next: [...a.entry] };
    return ensureLayout({ ...a, entry: [id], steps: [...a.steps, ai] });
  }
  const out: ActionStep = { id, kind, ...(kind === "webhook" ? { url: "" } : kind === "script" ? { path: "" } : {}), next: [] };
  const tail = a.steps.find((s) => !(s.next ?? []).length);
  const steps = a.steps.map((s) => (s === tail ? { ...s, next: [id] } : s));
  return ensureLayout({ ...a, entry: tail ? a.entry : [...a.entry, id], steps: [...steps, out] });
}

/** Step `to` can be reached from step `from` along `next` edges. */
function reaches(a: VoiceAction, from: string, to: string): boolean {
  const seen = new Set<string>();
  const todo = [from];
  while (todo.length) {
    const id = todo.pop()!;
    if (id === to) return true;
    if (seen.has(id)) continue;
    seen.add(id);
    todo.push(...(a.steps.find((s) => s.id === id)?.next ?? []));
  }
  return false;
}

/** `a` with an edge `from` → `to` (as is when it has one). */
export function connect(a: VoiceAction, from: string, to: string): VoiceAction | string {
  const src = a.steps.find((s) => s.id === from);
  if ((from !== STT_NODE && !src) || !a.steps.some((s) => s.id === to)) return "That step is gone.";
  if (src && isSinkKind(src.kind)) return "The output is the last step: nothing comes after it.";
  if (from === to || reaches(a, to, from)) return "That would make a loop.";
  if (!src) return a.entry.includes(to) ? a : { ...a, entry: [...a.entry, to] };
  if ((src.next ?? []).includes(to)) return a;
  return { ...a, steps: a.steps.map((s) => (s === src ? { ...s, next: [...(s.next ?? []), to] } : s)) };
}

/** `a` without the edge `from` → `to`. */
export function disconnect(a: VoiceAction, from: string, to: string): VoiceAction {
  if (from === STT_NODE) return { ...a, entry: a.entry.filter((id) => id !== to) };
  return { ...a, steps: a.steps.map((s) => (s.id === from ? { ...s, next: (s.next ?? []).filter((id) => id !== to) } : s)) };
}

/** `a` without step `id`; what led to it now leads where it led (so
 *  removing the AI step of trigger → AI → webhook leaves trigger → webhook). */
export function removeStep(a: VoiceAction, id: string): VoiceAction {
  const gone = a.steps.find((s) => s.id === id);
  if (!gone) return a;
  const bypass = (ids: string[]): string[] =>
    ids.includes(id) ? [...new Set(ids.flatMap((x) => (x === id ? (gone.next ?? []) : [x])))] : ids;
  const out: VoiceAction = {
    ...a,
    entry: bypass(a.entry),
    steps: a.steps.filter((s) => s !== gone).map((s) => (s.next?.includes(id) ? { ...s, next: bypass(s.next) } : s)),
  };
  if (a.layout) {
    out.layout = { ...a.layout };
    delete out.layout[id];
  }
  return out;
}

/** `a` with step `id`'s fields set from `patch`. An output that changes
 *  kind (paste / webhook / script) drops the old kind's URL, body, header or path. */
export function editStep(a: VoiceAction, id: string, patch: Partial<ActionStep>): VoiceAction {
  return {
    ...a,
    steps: a.steps.map((s) => {
      if (s.id !== id) return s;
      const base: ActionStep = { ...s };
      if (patch.kind && patch.kind !== s.kind) {
        delete base.url;
        delete base.body;
        delete base.key_header;
        delete base.path;
        delete base.env;
      }
      return { ...base, ...patch, id };
    }),
  };
}

/** Limits of an AI step (`murmur_core::actions`: MAX_PROMPT_CHARS,
 *  MAX_FIELDS, MAX_FIELD_NAME_CHARS). */
export const MAX_PROMPT = 2000;
export const MAX_FIELDS = 20;
export const MAX_FIELD_NAME = 100;

const chars = (s: string): number => [...s].length;

/** What Save stores (D139, D170): a plugin switched on that can't run yet
 *  (no URL, script or fields; a missing shortcut is fine since D170) is saved switched off, with a short
 *  note why, instead of being refused. */
export function forSave(a: VoiceAction): { action: VoiceAction; note: string } {
  const st = actionStatus({ ...a, enabled: true });
  // A newer app's trigger or step: never run here, kept as the user set it.
  const newer = newerTrigger(a) || a.steps.some(newerStep);
  if (!a.enabled || st.ready || newer) return { action: a, note: "" };
  return { action: { ...a, enabled: false }, note: st.text };
}

/** Why core's `Action::check` would refuse `a` (as `tidyAction` saves it),
 *  in a few words; null when it would save. Mirrors every rule there, in
 *  its order, but a webhook body's JSON and header name, which the backend refuses on Save.
 *  (Unique plugin ids, the one list-wide rule, is the page's: `newActionId`.) The editor lets a draft break these mid-way and keeps
 *  Save off until this is null. `checkName` false skips an empty name: a
 *  new plugin says so only on Save, or when its name field is left empty. */
export function draftProblem(a: VoiceAction, checkName = true): string | null {
  const name = a.name.trim();
  if (!a.id.trim()) return "The plugin has no id.";
  if (!name && checkName) return "Give the plugin a name.";
  if (chars(name) > MAX_NAME) return `The name is longer than ${MAX_NAME} characters.`;
  const ids = a.steps.map((s) => s.id);
  if (ids.some((i) => !i.trim())) return "A step has no id.";
  if (new Set(ids).size < ids.length) return "Two steps share an id.";
  if (!a.steps.length) return "Add an output: + Add step.";
  if (!a.entry.length) return `${sourceName(a)} needs a step to go to: select it and tick one under Goes to.`;
  if (![...a.entry, ...a.steps.flatMap((s) => s.next ?? [])].every((id) => ids.includes(id))) return "A step leads to a step that is gone.";
  if (a.steps.some((s) => isSinkKind(s.kind) && (s.next ?? []).length)) return "The output must be the last step.";
  const ai = a.steps.filter((s) => s.kind === "interpret" && !newerStep(s));
  if (ai.length > 1) return "A plugin has at most one AI step.";
  if (ai[0]) {
    const fields = ai[0].fields ?? [];
    const names = fields.map((f) => f.name.trim());
    if (!(ai[0].next ?? []).length) return "The AI step needs somewhere to send its result: add an output.";
    if (chars(ai[0].prompt ?? "") > MAX_PROMPT) return `The AI step's text is longer than ${MAX_PROMPT} characters.`;
    if (fields.length > MAX_FIELDS) return `The AI step reads at most ${MAX_FIELDS} fields.`;
    if (names.some((n) => !n)) return "A field has no name.";
    if (fields.some((f) => chars(f.name.trim()) > MAX_FIELD_NAME || chars((f.hint ?? "").trim()) > MAX_FIELD_NAME)) {
      return `A field's name or hint is longer than ${MAX_FIELD_NAME} characters.`;
    }
    if (new Set(names).size < names.length) return "Two fields share a name.";
  }
  if (a.steps.some((s) => (s.next ?? []).some((n) => reaches(a, n, s.id)))) return "The steps form a loop.";
  if (a.steps.filter((s) => isSinkKind(s.kind)).length > 1) return "A plugin sends to one place: keep one output.";
  return null;
}

/** `a` as saved: the name, shortcut, URL, path, prompt and fields trimmed. */
export function tidyAction(a: VoiceAction): VoiceAction {
  const t = (v: unknown): unknown => (typeof v === "string" ? v.trim() : v);
  return {
    ...a,
    name: a.name.trim(),
    trigger: held(a) ? { ...a.trigger, chord: (a.trigger.chord ?? "").trim() } : a.trigger,
    steps: a.steps.map((s) => {
      if (newerStep(s)) return s;
      const out: ActionStep = { ...s };
      for (const k of ["url", "path", "prompt"]) if (k in out) out[k] = t(out[k]);
      if (s.fields) out.fields = s.fields.map(tidyField);
      return out;
    }),
  };
}

/** The editor's "Goes to" boxes for node `from`: every other step, ticked
 *  when the edge is there, with the reason when it can't be added. */
export function edgeChoices(a: VoiceAction, from: string): { id: string; on: boolean; refused: string }[] {
  const has = from === STT_NODE ? a.entry : (a.steps.find((s) => s.id === from)?.next ?? []);
  return a.steps
    .filter((s) => s.id !== from)
    .map((s) => {
      const on = has.includes(s.id);
      const r = on ? a : connect(a, from, s.id);
      return { id: s.id, on, refused: typeof r === "string" ? r : "" };
    });
}

// ------------------------------------------------------------ plugins file (D155)

/** What an import does with one plugin of the file (`murmur_core::plugins_file::Choice`). */
export type ImportChoice = "add" | "replace" | "keep_both" | "skip";

/** One plugin of a plugins file in the import preview (`plugins_import_preview`). */
export interface ImportRow {
  id: string;
  name: string;
  /** new; same_id = an update of a saved one; same_name = another id, same name. */
  match: "new" | "same_id" | "same_name";
  existing_id: string;
  existing_name: string;
  /** The default, the first of `choices`. */
  choice: ImportChoice;
  choices: ImportChoice[];
  /** Why it arrives off or can't be imported here (only Skip then); "" = as in the file. */
  note: string;
  /** The addresses (no query string), programs and files its steps use. */
  targets: string[];
  /** The plugin itself, for what it does. */
  plugin: VoiceAction;
  /** It has a trigger or step of a newer app: never runs here, as `note` says. */
  newer: boolean;
}

/** The Plugins page's button for the server's plugins (D224), with the
 *  updates of added ones; null = nothing to show. */
export function serverLabel(rows: ImportRow[]): string | null {
  if (!rows.length) return null;
  const n = rows.filter((r) => r.match === "same_id" && r.choice === "replace").length;
  return n ? `From your Murmur server (${n} ${n === 1 ? "update" : "updates"})…` : "From your Murmur server…";
}

export const IMPORT_LABEL: Record<ImportChoice, string> = { add: "Import", replace: "Replace", keep_both: "Keep both", skip: "Skip" };

/** `murmur-plugins-2026-12-07.json` on `d`'s local date (the phone names it the same way). */
export function pluginsFileName(d: Date): string {
  const two = (n: number): string => String(n).padStart(2, "0");
  return `murmur-plugins-${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}.json`;
}

/** The row's second line: how it relates to the saved plugins. */
export function importWhy(r: ImportRow): string {
  if (r.match === "same_id") return `An update of your “${r.existing_name}”`;
  if (r.match === "same_name") return `You have another plugin named “${r.existing_name}”`;
  return "New";
}

/** "2 new, 1 replaced, 1 skipped": what Import does with the current choices. */
export function importCounts(rows: ImportRow[], chosen: Record<string, ImportChoice>): string {
  const c = (r: ImportRow): ImportChoice => chosen[r.id] ?? r.choice;
  const n = (f: (r: ImportRow) => boolean): number => rows.filter(f).length;
  const parts: [number, string][] = [
    [n((r) => c(r) === "add" || c(r) === "keep_both"), "new"],
    [n((r) => c(r) === "replace"), "replaced"],
    [n((r) => c(r) === "skip"), "skipped"],
  ];
  return parts.filter(([k]) => k > 0).map(([k, w]) => `${k} ${w}`).join(", ") || "Nothing to import";
}

/** The plugin's own icon (D191) as path data, or null: none, or an id this
 *  build's list doesn't have (a newer build's), which shows the default. */
export function pluginSymbol(a: Pick<VoiceAction, "icon">): string | null {
  return (a.icon && Object.prototype.hasOwnProperty.call(PLUGIN_ICONS, a.icon) && PLUGIN_ICONS[a.icon]) || null;
}

/** The icon picker's ids for `query`, in list order: each word must start a
 *  word of the id ("cal" finds calendar_month, "do not" do_not_disturb_on). */
export function iconMatches(query: string): string[] {
  const q = query.toLowerCase().split(/[\s_]+/).filter(Boolean);
  return Object.keys(PLUGIN_ICONS).filter((id) => {
    const words = id.split("_");
    return q.every((w) => words.some((x) => x.startsWith(w)));
  });
}

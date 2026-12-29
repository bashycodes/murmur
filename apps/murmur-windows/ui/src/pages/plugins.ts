// Plugins page: the saved plugins as chips, "New plugin" (the template
// picker, settings/plugin-picker.ts) and the editor, which takes the list's
// place (← Plugins goes back). The code keeps the stored `voice_action`
// names: plugins are `prefs.voice_actions` (src/voice_actions.rs), saved
// through prefsStore; the model and the editor's pure commands are
// lib/voice-actions.ts.
//
// The editor draws a plugin as a graph (`graphView`): the trigger and Speech
// to text (fixed, never stored), then the steps and their edges. Steps move
// by drag or arrow keys; the new integer {x, y} goes to `layout`. Save keeps
// the editor open; a plugin switched on that can't run yet is saved off, with
// a note why. "Test" runs the draft, saved or not (`voice_action_test`,
// D139); each step's result is a badge on its node (lib/action-test.ts).

import { pickPath } from "../features/models.js";
import { $, askDialog, el, svg, when } from "../lib/dom.js";
import { ICON, iconSvg, symbolSvg } from "../lib/icons.js";
import {
  mergeSteps,
  nodeBadges,
  pretty,
  resultNode,
  retryInput,
  runResult,
  type Badge,
  type RunSource,
  type StepResult,
} from "../lib/action-test.js";
import { invoke, onEvent } from "../lib/ipc.js";
import { captureChord, RECORDING_TEXT, stopCapture } from "../lib/keycapture.js";
import { prefsStore, type Prefs } from "../lib/prefs-store.js";
import { router, type Page } from "../lib/router.js";
import { Serial } from "../lib/serial.js";
import { sampleFor, setupFor, useWhenHint, type Setup } from "../lib/voice-action-templates.js";
import type { KeyState } from "../lib/types.js";
import type { MeetingMeta } from "./meetings.js";
import { NOTETAKER_ENABLED } from "./notetaker.js";
import { arrowKeys, initPicker, openPicker, PICKER } from "./settings/plugin-picker.js";
import {
  actionStatus,
  afterMeeting,
  chordKeys,
  iconMatches,
  pluginSymbol,
  addStep,
  blankAction,
  connect,
  disconnect,
  draftProblem,
  edgeChoices,
  forSave,
  edgePath,
  fileName,
  IMPORT_LABEL,
  importCounts,
  importWhy,
  type ImportChoice,
  type ImportRow,
  pluginsFileName,
  editStep,
  dragTo,
  ensureLayout,
  FIXED,
  fitScale,
  fieldsText,
  graphEdges,
  held,
  isSinkKind,
  lastRuns,
  layoutPoint,
  MAX_ACTIONS,
  MAX_NAME,
  MAX_USE_WHEN,
  MEETING_END,
  meetingDoes,
  meetingSends,
  newerStep,
  moveTo,
  newActionId,
  nodeAria,
  NODE_H,
  NODE_W,
  parseFields,
  POPUP_LABEL,
  POPUP_WINDOW_ENABLED,
  pluginAccent,
  pluginChip,
  pluginDoes,
  pluginIcon,
  type PluginIcon,
  type PluginRun,
  redactUrl,
  scriptRunner,
  serverLabel,
  removeStep,
  sameJson,
  sourceName,
  staleEdit,
  stepLabel,
  STT_NODE,
  tidyAction,
  TRIGGER_NODE,
  triggerLabel,
  type ActionStep,
  type Field,
  type NewStep,
  type Point,
  type VoiceAction,
  type VoiceActions,
} from "../lib/voice-actions.js";

/** What the pop-up output does (D139: the bubble; D135's window when its
 *  switch is on again). */
const POPUP_HINT = POPUP_WINDOW_ENABLED
  ? "Shows the text in a small window. Nothing is typed or sent."
  : "Shows the text above the bar. Nothing is typed or sent.";

const SINKS = `<option value="paste">Paste where you are</option><option value="webhook">Webhook</option><option value="script">Script or program</option><option value="popup">${POPUP_LABEL}</option>`;

/** D217: what the AI step's Preview reads for a plugin after meetings. */
const MEETING_SAMPLE = "Planning call: the open day is on Sunday. Action items: print the poster.";

const SCRIPT_FILES = [
  { name: "Python script", pattern: "*.py" },
  { name: "Programs and scripts", pattern: "*.exe;*.py;*.ps1;*.js;*.bat;*.cmd" },
  { name: "All files", pattern: "*.*" },
];

const TEMPLATE = `
<div class="lw-page" id="va_home">
<div class="lw-page-head"><h1 class="fl-page-title">Plugins</h1></div>
<p class="lw-intro">Hold a plugin's shortcut and speak, or tap it on selected text.</p>
<div class="fl-card lw-plugin-notice" id="va_notice" role="status" hidden>
  <p class="fl-row-desc" id="va_notice_text"></p>
  <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="va_notice_ok">Got it</button>
</div>
<section class="lw-section">
  <div class="lw-plugin-chips" id="va_list" role="group" aria-label="Your plugins"></div>
  <p class="fl-help lw-group-help"><span id="va_status" role="status"></span></p>
  <div class="lw-plugin-file">
    <button type="button" class="fl-btn fl-btn-primary fl-btn-sm" id="va_new" aria-describedby="va_full">New plugin</button>
    <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="va_server" hidden></button>
    <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="va_import">Import…</button>
    <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="va_export">Export…</button>
  </div>
  <span class="fl-help" id="va_full" hidden>At most ${MAX_ACTIONS} plugins: delete one to add another.</span>
</section>
${PICKER}
</div>

<div class="lw-pge-page" id="va_editor" role="region" aria-labelledby="va_title" hidden>
  <div class="lw-page-head">
    <button type="button" class="fl-btn fl-btn-ghost fl-btn-sm" id="va_back">← Plugins</button>
    <h1 class="fl-page-title" id="va_title">New plugin</h1>
    <span class="lw-pge-saved-slot"><span class="lw-pge-saved" id="va_saved" role="status" aria-live="polite"></span></span>
    <button type="button" class="fl-btn fl-btn-destructive fl-btn-sm" id="va_delete">Delete</button>
    <button type="button" class="fl-btn fl-btn-primary fl-btn-sm" id="va_save">Save</button>
  </div>
  <div class="lw-pge-meta" id="va_meta">
    <label class="lw-tf-field lw-pge-name"><span>Name</span>
      <input class="fl-input" id="va_name" maxlength="${MAX_NAME}" placeholder="Send to my notes" /></label>
    <div class="lw-tf-field lw-pge-icon"><span id="va_icon_label">Icon</span>
      <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="va_icon" aria-labelledby="va_icon_label va_icon" aria-expanded="false" aria-controls="va_icon_picker"></button></div>
    <label class="lw-pge-on"><input type="checkbox" id="va_enabled" /> On</label>
    <span class="lw-tf-hint" id="va_off_note"></span>
    <label class="lw-tf-field lw-pge-use" id="va_use_row"><span>Use when… <span class="lw-tf-hint">(for the Auto plugin shortcut)</span></span>
      <input class="fl-input" id="va_use_when" maxlength="${MAX_USE_WHEN}" />
      <span class="lw-tf-hint lw-pge-use-warn" id="va_use_warn">Fill this in so Auto knows when to pick it.</span></label>
  </div>
  <p class="lw-tf-hint" id="va_line" aria-live="polite"></p>
  <p class="lw-tf-err" id="va_err" role="alert"></p>
  <div class="fl-card lw-icon-picker" id="va_icon_picker" role="group" aria-label="Choose an icon" hidden>
    <input class="fl-input" id="va_icon_search" type="search" placeholder="Search icons" aria-label="Search icons" />
    <div class="lw-icon-grid" id="va_icon_grid"></div>
  </div>
  <div class="lw-pge">
    <div class="lw-pge-canvas">
      <div class="lw-pge-board">
        <div id="va_graph"></div>
        <div class="lw-pge-tools">
          <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="va_add" aria-expanded="false" aria-controls="va_add_menu">+ Add step</button>
          <div class="lw-pge-menu" id="va_add_menu" role="group" aria-label="Add a step" hidden>
            <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" data-kind="interpret">Ask AI</button>
            <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" data-kind="paste">Output: paste</button>
            <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" data-kind="webhook">Output: webhook</button>
            <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" data-kind="script">Output: script</button>
            <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" data-kind="popup">Output: card</button>
          </div>
          <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="va_test" aria-describedby="va_test_why va_test_hint">Test run</button>
          <input class="fl-input lw-pge-sample" id="va_test_text" aria-label="Sample to test with" />
          <label class="lw-pge-dry"><input type="checkbox" id="va_test_dry" checked /> Dry run</label>
          <p class="lw-pge-hint">Drag a step, or use the arrow keys, to move it.</p>
        </div>
        <div class="lw-pge-result">
          <p id="va_test_status" role="status" aria-live="polite"></p>
          <p class="lw-tf-err" id="va_test_err" role="alert"></p>
          <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="va_test_copy" hidden>Copy</button>
        </div>
      </div>
      <p class="lw-tf-hint" id="va_test_why"></p>
      <p class="lw-tf-hint" id="va_test_hint">Runs the plugin on the sample. Dry run sends nothing.</p>
    </div>
    <aside class="lw-pge-insp" aria-labelledby="va_insp_title">
      <div><div class="lw-pge-over" id="va_insp_over">Selected step</div>
      <h4 id="va_insp_title">Trigger</h4></div>
      <div id="va_insp_plugin" class="lw-pge-sect">
        <label class="lw-tf-field" id="va_trigger_row"><span>Starts</span>
          <select class="fl-select" id="va_trigger"><option value="hold">When you hold a shortcut</option><option value="${MEETING_END}">When a meeting ends</option></select></label>
        <p class="lw-tf-hint" id="va_meeting_hint">Runs once per meeting, when its summary is ready.</p>
        <div class="lw-tf-field" id="va_chord_row"><label for="va_chord" id="va_chord_label">Hold these keys</label>
          <span class="lw-tf-keyrow"><input class="fl-input" id="va_chord" placeholder="Press keys…" spellcheck="false" />
          <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="va_chord_rec">Press keys</button></span></div>
      </div>
      <p class="lw-tf-hint" id="va_stt_hint">The cleaned dictation, or the selected text.</p>
      <label class="lw-tf-field" id="va_kind_row"><span>Send to</span>
        <select class="fl-select" id="va_kind">${SINKS}</select></label>
      <div id="va_ai_card" class="lw-pge-sect">
        <label class="lw-tf-field"><span>Instructions</span>
          <textarea class="fl-input" id="va_ai_prompt" rows="8" placeholder="A task for my to-do list."></textarea></label>
        <label class="lw-tf-field"><span>Fields, one per line (name: what it looks like)</span>
          <textarea class="fl-input lw-mono-input" id="va_ai_fields" rows="3" spellcheck="false" placeholder="title&#10;due: YYYY-MM-DD or null"></textarea></label>
        <p class="lw-tf-hint" id="va_ai_hint"></p>
        <div class="lw-tf-field"><label for="va_ai_sample">Preview with</label>
          <span class="lw-tf-keyrow"><input class="fl-input" id="va_ai_sample" />
          <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="va_ai_try">Preview</button></span></div>
        <pre class="lw-mono" id="va_ai_out" aria-live="polite" hidden></pre>
      </div>
      <div id="va_hook_card" class="lw-pge-sect">
        <label class="lw-tf-field"><span>Webhook URL</span>
          <input class="fl-input lw-mono-input" id="va_url" spellcheck="false" placeholder="https://hooks.example.com/…" /></label>
        <p class="lw-tf-hint" id="va_hook_hint"></p>
        <label class="lw-tf-field"><span>Header name (optional)</span>
          <input class="fl-input lw-mono-input" id="va_key_header" spellcheck="false" placeholder="X-Api-Key" /></label>
        <label class="lw-tf-field"><span>Key</span>
          <input class="fl-input lw-mono-input" id="va_key" type="password" autocomplete="off" spellcheck="false" aria-describedby="va_key_hint" /></label>
        <p class="lw-tf-hint" id="va_key_hint">Kept in Windows Credential Manager, for this URL only</p>
        <label class="lw-tf-field" id="va_body_row"><span>Body (JSON, optional)</span>
          <textarea class="fl-input lw-mono-input" id="va_body" rows="4" spellcheck="false" placeholder='{"title": "{{fields.meeting.title}}"}'></textarea></label>
        <p class="lw-tf-hint" id="va_body_hint"></p>
      </div>
      <div id="va_script_card" class="lw-pge-sect">
        <div class="lw-tf-field"><label for="va_path">Script</label>
          <span class="lw-tf-keyrow"><input class="fl-input lw-mono-input" id="va_path" readonly placeholder="No file chosen" />
          <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="va_path_pick">Browse</button></span></div>
        <div id="va_setup"></div>
        <div class="lw-tf-hint" id="va_script_hint"><p id="va_script_in"></p>
          <pre class="lw-mono">import json, sys
d = json.load(sys.stdin)
print("Got", len(d["text"].split()), "words")</pre></div>
      </div>
      <p class="lw-tf-hint" id="va_paste_hint">Pastes the text where you are, like a dictation.</p>
      <p class="lw-tf-hint" id="va_popup_hint">${POPUP_HINT}</p>
      <p class="lw-tf-hint" id="va_unknown_hint">Made by a newer app version. It only runs there.</p>
      <fieldset class="lw-pge-next" id="va_next_box"><legend>Goes to</legend><div id="va_next"></div></fieldset>
      <p class="lw-tf-hint" id="va_last_hint">The output is the last step: nothing comes after it.</p>
      <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="va_step_del">Delete step</button>
      <section class="lw-pge-sect" id="va_result" aria-labelledby="va_result_title">
        <h4 id="va_result_title">Last test</h4>
        <div id="va_result_body"></div>
      </section>
    </aside>
  </div>
</div>

<dialog id="va_discard" class="fl-dialog" aria-labelledby="va_discard_title">
  <h3 id="va_discard_title">Discard your changes?</h3>
  <p>The changes to this plugin are not saved.</p>
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-secondary" id="va_discard_cancel">Keep editing</button>
    <button type="button" class="fl-btn fl-btn-destructive" id="va_discard_ok">Discard</button>
  </div>
</dialog>

<dialog id="va_import_dlg" class="fl-dialog lw-import-dlg" aria-labelledby="va_import_title">
  <h3 id="va_import_title">Import plugins</h3>
  <p class="fl-help" id="va_import_counts" role="status"></p>
  <div class="lw-import-rows" id="va_import_rows"></div>
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-secondary" id="va_import_cancel">Cancel</button>
    <button type="button" class="fl-btn fl-btn-primary" id="va_import_ok">Import</button>
  </div>
</dialog>

<dialog id="va_server_dlg" class="fl-dialog lw-import-dlg" aria-labelledby="va_server_title">
  <h3 id="va_server_title">From your Murmur server</h3>
  <div class="lw-import-rows" id="va_server_rows" role="group" aria-labelledby="va_server_title"></div>
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-secondary" id="va_server_cancel">Cancel</button>
  </div>
</dialog>

<dialog id="va_del_dlg" class="fl-dialog" aria-labelledby="va_del_title">
  <h3 id="va_del_title">Delete this plugin?</h3>
  <p id="va_del_text"></p>
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-secondary" id="va_del_cancel">Cancel</button>
    <button type="button" class="fl-btn fl-btn-destructive" id="va_del_ok">Delete</button>
  </div>
</dialog>`;

const EMPTY: VoiceActions = { v: 1, items: [] };

function current(): VoiceActions {
  return prefsStore.get()?.voice_actions ?? EMPTY;
}

let statusTimer = 0;
function say(text: string, ok = true): void {
  const s = $<HTMLElement>("va_status");
  s.textContent = text;
  s.classList.toggle("err", !ok);
  clearTimeout(statusTimer);
  if (ok) statusTimer = setTimeout(() => (s.textContent = ""), 3000);
}

/** `text`, and which plugins still need their webhook key (D256): that stays. */
async function sayWithKeys(text: string): Promise<void> {
  const names = await invoke<string[]>("webhook_keys_missing");
  say(names.length ? `${text}. Add the key for ${names.join(", ")}` : text, !names.length);
}

/** The page's saves, one at a time (layout moves, switches, the editor). */
const writes = new Serial();

/** Save the whole `voice_actions` block; returns the backend's error, if any. */
async function save(items: VoiceAction[], okText = "Saved"): Promise<string | null> {
  try {
    await prefsStore.save({ voice_actions: { ...current(), items } });
    say(okText);
    return null;
  } catch (e) {
    const msg = String(e);
    say(msg, false);
    render(prefsStore.get() as Prefs);
    return msg;
  }
}

/** Queue a save of `change(current items)`, after any save before it. */
function saveFrom(change: (items: VoiceAction[]) => VoiceAction[], okText: string): Promise<string | null> {
  return writes.run(() => save(change(current().items), okText));
}

function keys(combo: string): HTMLElement[] {
  return chordKeys(combo).map((k) => el("kbd", "fl-kbd", k));
}

const CARD_ICON: Record<PluginIcon, string> = {
  script: ICON.script,
  popup: ICON.bubble,
  webhook: ICON.webhook,
  paste: ICON.paste,
  ai: ICON.cleanup,
  flow: ICON.plugins,
};

/** One card per saved plugin: a button (icon and colour from what it does,
 *  name, what it does, what it still needs, its last run after a meeting,
 *  shortcut) that `edit` opens, and its on switch beside it, which `toggle`
 *  saves at once. */
export function chips(
  items: VoiceAction[],
  edit: (id: string) => void,
  toggle: (a: VoiceAction, on: boolean) => void,
  runs: Map<string, PluginRun> = new Map(),
): HTMLElement[] {
  return items.map((a) => {
    const c = pluginChip(a);
    const b = el("button", "lw-plugin-chip-open");
    b.type = "button";
    const meeting = afterMeeting(a);
    const run = meeting ? runs.get(a.id) : undefined;
    const last = run ? `Last meeting, ${when(run.at_ms)}: ${run.text}` : "";
    b.setAttribute("aria-label", last ? `${c.label}. ${last}` : c.label);
    const icon = el("span", `lw-plugin-chip-icon is-${pluginAccent(a.id)}`);
    const own = pluginSymbol(a);
    icon.innerHTML = own ? symbolSvg(own) : iconSvg(CARD_ICON[pluginIcon(a)]);
    const text = el("span", "lw-plugin-chip-text");
    text.append(el("span", "lw-plugin-chip-name", c.name), el("span", "lw-plugin-chip-meta", pluginDoes(a)));
    if (c.needs) text.append(el("span", "lw-plugin-chip-needs", c.needs));
    if (last) text.append(el("span", run!.ok ? "lw-plugin-chip-meta" : "lw-plugin-chip-needs", last));
    const k = el("span", "fl-kbd-group lw-plugin-chip-keys");
    const ks = keys(c.chord);
    k.append(...(ks.length ? ks : [el("span", "lw-plugin-chip-meta", meeting ? triggerLabel(a) : "No shortcut")]));
    b.append(icon, text, k);
    b.addEventListener("click", () => edit(a.id));
    const on = el("input", "fl-toggle");
    on.type = "checkbox";
    on.setAttribute("role", "switch");
    on.setAttribute("aria-label", `${a.name} on`);
    on.checked = c.on;
    on.addEventListener("change", () => {
      chip.classList.toggle("is-off", !on.checked);
      toggle(a, on.checked);
    });
    const chip = el("div", c.on ? "lw-plugin-chip" : "lw-plugin-chip is-off");
    chip.append(b, on);
    return chip;
  });
}

/** A chip's switch: save `a` on or off at once, after any save before it. */
function setOn(a: VoiceAction, on: boolean): void {
  void saveFrom(
    (items) => items.map((x) => (x.id === a.id ? { ...x, enabled: on } : x)),
    on ? `${a.name} is on` : `${a.name} is off`,
  );
}

// ------------------------------------------------------------ graph view

/** Room around the nodes inside the canvas. */
const PAD = 12;
const ARROWS: Record<string, Point> = {
  ArrowLeft: { x: -1, y: 0 },
  ArrowRight: { x: 1, y: 0 },
  ArrowUp: { x: 0, y: -1 },
  ArrowDown: { x: 0, y: 1 },
};

/** Drag `n` with the pointer: `to` gets each integer position (never
 *  negative), `done` the last one when the button is let go. `scale` is the
 *  graph's fit, so the node follows the pointer. */
function dragNode(n: HTMLElement, at: () => Point, scale: () => number, to: (p: Point) => void, done: (p: Point) => void): void {
  n.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    const from = at();
    const k = scale();
    const [sx, sy] = [e.clientX, e.clientY];
    let last = from;
    n.setPointerCapture(e.pointerId);
    n.classList.add("is-dragging");
    const move = (m: PointerEvent): void => {
      last = dragTo(from, m.clientX - sx, m.clientY - sy, k);
      to(last);
    };
    const up = (): void => {
      n.removeEventListener("pointermove", move);
      n.removeEventListener("pointerup", up);
      n.removeEventListener("pointercancel", up);
      n.classList.remove("is-dragging");
      done(last);
    };
    n.addEventListener("pointermove", move);
    n.addEventListener("pointerup", up);
    n.addEventListener("pointercancel", up);
  });
}

/** Refits the graph on screen when its box resizes. */
let graphFit: ResizeObserver | undefined;

interface GraphOpts {
  /** A step was let go at `p` (drag, or an arrow key let go). */
  move: (step: string, p: Point) => void;
  /** The selected node, and what selects one. */
  selected: string;
  select: (id: string) => void;
  /** The editor's last test: a badge per node that has a result. */
  badges?: Map<string, Badge>;
}

/** A node card: its overline (what kind of node), title and detail rows. */
function nodeBody(a: VoiceAction, id: string, s: ActionStep | undefined): HTMLElement[] {
  const card = (over: string, title: string, ...detail: HTMLElement[]): HTMLElement[] => {
    const t = el("div", "lw-pg-title", title);
    t.title = title;
    const o = el("div", "lw-pg-over");
    o.append(el("span", "", over));
    return [o, ...(title ? [t] : []), ...detail];
  };
  const row = (k: string, v: string): HTMLElement => {
    const r = el("div", "lw-pg-row");
    r.append(el("span", "", k), el("span", "", v));
    return r;
  };
  const mono = (text: string): HTMLElement => el("div", "lw-pg-mono", text);
  if (id === TRIGGER_NODE) {
    if (!held(a)) return card("Trigger", triggerLabel(a));
    const k = el("div", "lw-pg-keys");
    const ks = keys(a.trigger.chord ?? "");
    k.append(...(ks.length ? ks : [el("span", "lw-pg-none", "No shortcut yet")]));
    return card("Trigger", "Hold a shortcut", k);
  }
  if (id === STT_NODE && afterMeeting(a)) return card(sourceName(a), "Wait until it is ready", row("Engine", "Same as Summaries"));
  if (id === STT_NODE) return card("Speech to text", "Transcribe and clean up", row("Engine", "Same as dictation"));
  if (!s) return [];
  if (newerStep(s)) return card("Newer app", stepLabel(s));
  if (s.kind === "interpret") {
    const f = el("div", "lw-pg-fields");
    const names = (s.fields ?? []).map((x) => x.name);
    f.append(...(names.length ? names.map((n) => el("span", "lw-pg-field", n)) : [el("span", "lw-pg-none", "No fields yet")]));
    // JSON only when it reads more than the text it rewrites.
    const json = names.some((n) => n.trim().toLowerCase() !== "text");
    return card("Ask AI", "", f, ...(json ? [row("Returns", "JSON")] : []));
  }
  if (s.kind === "paste") return card("Output", "Paste where you are");
  if (s.kind === "popup") return card("Output", POPUP_LABEL, row("Shows", a.steps.some((x) => x.kind === "interpret") ? "The fields" : "Cleaned text"));
  // webhook.rs: POST JSON, a 2xx answer is success, 10 s timeout.
  if (s.kind === "webhook") {
    const url = s.url?.trim() ? mono(redactUrl(s.url)) : el("div", "lw-pg-none", "No URL yet");
    return card("Send to webhook", "", url, row("Method", "POST JSON"), row("Success", "any 2xx, 10 s"));
  }
  // action_script.rs: the runner by extension, stopped after 10 s.
  const path = s.path?.trim() ?? "";
  const runner = scriptRunner(path);
  return card(
    "Run script",
    path ? fileName(path) : "No file yet",
    ...(path ? [mono(path)] : []),
    ...(runner ? [row("Interpreter", runner)] : []),
    row("Timeout", "10 s"),
  );
}

/** `a` as a graph: HTML nodes over one SVG layer for the edges, scaled
 *  down (never up) to fit the box's width; refitted when the box resizes
 *  and when a drag ends (not during one, so the node follows the pointer). */
function graphView(a: VoiceAction, o: GraphOpts): HTMLElement {
  const laid = ensureLayout(a);
  const pos = new Map<string, Point>(Object.entries(FIXED).map(([k, p]) => [k, { ...p }]));
  for (const s of laid.steps) pos.set(s.id, layoutPoint(laid.layout?.[s.id]) ?? { x: 0, y: 0 });
  const box = el("div", "lw-pg");
  box.setAttribute("role", "group");
  box.setAttribute("aria-label", `${a.name || "New plugin"}: steps`);
  const fit = el("div", "lw-pg-fit");
  const plane = el("div", "lw-pg-plane");
  const lines = svg("svg", { class: "lw-pg-edges", "aria-hidden": "true" });
  const nodes = new Map<string, HTMLElement>();
  const edges = graphEdges(a);
  let scale = 1;
  let dragging = false;

  // A card's height as drawn (NODE_H before it is on screen).
  const tall = (id: string): number => nodes.get(id)?.offsetHeight || NODE_H;
  const draw = (): void => {
    const w = Math.max(...[...pos.values()].map((p) => p.x)) + NODE_W + 2 * PAD;
    const h = Math.max(...[...pos].map(([id, p]) => p.y + tall(id))) + 2 * PAD;
    plane.style.width = `${w}px`;
    plane.style.height = `${h}px`;
    // Frozen while dragging: a refit or re-centring would move the node
    // away from the pointer.
    if (!dragging) {
      scale = fitScale(w, box.clientWidth);
      // A transform keeps the plane's layout size: `fit` takes the scaled one.
      plane.style.transform = `scale(${scale})`;
      fit.style.width = `${w * scale}px`;
      fit.style.height = `${h * scale}px`;
    }
    lines.setAttribute("width", String(w));
    lines.setAttribute("height", String(h));
    for (const [id, n] of nodes) {
      const p = pos.get(id)!;
      n.style.left = `${p.x + PAD}px`;
      n.style.top = `${p.y + PAD}px`;
    }
    const pad = (p: Point): Point => ({ x: p.x + PAD, y: p.y + PAD });
    lines.replaceChildren(
      ...edges.map(([f, t], i) =>
        svg("path", {
          d: edgePath(pad(pos.get(f)!), tall(f), pad(pos.get(t)!), tall(t), f === TRIGGER_NODE),
          class: f === o.selected ? "is-selected" : "",
        }),
      ),
    );
  };

  const node = (id: string, label: string): HTMLElement => {
    const n = el("div", "lw-pg-node");
    const s = laid.steps.find((x) => x.id === id);
    n.append(...nodeBody(a, id, s));
    const b = o.badges?.get(id);
    // On its own line, so the title stays whole.
    if (b) {
      const t = el("span", `lw-pg-badge ${b.ok === null ? "" : b.ok ? "is-ok" : "is-fail"}`, b.text);
      t.title = b.text;
      n.append(t);
    }
    // Ports: the trigger's out at its bottom, Speech to text's in at its
    // top; a step's in on the left; out on the right (not an output).
    if (id === TRIGGER_NODE) n.append(el("span", "lw-pg-port is-bottom"));
    else n.append(el("span", `lw-pg-port ${id === STT_NODE ? "is-top" : "is-in"}`));
    if (id !== TRIGGER_NODE && (!s || !isSinkKind(s.kind))) n.append(el("span", "lw-pg-port is-out"));
    n.tabIndex = 0;
    n.dataset.key = `${a.id}/${id}`;
    const sel = id === o.selected;
    // The badge in words too: a button node reads only its label.
    for (const [k, v] of Object.entries(nodeAria(id, b ? `${label}. Test: ${b.text}` : label, sel))) n.setAttribute(k, v);
    n.classList.toggle("is-selected", sel);
    n.addEventListener("click", () => o.select(id));
    n.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" && e.key !== " ") return;
      e.preventDefault();
      o.select(id);
    });
    nodes.set(id, n);
    plane.append(n);
    return n;
  };
  node(TRIGGER_NODE, `Trigger: ${triggerLabel(a)}`);
  node(STT_NODE, sourceName(a));
  const how = "Enter selects it; drag it, or use the arrow keys, to move it.";
  for (const s of laid.steps) {
    const n = node(s.id, `${stepLabel(s)}. ${how}`);
    n.classList.add("is-step");
    dragNode(
      n,
      () => pos.get(s.id)!,
      () => scale,
      (p) => {
        dragging = true;
        pos.set(s.id, p);
        draw();
      },
      (p) => {
        dragging = false;
        draw();
        o.move(s.id, p);
      },
    );
    // Arrow keys move it (Shift: further); saved when the key is let go.
    n.addEventListener("keydown", (e) => {
      const d = ARROWS[e.key];
      if (!d) return;
      e.preventDefault();
      const k = e.shiftKey ? 40 : 8;
      const p = pos.get(s.id)!;
      pos.set(s.id, { x: Math.max(0, p.x + d.x * k), y: Math.max(0, p.y + d.y * k) });
      draw();
    });
    n.addEventListener("keyup", (e) => {
      if (ARROWS[e.key]) o.move(s.id, pos.get(s.id)!);
    });
  }
  plane.prepend(lines);
  draw();
  fit.append(plane);
  box.append(fit);
  // One graph on screen: the replaced one's observer goes with it.
  graphFit?.disconnect();
  graphFit = new ResizeObserver(draw);
  graphFit.observe(box);
  return box;
}

// ------------------------------------------------------------ export / import (D155)

/** "Export…": Save As, then the plugins file (Rust writes it, webhook URLs included). */
async function exportPlugins(): Promise<void> {
  try {
    const path = await invoke<string | null>("plugins_export", { name: pluginsFileName(new Date()) });
    if (path) say(`Exported to ${fileName(path)}`);
  } catch (e) {
    say(String(e), false);
  }
}

/** One preview row: the name, how it relates, and its choice. */
function importRow(r: ImportRow, chosen: Record<string, ImportChoice>, changed: () => void): HTMLElement {
  const row = el("div", "lw-import-row");
  const text = el("div", "lw-import-text");
  text.append(el("strong", "", r.name), el("span", "fl-help", importWhy(r)));
  // Its switch on the page is the consent for what it sends of a meeting (D217).
  text.append(el("span", "fl-help", (!r.newer && meetingDoes(r.plugin)) || pluginDoes(r.plugin)));
  if (r.note) text.append(el("span", "fl-help lw-import-note", r.note));
  for (const t of r.targets) text.append(el("span", "fl-help lw-mono", `Uses ${t}`));
  const pick = el("select", "fl-select");
  pick.setAttribute("aria-label", r.name);
  for (const c of r.choices) pick.append(new Option(IMPORT_LABEL[c], c, false, c === r.choice));
  pick.addEventListener("change", () => {
    chosen[r.id] = pick.value as ImportChoice;
    changed();
  });
  row.append(text);
  if (r.choices.length > 1 || r.choice === "skip") row.append(pick);
  return row;
}

/** The import preview of `rows`; `ok` = its title and button. False = Cancel. */
function previewImport(rows: ImportRow[], chosen: Record<string, ImportChoice>, title: string, ok: string, counts: () => string): Promise<boolean> {
  const count = (): void => {
    $<HTMLElement>("va_import_counts").textContent = counts();
  };
  return askDialog("va_import_dlg", "va_import_ok", "va_import_cancel", () => {
    $<HTMLElement>("va_import_title").textContent = title;
    $<HTMLElement>("va_import_ok").textContent = ok;
    $<HTMLElement>("va_import_rows").replaceChildren(...rows.map((r) => importRow(r, chosen, count)));
    count();
  });
}

/** "Import…": pick a file, preview it (nothing changes), then merge and save as chosen. */
async function importPlugins(): Promise<void> {
  try {
    const path = await pickPath("file", "Import plugins", [{ name: "Murmur plugins", pattern: "*.json" }, { name: "All files", pattern: "*.*" }]);
    if (!path) return;
    const rows = await invoke<ImportRow[]>("plugins_import_preview", { path });
    const chosen: Record<string, ImportChoice> = {};
    if (!(await previewImport(rows, chosen, "Import plugins", "Import", () => importCounts(rows, chosen)))) return;
    prefsStore.adopt(await writes.run(() => invoke<Prefs>("plugins_import", { path, choices: chosen })));
    await sayWithKeys(`Imported: ${importCounts(rows, chosen)}`);
  } catch (e) {
    say(String(e), false);
  }
}

/** Read the server's plugins (D224) and show the button when it has any:
 *  the kept copy, or with `fetch` the server's now. */
async function loadServer(fetch: boolean): Promise<ImportRow[]> {
  const rows = await invoke<ImportRow[]>("server_plugins", { fetch });
  const label = serverLabel(rows);
  $<HTMLElement>("va_server").hidden = label === null;
  $<HTMLElement>("va_server").textContent = label;
  return rows;
}

/** The page opened: the kept copy at once, then the server's. */
async function refreshServer(): Promise<void> {
  try {
    await loadServer(false);
    await loadServer(true);
  } catch (e) {
    console.error("server_plugins", e);
  }
}

/** "From your Murmur server…": pick one of its plugins. */
async function openServer(): Promise<void> {
  try {
    const rows = await loadServer(false);
    const dlg = $<HTMLDialogElement>("va_server_dlg");
    $<HTMLElement>("va_server_rows").replaceChildren(
      ...rows.map((r) => {
        const b = el("button", "fl-card lw-pick-card");
        b.type = "button";
        b.disabled = r.choice === "skip";
        // Added, or why this PC can't take or run it; the preview says the rest.
        const state = r.choice === "replace" ? "Update" : b.disabled || r.newer ? r.note : "";
        b.append(el("div", "fl-row-title", r.name), el("div", "fl-row-desc", [pluginDoes(r.plugin), state].filter(Boolean).join(" · ")));
        b.addEventListener("click", () => {
          dlg.close();
          void addFromServer(r);
        });
        return b;
      }),
    );
    $<HTMLElement>("va_server_cancel").onclick = () => dlg.close();
    dlg.showModal();
  } catch (e) {
    say(String(e), false);
  }
}

/** Preview the picked plugin, then add it, switched off, or update the saved one. */
async function addFromServer(r: ImportRow): Promise<void> {
  const chosen: Record<string, ImportChoice> = {};
  const update = r.choice === "replace";
  const row = { ...r, choices: r.choices.filter((c) => c !== "skip") };
  try {
    if (!(await previewImport([row], chosen, update ? "Update plugin" : "Add plugin", update ? "Update" : "Add", () => ""))) return;
    prefsStore.adopt(await writes.run(() => invoke<Prefs>("server_plugin_add", { plugin: r.plugin, choice: chosen[r.id] ?? r.choice })));
    await sayWithKeys(`${update ? "Updated" : "Added"} ${r.name}`);
    await loadServer(false);
  } catch (e) {
    say(String(e), false);
  }
}

/** Each plugin's last run after a meeting. */
let ran: Map<string, PluginRun> = new Map();

/** Read them again, when a plugin has any. */
async function loadRuns(): Promise<void> {
  if (!NOTETAKER_ENABLED || !current().items.some(afterMeeting)) return;
  try {
    ran = lastRuns(await invoke<MeetingMeta[]>("meeting_list", { query: "" }));
  } catch (e) {
    console.error("meeting_list", e);
    return;
  }
  const p = prefsStore.get();
  if (p) render(p);
}

function render(p: Prefs): void {
  const items = (p.voice_actions ?? EMPTY).items;
  $<HTMLElement>("va_list").replaceChildren(
    ...(items.length
      ? chips(items, open, setOn, ran)
      : [el("p", "fl-help", "No plugins yet.")]),
  );
  // D189: what the transforms' migration has to say, until dismissed.
  const notice = typeof p.plugins_notice === "string" ? p.plugins_notice : "";
  $<HTMLElement>("va_notice").hidden = !notice;
  $<HTMLElement>("va_notice_text").textContent = notice;
  const full = items.length >= MAX_ACTIONS;
  $<HTMLButtonElement>("va_new").disabled = full;
  $<HTMLElement>("va_full").hidden = !full;
}

// ------------------------------------------------------------ editor

/** The saved plugin being edited (null = a new one). */
let editing: string | null = null;
/** What the editor shows; saved as a whole by Save. */
let draft: VoiceAction = blankAction("");
/** The selected node: TRIGGER_NODE (the plugin), STT_NODE or a step id. */
let sel = TRIGGER_NODE;
/** The draft as opened (JSON), to tell whether closing loses changes. */
let pristine = "";
/** The saved plugin as opened (JSON), to tell whether it changed since. */
let openedAs: string | null = null;
/** A missing name is said: after Save, Test or leaving the name field
 *  empty, and always for a saved plugin (W16). */
let nameChecked = false;
/** Each output step's URL, body and path from before a kind switch, so
 *  switching back while the editor is open brings them back (never saved). */
const kindStash = new Map<string, { url?: string; body?: string; path?: string }>();
/** Steps that had a Body while the editor is open: clearing it keeps the box. */
const hadBody = new Set<string>();
/** Each step's fields as opened or last saved: a line cut and put back, or a
 *  name typed again, keeps what the box doesn't show. */
let keptFields = new Map<string, Field[]>();
/** The shortcut trigger from before a switch to "When a meeting ends". */
let heldTrigger: VoiceAction["trigger"] | null = null;

function selStep(): ActionStep | undefined {
  return draft.steps.find((s) => s.id === sel);
}

/** Say why the editor refused (or clear it). */
function refuse(why = ""): void {
  $<HTMLElement>("va_err").textContent = why;
}

/** Redraw the graph and the line under it; keeps focus on the node it was on. */
function drawGraph(): void {
  const had = (document.activeElement as HTMLElement | null)?.dataset?.key;
  const box = $<HTMLElement>("va_graph");
  box.replaceChildren(
    graphView(draft, {
      selected: sel,
      select,
      badges: badges(),
      move: (step, p) => {
        draft = moveTo(draft, step, p) ?? draft;
        setTesting(testing);
      },
    }),
  );
  if (had) box.querySelector<HTMLElement>(`[data-key="${CSS.escape(had)}"]`)?.focus();
  // A draft may break core's rules while it is being built; Save waits.
  const problem = draftProblem(tidyAction(draft), nameChecked);
  const line = $<HTMLElement>("va_line");
  line.textContent = problem ?? actionStatus(draft).text;
  line.classList.toggle("err", !!problem);
  const hook = selStep();
  const gets = afterMeeting(draft) && hook && !draft.steps.some(newerStep) ? `Sends ${meetingSends(draft, hook)}.` : "Gets the text, transcript, app and time as JSON.";
  $<HTMLElement>("va_hook_hint").textContent = `${gets} http:// isn't encrypted.`;
  $<HTMLButtonElement>("va_save").disabled = !!problem;
  setTesting(testing);
}

function select(id: string): void {
  sel = id;
  refuse();
  drawGraph();
  showInspector();
}

/** The draft's pop-up steps: their test badge shows the text (D135). */
function popupIds(): Set<string> {
  return new Set(draft.steps.filter((s) => s.kind === "popup").map((s) => s.id));
}

/** The last test's badges. A meeting has no speech step to skip. */
function badges(): Map<string, Badge> {
  const b = nodeBadges(shown, source, popupIds());
  if (afterMeeting(draft)) b.delete(STT_NODE);
  return b;
}

/** What the editor offers and says for the draft's trigger. */
function showTrigger(): void {
  const meeting = afterMeeting(draft);
  const hold = held(draft);
  // A newer app's trigger can't be changed here: it shows as text.
  $<HTMLElement>("va_trigger_row").hidden = !hold && !meeting;
  $<HTMLSelectElement>("va_trigger").value = meeting ? MEETING_END : "hold";
  $<HTMLElement>("va_meeting_hint").hidden = !meeting;
  $<HTMLElement>("va_chord_row").hidden = meeting;
  $<HTMLInputElement>("va_chord").value = hold ? (draft.trigger.chord ?? "") : triggerLabel(draft);
  $<HTMLInputElement>("va_chord").disabled = !hold;
  $<HTMLButtonElement>("va_chord_rec").disabled = !hold;
  // Auto picks among the dictated ones only.
  $<HTMLElement>("va_use_row").hidden = meeting;
  $<HTMLElement>("va_test_text").hidden = meeting;
  $<HTMLElement>("va_test_hint").textContent = `Runs the plugin on ${meeting ? "a made-up meeting" : "the sample"}. Dry run sends nothing.`;
  $<HTMLElement>("va_stt_hint").textContent = meeting ? "The meeting's title, start time, summary and action items." : "The cleaned dictation, or the selected text.";
  $<HTMLElement>("va_ai_hint").textContent = meeting ? "The AI reads the title, start time, summary and action items." : "The AI fills these fields from the text, one per line.";
  $<HTMLElement>("va_script_in").textContent = `Gets the ${meeting ? "meeting and transcript" : "dictation"} as JSON on stdin; its first line out shows on the ${meeting ? "plugin's card" : "bar"}.`;
  $<HTMLInputElement>("va_ai_sample").value = meeting ? MEETING_SAMPLE : sampleFor(draft.template);
  // Nobody is at the keyboard for a paste or a card.
  for (const k of ["paste", "popup"]) {
    $<HTMLElement>("va_add_menu").querySelector<HTMLElement>(`[data-kind="${k}"]`)!.hidden = meeting;
    const o = $<HTMLSelectElement>("va_kind").querySelector<HTMLOptionElement>(`[value="${k}"]`)!;
    o.hidden = o.disabled = meeting;
  }
}

/** The trigger picked in the panel; the shortcut comes back on a switch back. */
function switchTrigger(kind: string): void {
  stopRecording();
  if (draft.trigger.kind === "hold") heldTrigger = draft.trigger;
  draft = { ...draft, trigger: kind === MEETING_END ? { kind } : (heldTrigger ?? { kind: "hold", chord: "" }) };
  $<HTMLElement>("va_off_note").textContent = "";
  showTrigger();
  drawGraph();
  showInspector();
}

/** Fill the panel for the selected node (`openOutput`: see showResult). */
function showInspector(openOutput = false): void {
  const s = selStep();
  const kind = s && !newerStep(s) ? s.kind : "";
  const sink = isSinkKind(kind);
  $<HTMLElement>("va_insp_title").textContent = sel === TRIGGER_NODE ? "Trigger" : sel === STT_NODE ? sourceName(draft) : s ? stepLabel(s) : "";
  // The trigger or nothing selected: no "Selected step".
  $<HTMLElement>("va_insp_over").hidden = sel === TRIGGER_NODE || !$<HTMLElement>("va_insp_title").textContent;
  $<HTMLElement>("va_insp_plugin").hidden = sel !== TRIGGER_NODE;
  $<HTMLElement>("va_stt_hint").hidden = sel !== STT_NODE;
  $<HTMLElement>("va_kind_row").hidden = !sink;
  $<HTMLElement>("va_ai_card").hidden = kind !== "interpret";
  $<HTMLElement>("va_hook_card").hidden = kind !== "webhook";
  $<HTMLElement>("va_script_card").hidden = kind !== "script";
  $<HTMLElement>("va_paste_hint").hidden = kind !== "paste";
  $<HTMLElement>("va_popup_hint").hidden = kind !== "popup";
  $<HTMLElement>("va_unknown_hint").hidden = !s || sink || kind === "interpret";
  $<HTMLElement>("va_last_hint").hidden = !sink;
  $<HTMLElement>("va_step_del").hidden = !s;
  $<HTMLElement>("va_next_box").hidden = sink || sel === TRIGGER_NODE;
  showResult(openOutput);
  if (sink) $<HTMLSelectElement>("va_kind").value = kind;
  if (kind === "interpret") {
    $<HTMLTextAreaElement>("va_ai_prompt").value = s?.prompt ?? "";
    $<HTMLTextAreaElement>("va_ai_fields").value = fieldsText(s?.fields ?? []);
    $<HTMLElement>("va_ai_out").hidden = true;
  }
  $<HTMLInputElement>("va_url").value = s?.url ?? "";
  $<HTMLTextAreaElement>("va_body").value = s?.body ?? "";
  if (s?.body) hadBody.add(sel);
  $<HTMLElement>("va_body_row").hidden = !afterMeeting(draft) && !hadBody.has(sel);
  $<HTMLElement>("va_body_hint").hidden = $<HTMLElement>("va_body_row").hidden;
  $<HTMLElement>("va_body_hint").textContent =
    `${afterMeeting(draft) ? "{{fields.meeting.title}}, or .summary, .action_items, .transcript, .start; " : ""}{{text}}, {{raw}}, {{app}}, {{time}}, {{timezone}}, {{id}}, {{source}}`;
  $<HTMLInputElement>("va_key_header").value = s?.key_header ?? "";
  $<HTMLInputElement>("va_key").value = typedKey;
  void showKeyState();
  $<HTMLInputElement>("va_path").value = s?.path ?? "";
  showSetup(kind === "script" ? setupFor(draft.template) : []);
  const label = (id: string): string => {
    const t = draft.steps.find((x) => x.id === id);
    return t ? stepLabel(t) : id;
  };
  $<HTMLElement>("va_next").replaceChildren(
    ...(sink || sel === TRIGGER_NODE ? [] : edgeChoices(draft, sel)).map((c) => {
      const row = el("div", "lw-pge-edge");
      const box = el("input");
      box.type = "checkbox";
      box.id = `va_next_${c.id}`;
      box.checked = c.on;
      box.dataset.to = c.id;
      const name = el("label", "", label(c.id));
      name.htmlFor = box.id;
      row.append(box, name);
      if (c.refused) {
        const why = el("span", "lw-tf-hint lw-pge-why", c.refused);
        why.id = `${box.id}_why`;
        box.setAttribute("aria-describedby", why.id);
        row.append(why);
      }
      return row;
    }),
    ...(draft.steps.length > (sel === STT_NODE ? 0 : 1) ? [] : [el("p", "lw-tf-hint", "No other step yet: + Add step.")]),
  );
}

/** A "Goes to" box changed: add or drop that edge. */
function toggleEdge(box: HTMLInputElement): void {
  const to = box.dataset.to ?? "";
  if (!box.checked) {
    draft = disconnect(draft, sel, to);
    refuse();
  } else {
    const r = connect(draft, sel, to);
    if (typeof r === "string") {
      box.checked = false;
      refuse(r);
      return;
    }
    draft = r;
    refuse();
  }
  drawGraph();
  // The other boxes' reasons depend on the edges: redraw them, keep focus.
  showInspector();
  document.getElementById(box.id)?.focus();
}

/** The Icon button (D191): the plugin's icon and its name, or "None". */
function showIcon(): void {
  const p = pluginSymbol(draft);
  $<HTMLElement>("va_icon").innerHTML = p ? `${symbolSvg(p, 18)}<span>${iconName(draft.icon!)}</span>` : "None";
}

function iconName(id: string): string {
  return id.replace(/_/g, " ");
}

/** The icon picker: "None", then the icons that match the search. */
function drawIcons(): void {
  const none = el("button", "lw-icon-cell is-none", "None");
  const cells = [none, ...iconMatches($<HTMLInputElement>("va_icon_search").value).map((id) => {
    const b = el("button", "lw-icon-cell");
    b.dataset.icon = id;
    b.title = iconName(id);
    b.setAttribute("aria-label", iconName(id));
    b.innerHTML = symbolSvg(pluginSymbol({ icon: id })!, 22);
    return b;
  })];
  for (const b of cells) {
    b.type = "button";
    b.setAttribute("aria-pressed", String((b.dataset.icon ?? "") === (pluginSymbol(draft) ? draft.icon : "")));
  }
  $<HTMLElement>("va_icon_grid").replaceChildren(...cells);
}

function setIconPicker(open: boolean): void {
  $<HTMLElement>("va_icon_picker").hidden = !open;
  $<HTMLElement>("va_icon").setAttribute("aria-expanded", String(open));
  if (!open) return;
  $<HTMLInputElement>("va_icon_search").value = "";
  drawIcons();
  $<HTMLInputElement>("va_icon_search").focus();
}

/** Picks icon `id` ("" = none, which is not saved, as the backend writes it). */
function pickIcon(id: string): void {
  const { icon: _, ...rest } = draft;
  draft = id ? { ...rest, icon: id } : rest;
  showIcon();
  setIconPicker(false);
  $<HTMLElement>("va_icon").focus();
}

function setAddMenu(open: boolean): void {
  $<HTMLElement>("va_add_menu").hidden = !open;
  $<HTMLElement>("va_add").setAttribute("aria-expanded", String(open));
  if (open) $<HTMLElement>("va_add_menu").querySelector<HTMLButtonElement>("button")?.focus();
}

/** "+ Add step" → a kind: added, wired in and selected; or why not. */
function add(kind: NewStep): void {
  const r = addStep(draft, kind);
  if (typeof r === "string") {
    refuse(r);
    return;
  }
  draft = r;
  setAddMenu(false);
  select(r.steps[r.steps.length - 1].id);
  $<HTMLElement>("va_graph").querySelector<HTMLElement>(`[data-key="${CSS.escape(`${draft.id}/${sel}`)}"]`)?.focus();
}

/** The selected step's fields changed. */
function edit(patch: Partial<ActionStep>): void {
  draft = editStep(draft, sel, patch);
  drawGraph();
}

/** D256: the webhook key typed and not saved yet ("" = none). Save stores it
 *  for the URL; a Test run only uses it. */
let typedKey = "";

function webhookOf(a: VoiceAction): ActionStep | undefined {
  return a.steps.find((s) => s.kind === "webhook");
}

/** The typed key when `a` has a webhook to send it. */
function keyTyped(a: VoiceAction): string | null {
  return webhookOf(a) && typedKey.trim() ? typedKey.trim() : null;
}

function keyProblem(a: VoiceAction): string | null {
  return keyTyped(a) !== null && !webhookOf(a)?.key_header ? "Enter the header name for the key." : null;
}

/** The Key field's placeholder: whether the selected webhook's URL has a key. */
async function showKeyState(): Promise<void> {
  const s = selStep();
  if (s?.kind !== "webhook") return;
  const at = { id: draft.id, url: (s.url ?? "").trim() };
  try {
    const k = await invoke<KeyState>("webhook_key_state", at);
    if (draft.id === at.id && (selStep()?.url ?? "").trim() === at.url) $<HTMLInputElement>("va_key").placeholder = k.set ? `${k.masked} saved` : "Paste key";
  } catch (e) {
    flashSaved(String(e));
  }
}

/** "Browse": the picked file is the script (stored with its full path). */
async function pickScript(): Promise<void> {
  try {
    const p = await pickPath("file", "Choose the script to run", SCRIPT_FILES);
    if (!p) return;
    $<HTMLInputElement>("va_path").value = p;
    edit({ path: p });
  } catch (e) {
    console.error("pick_path", e);
  }
}

/** The selected script step's `env` (D197: folder / file fields). */
const stepEnv = (): Record<string, string> => ({ ...((selStep()?.env as Record<string, string> | undefined) ?? {}) });

/** D197: the template's fields on its script step (a token, a folder, a
 *  file); the developer hint only when it has none. */
function showSetup(setup: Setup[]): void {
  $<HTMLElement>("va_script_hint").hidden = setup.length > 0;
  const env = stepEnv();
  $<HTMLElement>("va_setup").replaceChildren(
    ...setup.map((f) => {
      const id = `va_setup_${f.env}`;
      const box = el("div", "lw-tf-field");
      const label = el("label", "", f.label);
      label.htmlFor = id;
      const input = el("input", "fl-input lw-mono-input");
      input.id = id;
      input.spellcheck = false;
      input.dataset.env = f.env;
      const btn = el("button", "fl-btn fl-btn-secondary fl-btn-sm", f.kind === "secret" ? "Save" : "Choose…");
      btn.type = "button";
      btn.dataset.setup = f.env;
      btn.dataset.kind = f.kind;
      const row = el("span", "lw-tf-keyrow");
      row.append(input, btn);
      box.append(label, row);
      if (f.kind === "secret") {
        input.type = "password";
        input.autocomplete = "off";
        input.placeholder = "Paste token";
        const hint = el("p", "lw-tf-hint", "Saved in Windows Credential Manager");
        hint.id = `${id}_state`;
        input.setAttribute("aria-describedby", hint.id);
        box.append(hint);
        void invoke<KeyState>("plugin_secret_state", { name: f.env }).then(
          (k) => showSecret(f.env, k),
          (e) => console.error("plugin_secret_state", e),
        );
      } else {
        input.value = env[f.env] ?? "";
        input.placeholder = "Not set";
      }
      // The advanced fallback: an empty field leaves this variable in charge.
      input.title = `Empty: uses ${f.env}`;
      return box;
    }),
  );
}

/** A token field's saved state: "•••• saved" in its placeholder. */
function showSecret(name: string, k: KeyState): void {
  const input = document.getElementById(`va_setup_${name}`) as HTMLInputElement | null;
  if (!input) return;
  input.value = "";
  input.placeholder = k.set ? `${k.masked} saved` : "Paste token";
  input.dataset.saved = k.set ? "1" : "";
  secretButton(input);
}

/** An empty token field over a saved token offers Remove, else Save. */
function secretButton(input: HTMLInputElement): void {
  const btn = document.querySelector<HTMLButtonElement>(`[data-setup="${input.dataset.env}"]`);
  if (btn) btn.textContent = input.dataset.saved && !input.value ? "Remove" : "Save";
}

/** A folder / file field typed in: kept in the step's `env` ("" = unset). */
function setEnv(name: string, value: string): void {
  const env = stepEnv();
  if (value.trim()) env[name] = value.trim();
  else delete env[name];
  edit({ env });
}

/** "Choose…" / "Save" on a template field. */
async function setupAction(b: HTMLButtonElement): Promise<void> {
  const name = b.dataset.setup ?? "";
  const input = document.getElementById(`va_setup_${name}`) as HTMLInputElement | null;
  if (!input) return;
  try {
    if (b.dataset.kind === "secret") {
      // Remove (empty): the env var applies again.
      const k = await invoke<KeyState>("plugin_secret_set", { name, value: input.value });
      showSecret(name, k);
      flashSaved(k.set ? "Token saved" : "Token removed");
      return;
    }
    const folder = b.dataset.kind === "folder";
    const p = await pickPath(folder ? "folder" : "file", folder ? "Choose the folder" : "Choose the file");
    if (!p) return;
    input.value = p;
    setEnv(name, p);
  } catch (e) {
    flashSaved(String(e));
  }
}

/** "Use when…": its placeholder, and the warning while it is empty. */
function showUseWhen(): void {
  $<HTMLInputElement>("va_use_when").placeholder = useWhenHint(draft.template, draft.name);
  $<HTMLElement>("va_use_warn").hidden = !!draft.use_when?.trim();
}

function keepFields(): void {
  keptFields = new Map(draft.steps.map((s) => [s.id, s.fields ?? []]));
}

/** Edit action `id`, or a new one (`start`: a picked template's graph). */
function open(id: string | null, start: (id: string) => VoiceAction = blankAction): void {
  const a = id ? current().items.find((x) => x.id === id) : undefined;
  editing = a?.id ?? null;
  openedAs = a ? JSON.stringify(a) : null;
  const fresh = newActionId(current().items.map((x) => x.id));
  draft = ensureLayout(a ? structuredClone(a) : start(fresh));
  $<HTMLElement>("va_title").textContent = a ? "Edit plugin" : "New plugin";
  $<HTMLInputElement>("va_name").value = draft.name;
  showIcon();
  setIconPicker(false);
  $<HTMLInputElement>("va_use_when").value = draft.use_when ?? "";
  showUseWhen();
  $<HTMLInputElement>("va_test_text").value = sampleFor(draft.template);
  heldTrigger = null;
  typedKey = "";
  showTrigger();
  $<HTMLInputElement>("va_enabled").checked = draft.enabled;
  $<HTMLElement>("va_off_note").textContent = "";
  flashSaved("");
  $<HTMLElement>("va_delete").hidden = !a;
  setAddMenu(false);
  refuse();
  nameChecked = !!a;
  sel = TRIGGER_NODE;
  pristine = JSON.stringify(draft);
  shown = [];
  source = "typed";
  testing = false;
  announce("");
  drawGraph();
  showInspector();
  kindStash.clear();
  hadBody.clear();
  keepFields();
  showEditor(true);
  $<HTMLInputElement>("va_name").focus();
}

/** The editor in place of the list (or back), at the top of the page. */
function showEditor(on: boolean): void {
  $<HTMLElement>("va_home").hidden = on;
  $<HTMLElement>("va_editor").hidden = !on;
  $<HTMLElement>("va_editor").closest(".lw-main")?.scrollTo(0, 0);
  if (!on) {
    stopRecording();
    $<HTMLElement>("va_new").focus();
  }
}

function changed(): boolean {
  return !sameJson(pristine, draft) || typedKey !== "";
}

/** ← Plugins or Esc: back to the list, asking first when that loses changes. */
async function closeEditor(): Promise<void> {
  if (changed() && !(await askDialog("va_discard", "va_discard_ok", "va_discard_cancel"))) return;
  showEditor(false);
}

/** The selected output becomes `kind`; its URL, body or path from before a
 *  switch away comes back. */
function switchKind(kind: string): void {
  const s = selStep();
  if (!s) return;
  const kept = { ...kindStash.get(sel), ...(s.url !== undefined ? { url: s.url, body: s.body, key_header: s.key_header } : {}), ...(s.path !== undefined ? { path: s.path } : {}) };
  kindStash.set(sel, kept);
  edit({ kind, ...(kind === "webhook" ? { url: kept.url ?? "", ...(kept.body ? { body: kept.body } : {}), ...(kept.key_header ? { key_header: kept.key_header } : {}) } : kind === "script" ? { path: kept.path ?? "" } : {}) });
  showInspector();
}

/** "Preview": the fields the selected AI step reads out of the sample text. */
async function previewAi(): Promise<void> {
  const ai = selStep();
  const out = $<HTMLElement>("va_ai_out");
  const btn = $<HTMLButtonElement>("va_ai_try");
  if (ai?.kind !== "interpret") return;
  const fields = ai.fields ?? [];
  out.hidden = false;
  out.classList.remove("err");
  if (!fields.length) {
    out.textContent = "List at least one field.";
    return;
  }
  out.textContent = "Reading…";
  btn.disabled = true;
  try {
    const f = await invoke<Record<string, string | null>>("voice_action_try", {
      prompt: ai.prompt ?? "",
      fields: fields.map((x) => ({ name: x.name, hint: x.hint ?? "" })),
      text: $<HTMLInputElement>("va_ai_sample").value,
    });
    out.textContent = JSON.stringify(f, null, 2);
  } catch (e) {
    out.textContent = String(e);
    out.classList.add("err");
  } finally {
    btn.disabled = false;
  }
}

let savedTimer = 0;
/** The small "Saved" (or `text`) beside Save, gone after a few seconds. */
function flashSaved(text = "Saved"): void {
  const s = $<HTMLElement>("va_saved");
  // The title holds the full text when the slot cuts it.
  s.textContent = s.title = text;
  clearTimeout(savedTimer);
  savedTimer = setTimeout(() => (s.textContent = s.title = ""), 3000);
}

/** Say the name is missing, and go to it. */
function askName(): void {
  nameChecked = true;
  drawGraph();
  $<HTMLInputElement>("va_name").focus();
}

/** Save keeps the editor open (D139): what was saved becomes the draft
 *  as opened, so a Test run or the next Save starts from it. */
async function saveEditor(): Promise<void> {
  if (!draft.name.trim()) return askName();
  const { action: a, note } = forSave(ensureLayout(tidyAction(draft)));
  const key = keyTyped(a);
  const broken = draftProblem(a) ?? keyProblem(a);
  if (broken) {
    refuse(broken);
    return;
  }
  const stale = staleEdit(openedAs, current().items, editing);
  if (stale) {
    refuse(stale);
    return;
  }
  const isNew = !editing;
  const problem = await saveFrom(
    (items) => (items.some((x) => x.id === a.id) ? items.map((x) => (x.id === a.id ? a : x)) : [...items, a]),
    isNew ? `Added ${a.name}` : "Saved",
  );
  if (problem) {
    refuse(problem);
    return;
  }
  // After the plugin: a save that fails leaves the old key.
  let noKey = "";
  if (key !== null) {
    try {
      await invoke<KeyState>("webhook_key_set", { id: a.id, url: webhookOf(a)?.url ?? "", value: key });
    } catch (e) {
      noKey = `Saved without the key: ${String(e)}`;
    }
  }
  if (!noKey) typedKey = "";
  $<HTMLInputElement>("va_key").value = typedKey;
  editing = a.id;
  openedAs = JSON.stringify(a);
  draft = structuredClone(a);
  pristine = JSON.stringify(draft);
  keepFields();
  $<HTMLElement>("va_title").textContent = "Edit plugin";
  $<HTMLElement>("va_delete").hidden = false;
  $<HTMLInputElement>("va_enabled").checked = a.enabled;
  $<HTMLElement>("va_off_note").textContent = note;
  refuse(noKey);
  if (!noKey) flashSaved();
  drawGraph();
  void showKeyState();
}

async function deleteEditing(): Promise<void> {
  const gone = current().items.find((x) => x.id === editing);
  $<HTMLElement>("va_del_text").textContent = `${gone?.name || "This plugin"} and its shortcut are removed. This can't be undone.`;
  if (!(await askDialog("va_del_dlg", "va_del_ok", "va_del_cancel"))) return;
  const problem = await saveFrom((items) => items.filter((x) => x.id !== editing), `Deleted ${gone?.name ?? ""}`.trim());
  if (problem) {
    refuse(problem);
    return;
  }
  showEditor(false);
}

// ------------------------------------------------------------ test run

/** The last test's results, shown as badges on the graph. */
let shown: StepResult[] = [];
/** Who ran the shown results (the backend says, never guessed). */
let source: RunSource = "typed";
/** A run or retry is out: its buttons wait for the report (a second click
 *  would send again). */
let testing = false;

function stepName(id: string): string {
  const s = draft.steps.find((x) => x.id === id);
  return s ? stepLabel(s) : id;
}

/** The text the result strip's Copy copies. */
let copyText = "";

/** The result strip: a failure goes to the alert, else the status; Copy
 *  when there is text it would paste. */
function announce(text: string, failed = false, copy: string | null = null): void {
  $<HTMLElement>("va_test_status").textContent = failed ? "" : text;
  $<HTMLElement>("va_test_err").textContent = failed ? text : "";
  copyText = copy ?? "";
  $<HTMLElement>("va_test_copy").hidden = !copyText;
  $<HTMLElement>("va_test_copy").textContent = "Copy";
}

/** Why Test can't run now: it runs the draft as it is (D139), so only a
 *  draft core would refuse waits. */
function untestable(): string {
  return draftProblem(tidyAction(draft), nameChecked) ?? "";
}

function setTesting(on: boolean): void {
  testing = on;
  const why = untestable();
  const b = $<HTMLButtonElement>("va_test");
  b.disabled = on || !!why;
  $<HTMLElement>("va_test_why").textContent = why;
  b.textContent = on ? "Testing…" : "Test run";
  const r = document.getElementById("va_retry") as HTMLButtonElement | null;
  if (r) r.disabled = on || !!why;
}

function details(label: string, text: string, open = false): HTMLElement {
  const d = el("details");
  d.open = open;
  d.append(el("summary", "", label), el("pre", "lw-mono", pretty(text)));
  return d;
}

/** The panel's "Last test" for the selected node, with Retry for a step;
 *  `openOutput` right after a run. */
function showResult(openOutput = false): void {
  const badge = badges().get(sel);
  const r = shown.find((s) => resultNode(s) === sel);
  $<HTMLElement>("va_result").hidden = !badge;
  if (!badge) return;
  const body: HTMLElement[] = [el("p", "lw-tf-hint", badge.text)];
  if (r?.error) body.push(el("p", "lw-tf-err", r.error));
  if (r?.output) body.push(details("Output", r.output, openOutput));
  if (r) body.push(details("Input", r.input));
  if (r?.id) {
    const dry = $<HTMLInputElement>("va_test_dry").checked;
    const b = el("button", "fl-btn fl-btn-secondary fl-btn-sm", dry ? "Retry this step" : "Retry this step: sends again");
    b.type = "button";
    b.id = "va_retry";
    b.disabled = testing || !!untestable();
    b.title = dry ? "Dry run: nothing is sent" : "Not a dry run: a webhook or script step really sends or runs again";
    const id = r.id;
    b.addEventListener("click", () => void runTest(id));
    body.push(b);
  }
  $<HTMLElement>("va_result_body").replaceChildren(...body);
}

/** Test the draft on the sample (`step` null), or retry one step on what
 *  the earlier steps gave it. */
async function runTest(step: string | null): Promise<void> {
  if (!draft.name.trim()) return askName();
  if (testing || untestable()) return;
  const text = step ? retryInput(shown, step) : $<HTMLInputElement>("va_test_text").value;
  if (text === null) return;
  const action = ensureLayout(tidyAction(draft));
  const problem = keyProblem(action);
  if (problem) return announce(problem, true);
  announce(step ? `Retrying ${stepName(step)}…` : "Testing…");
  if (!step) {
    shown = [];
    drawGraph();
    showInspector();
  }
  setTesting(true);
  try {
    await invoke("voice_action_test", { action, text, dryRun: $<HTMLInputElement>("va_test_dry").checked, step, key: keyTyped(action) });
  } catch (e) {
    setTesting(false);
    announce(`Test failed: ${String(e)}`, true);
  }
}

// "Press keys": the keyboard hook records the chord (lib/keycapture.ts).
let recording = false;

function showRecording(on: boolean): void {
  recording = on;
  const input = $<HTMLInputElement>("va_chord");
  input.placeholder = on ? RECORDING_TEXT : "Press keys…";
  input.classList.toggle("is-recording", on);
  $<HTMLButtonElement>("va_chord_rec").textContent = on ? "Stop" : "Press keys";
}

function setChord(chord: string): void {
  draft = { ...draft, trigger: { ...draft.trigger, chord } };
  $<HTMLElement>("va_off_note").textContent = "";
  drawGraph();
}

async function recordChord(): Promise<void> {
  const input = $<HTMLInputElement>("va_chord");
  if (recording) {
    showRecording(false);
    stopCapture();
    return;
  }
  const before = input.value;
  input.value = "";
  showRecording(true);
  const r = await captureChord();
  if (!recording) {
    input.value ||= before;
    return;
  }
  showRecording(false);
  if ("chord" in r) {
    input.value = r.chord;
  } else {
    input.value = before;
    if (r.message) refuse(r.message);
  }
  setChord(input.value);
}

function stopRecording(): void {
  if (!recording) return;
  showRecording(false);
  stopCapture();
}

/** `id`'s `type` events call `then` with the element. */
function listen<T extends HTMLElement>(id: string, type: string, then: (e: T) => void): void {
  const t = $<T>(id);
  t.addEventListener(type, () => then(t));
}

/** The answer bubble is on the bar (`dictation:status` "answer"), and
 *  when it last went away. */
let bubbleUp = false;
let bubbleDownAt = 0;
/** Esc's keydown and the bar's status race: an Esc this soon after the
 *  bubble went away is the one that closed it. */
const BUBBLE_ESC_MS = 500;

/** What Esc in the editor closes: a bubble that is up (or just closed by
 *  this Esc) and nothing else, else the Add step menu, else the editor. */
export function escTarget(menuOpen: boolean, bubble: boolean, sinceBubbleMs: number): "bubble" | "menu" | "editor" {
  if (bubble || sinceBubbleMs < BUBBLE_ESC_MS) return "bubble";
  return menuOpen ? "menu" : "editor";
}

export const pluginsPage: Page = {
  id: "plugins",
  area: "main",
  template: TEMPLATE,
  init(): void {
    initPicker((start) => open(null, start));
    prefsStore.subscribe(render);
    listen("va_test", "click", () => void runTest(null));
    listen("va_test_dry", "change", () => showResult());
    void onEvent<{ id: string; steps: StepResult[]; retry: boolean; source: RunSource }>("voice-action:steps", (e) => {
      const { id, steps, retry } = e.payload;
      if (id !== draft.id || $<HTMLElement>("va_editor").hidden) return;
      if (!retry) source = e.payload.source;
      shown = mergeSteps(shown, steps, retry);
      // A held shortcut's report doesn't end a typed run still out.
      if (e.payload.source === "typed") setTesting(false);
      const r = runResult(draft, steps, stepName);
      announce(r.text, !r.ok, r.copy);
      // A typed run opens its last step's output (a failed run stops there);
      // a held shortcut's run leaves the selection alone.
      const last = steps.length ? resultNode(steps[steps.length - 1]) : "";
      const jump = !retry && e.payload.source === "typed" && (last === TRIGGER_NODE || draft.steps.some((s) => s.id === last));
      if (jump) sel = last;
      drawGraph();
      showInspector(jump);
    });
    listen("va_new", "click", openPicker);
    listen("va_export", "click", () => void exportPlugins());
    listen("va_import", "click", () => void importPlugins());
    listen("va_server", "click", () => void openServer());
    arrowKeys($<HTMLElement>("va_server_rows"));
    listen("va_save", "click", () => void saveEditor());
    listen<HTMLButtonElement>("va_test_copy", "click", (b) => {
      invoke("clipboard_copy", { text: copyText }).then(
        () => (b.textContent = "Copied"),
        (e) => announce(String(e), true),
      );
    });
    listen("va_back", "click", () => void closeEditor());
    // The bar's state: a test's answer bubble takes Esc (D139).
    void onEvent<{ state: string }>("dictation:status", (e) => {
      const up = e.payload.state === "answer";
      if (bubbleUp && !up) bubbleDownAt = Date.now();
      bubbleUp = up;
    });
    // Esc (wherever focus is, while the editor is on screen and no dialog
    // is open): only closes a bubble that is up; else the Add step menu
    // first; then the editor, asking first when that loses changes.
    document.addEventListener("keydown", (e) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      if (router.active() !== "plugins" || $<HTMLElement>("va_editor").hidden || document.querySelector("dialog[open]")) return;
      e.preventDefault();
      if (!$<HTMLElement>("va_icon_picker").hidden) {
        setIconPicker(false);
        $<HTMLElement>("va_icon").focus();
        return;
      }
      const to = escTarget(!$<HTMLElement>("va_add_menu").hidden, bubbleUp, Date.now() - bubbleDownAt);
      if (to === "bubble") return; // the shortcut hook closes it
      if (to === "menu") {
        setAddMenu(false);
        $<HTMLElement>("va_add").focus();
      } else void closeEditor();
    });
    listen("va_delete", "click", () => void deleteEditing());
    // Leaving the page keeps the draft (it is there on coming back), but
    // not a chord recording.
    router.onNavigate((id, prev) => {
      if (prev === "plugins" && id !== "plugins") stopRecording();
      if (id !== "plugins") return;
      void loadRuns();
      void refreshServer();
    });
    void onEvent("meetings:changed", () => {
      if (router.active() === "plugins") void loadRuns();
    });
    // Settings → Shortcuts' Edit → on a plugin's row.
    document.addEventListener("click", (e) => {
      const id = (e.target as HTMLElement).closest<HTMLElement>("[data-edit-plugin]")?.dataset.editPlugin;
      if (!id) return;
      router.go("plugins");
      // An open draft with changes stays: opening another plugin would lose them.
      if ($<HTMLElement>("va_editor").hidden || !changed()) open(id);
      else if (id !== draft.id) flashSaved(`Finish or discard ${draft.name || "this plugin"} first`);
    });
    listen("va_chord_rec", "click", () => void recordChord());
    listen("va_ai_try", "click", () => void previewAi());
    listen("va_path_pick", "click", () => void pickScript());
    $<HTMLElement>("va_setup").addEventListener("click", (e) => {
      const b = (e.target as HTMLElement).closest<HTMLButtonElement>("button[data-setup]");
      if (b) void setupAction(b);
    });
    $<HTMLElement>("va_setup").addEventListener("input", (e) => {
      const i = e.target as HTMLInputElement;
      if (i.type === "password") secretButton(i);
    });
    $<HTMLElement>("va_setup").addEventListener("change", (e) => {
      const i = e.target as HTMLInputElement;
      if (i.type !== "password" && i.dataset.env) setEnv(i.dataset.env, i.value);
    });
    listen("va_add", "click", () => setAddMenu($<HTMLElement>("va_add_menu").hidden));
    for (const b of $<HTMLElement>("va_add_menu").querySelectorAll<HTMLButtonElement>("button")) {
      b.addEventListener("click", () => add(b.dataset.kind as NewStep));
    }
    // Up/Down move between the menu's choices.
    $<HTMLElement>("va_add_menu").addEventListener("keydown", (e) => {
      if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
      e.preventDefault();
      const bs = [...$<HTMLElement>("va_add_menu").querySelectorAll<HTMLButtonElement>("button:not([hidden])")];
      const i = bs.indexOf(document.activeElement as HTMLButtonElement);
      bs[(i + (e.key === "ArrowDown" ? 1 : bs.length - 1)) % bs.length].focus();
    });
    listen("va_notice_ok", "click", () => {
      void writes.run(async () => {
        try {
          await prefsStore.save({ plugins_notice: null });
        } catch (e) {
          say(String(e), false);
        }
      });
    });
    listen<HTMLInputElement>("va_name", "input", (t) => {
      draft = { ...draft, name: t.value };
      showUseWhen();
      drawGraph();
    });
    listen<HTMLInputElement>("va_name", "blur", (t) => {
      if (t.value.trim() || nameChecked) return;
      nameChecked = true;
      drawGraph();
    });
    listen("va_icon", "click", () => setIconPicker($<HTMLElement>("va_icon_picker").hidden));
    listen<HTMLInputElement>("va_icon_search", "input", () => drawIcons());
    $<HTMLElement>("va_icon_grid").addEventListener("click", (e) => {
      const b = (e.target as HTMLElement).closest<HTMLButtonElement>("button");
      if (b) pickIcon(b.dataset.icon ?? "");
    });
    listen<HTMLInputElement>("va_use_when", "input", (t) => {
      // Not saved when empty, as the backend writes it.
      const { use_when: _, ...rest } = draft;
      draft = t.value.trim() ? { ...rest, use_when: t.value } : rest;
      showUseWhen();
    });
    listen<HTMLInputElement>("va_chord", "input", (t) => {
      stopRecording();
      setChord(t.value);
    });
    listen<HTMLInputElement>("va_enabled", "change", (t) => {
      draft = { ...draft, enabled: t.checked };
      $<HTMLElement>("va_off_note").textContent = "";
      drawGraph();
    });
    listen<HTMLTextAreaElement>("va_ai_prompt", "input", (t) => edit({ prompt: t.value }));
    listen<HTMLTextAreaElement>("va_ai_fields", "input", (t) => edit({ fields: parseFields(t.value, keptFields.get(sel)) }));
    listen<HTMLInputElement>("va_url", "input", (t) => edit({ url: t.value }));
    listen<HTMLInputElement>("va_key_header", "input", (t) => {
      // Not saved when empty, as the backend writes it.
      const { key_header: _, ...rest } = selStep()!;
      const s = t.value.trim() ? { ...rest, key_header: t.value.trim() } : rest;
      draft = { ...draft, steps: draft.steps.map((x) => (x.id === sel ? s : x)) };
      drawGraph();
    });
    listen<HTMLInputElement>("va_key", "input", (t) => (typedKey = t.value));
    listen("va_url", "change", () => void showKeyState());
    listen<HTMLTextAreaElement>("va_body", "input", (t) => {
      // Not saved when empty, as the backend writes it.
      const { body: _, ...rest } = selStep()!;
      const s = t.value.trim() ? { ...rest, body: t.value } : rest;
      draft = { ...draft, steps: draft.steps.map((x) => (x.id === sel ? s : x)) };
      drawGraph();
    });
    listen<HTMLSelectElement>("va_kind", "change", (t) => switchKind(t.value));
    listen<HTMLSelectElement>("va_trigger", "change", (t) => switchTrigger(t.value));
    listen("va_step_del", "click", () => {
      kindStash.delete(sel);
      keptFields.delete(sel);
      draft = removeStep(draft, sel);
      select(TRIGGER_NODE);
      $<HTMLElement>("va_graph").querySelector<HTMLElement>(`[data-key="${CSS.escape(`${draft.id}/${TRIGGER_NODE}`)}"]`)?.focus();
    });
    $<HTMLElement>("va_next").addEventListener("change", (e) => toggleEdge(e.target as HTMLInputElement));
    const p = prefsStore.get();
    if (p) render(p);
  },
};

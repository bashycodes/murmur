// Plugins (a main page; the code keeps its old voice_action names): the
// saved plugins (a list, each with its graph) and the editor. Everything is
// `prefs.voice_actions` (src/voice_actions.rs), saved through prefsStore;
// the model and the editor's pure commands are lib/voice-actions.ts.
//
// Each list row shows the plugin as a graph (`graphView`): the trigger and
// Speech to text (fixed, never stored), then the steps and their edges. A
// step can be moved there (drag, or focus it and use the arrow keys); its
// new integer {x, y} is saved to `layout`.
//
// The editor is the same graph, editable: "+ Add step" adds the AI step or
// the output (one of each at most), a selected node's fields and edges
// ("Goes to") are in the inspector beside it, and Save stores the whole
// plugin. Any shape core accepts opens here.
//
// "Test" runs the saved plugin (`voice_action_test`, src/action_run.rs) on a
// typed sample; holding its shortcut and speaking reports too. Each step's
// result is a badge on its node (lib/action-test.ts), and the panel shows
// the selected node's result and "Retry this step".

import { pickPath } from "../features/models.js";
import { $, askDialog, el, svg } from "../lib/dom.js";
import {
  mergeSteps,
  nodeBadges,
  pretty,
  resultNode,
  retryInput,
  runSummary,
  type Badge,
  type RunSource,
  type StepResult,
} from "../lib/action-test.js";
import { invoke, onEvent } from "../lib/ipc.js";
import { captureChord, RECORDING_TEXT, stopCapture } from "../lib/keycapture.js";
import { prefsStore, type Prefs } from "../lib/prefs-store.js";
import type { Page } from "../lib/router.js";
import { Serial } from "../lib/serial.js";
import { GALLERY, galleryFull, initGallery } from "./settings/voice-action-gallery.js";
import {
  actionStatus,
  addStep,
  blankAction,
  connect,
  disconnect,
  draftProblem,
  edgeChoices,
  editStep,
  ensureLayout,
  FIXED,
  fieldsText,
  fromLinear,
  graphEdges,
  isSinkKind,
  layoutPoint,
  layoutSaver,
  MAX_ACTIONS,
  MAX_NAME,
  moveTo,
  newActionId,
  nodeAria,
  NODE_H,
  NODE_W,
  parseFields,
  removeStep,
  stepLabel,
  STT_NODE,
  summary,
  tidyAction,
  TRIGGER_NODE,
  triggerLabel,
  type ActionStep,
  type Linear,
  type NewStep,
  type Point,
  type VoiceAction,
  type VoiceActions,
} from "../lib/voice-actions.js";

const SINKS = `<option value="paste">Paste where you are</option><option value="webhook">Webhook</option><option value="script">Script or program</option>`;

const SCRIPT_FILES = [
  { name: "Python script", pattern: "*.py" },
  { name: "Programs and scripts", pattern: "*.exe;*.py;*.ps1;*.js;*.bat;*.cmd" },
  { name: "All files", pattern: "*.*" },
];

const TEMPLATE = `
<div class="lw-page">
<div class="lw-page-head"><h1 class="fl-page-title">Plugins</h1></div>
<p class="lw-intro">Hold a plugin's shortcut, speak and let go: the cleaned-up dictation goes where the plugin says, instead of (or as well as) being pasted.</p>
<section class="lw-section">
  <div class="fl-group" id="va_list"></div>
  <p class="fl-help lw-group-help"><span id="va_status" role="status"></span></p>
  <button type="button" class="fl-btn fl-btn-primary fl-btn-sm" id="va_new">New plugin</button>
</section>
${GALLERY}

<dialog id="va_dlg" class="fl-dialog lw-tf-dialog lw-pge-dialog" aria-labelledby="va_title">
  <h3 id="va_title">New plugin</h3>
  <div class="lw-pge">
    <div class="lw-pge-canvas">
      <div id="va_graph"></div>
      <div class="lw-pge-tools">
        <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="va_add" aria-expanded="false" aria-controls="va_add_menu">+ Add step</button>
        <div class="lw-pge-menu" id="va_add_menu" role="group" aria-label="Add a step" hidden>
          <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" data-kind="interpret">AI reads fields</button>
          <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" data-kind="paste">Output: paste</button>
          <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" data-kind="webhook">Output: webhook</button>
          <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" data-kind="script">Output: script</button>
        </div>
      </div>
      <p class="lw-tf-hint">Select a box to edit it in the panel. Drag a step, or use the arrow keys, to move it.</p>
      <div class="lw-pge-test" role="group" aria-label="Test the saved plugin">
        <textarea class="fl-input" id="va_test_text" rows="2" aria-label="Sample to test with">remind me to water the plants tomorrow morning</textarea>
        <label><input type="checkbox" id="va_test_dry" checked /> Dry run</label>
        <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="va_test" aria-describedby="va_test_why va_test_hint">Test</button>
      </div>
      <p class="lw-tf-hint" id="va_test_why"></p>
      <p class="lw-tf-hint" id="va_test_hint">Tests the saved plugin on the sample, or hold its shortcut and speak; each box shows how its step went. Dry run asks the AI but sends, runs or pastes nothing; a typed test never pastes.</p>
      <p class="lw-tf-hint" id="va_test_status" role="status" aria-live="polite"></p>
      <p class="lw-tf-err" id="va_test_err" role="alert"></p>
    </div>
    <aside class="lw-pge-insp" aria-labelledby="va_insp_title">
      <h4 id="va_insp_title">Plugin</h4>
      <div id="va_insp_plugin" class="lw-pge-sect">
        <label class="lw-tf-field"><span>Name</span>
          <input class="fl-input" id="va_name" maxlength="${MAX_NAME}" placeholder="Send to my notes" /></label>
        <div class="lw-tf-field"><label for="va_chord">Trigger: hold these keys</label>
          <span class="lw-tf-keyrow"><input class="fl-input" id="va_chord" placeholder="Ctrl+Alt+W" spellcheck="false" />
          <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="va_chord_rec">Press keys</button></span></div>
        <label class="lw-tf-field"><span><input type="checkbox" id="va_enabled" /> On</span></label>
      </div>
      <p class="lw-tf-hint" id="va_stt_hint">The dictation, cleaned up as usual. The steps it goes to get it first.</p>
      <label class="lw-tf-field" id="va_kind_row"><span>Send to</span>
        <select class="fl-select" id="va_kind">${SINKS}</select></label>
      <div id="va_ai_card" class="lw-pge-sect">
        <label class="lw-tf-field"><span>What it is</span>
          <textarea class="fl-input" id="va_ai_prompt" rows="2" placeholder="A task for my to-do list."></textarea></label>
        <label class="lw-tf-field"><span>Fields, one per line (name: what it looks like)</span>
          <textarea class="fl-input lw-mono-input" id="va_ai_fields" rows="3" spellcheck="false" placeholder="title&#10;due: YYYY-MM-DD or null"></textarea></label>
        <p class="lw-tf-hint">The AI engine for commands and transforms reads the fields out of the cleaned text; they are sent as <code>fields</code> next to the text. If it can't, nothing is sent and the text stays in History.</p>
        <div class="lw-tf-field"><label for="va_ai_sample">Preview with</label>
          <span class="lw-tf-keyrow"><input class="fl-input" id="va_ai_sample" value="remind me to water the plants tomorrow morning" />
          <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="va_ai_try">Preview</button></span></div>
        <pre class="lw-mono" id="va_ai_out" aria-live="polite" hidden></pre>
      </div>
      <div id="va_hook_card" class="lw-pge-sect">
        <label class="lw-tf-field"><span>Webhook URL</span>
          <input class="fl-input lw-mono-input" id="va_url" spellcheck="false" placeholder="https://hooks.example.com/…" /></label>
        <p class="lw-tf-hint">A webhook gets the cleaned text, the raw transcript, the app you were in and the time, as JSON. https:// or http://; with http:// it crosses the network unencrypted.</p>
      </div>
      <div id="va_script_card" class="lw-pge-sect">
        <div class="lw-tf-field"><label for="va_path">Script</label>
          <span class="lw-tf-keyrow"><input class="fl-input lw-mono-input" id="va_path" readonly placeholder="No file chosen" />
          <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="va_path_pick">Browse</button></span></div>
        <div class="lw-tf-hint"><p>Runs with your permissions. It gets the dictation as JSON (text, raw, app, time) on its input, never as arguments; the first line it prints shows on the bar (its first error line if it fails). Stopped after 10 s. Keep keys in environment variables. For example, in Python:</p>
          <pre class="lw-mono">import json, sys
d = json.load(sys.stdin)
print("Got", len(d["text"].split()), "words")</pre></div>
      </div>
      <p class="lw-tf-hint" id="va_paste_hint">Pastes the text where you are, as a dictation does.</p>
      <p class="lw-tf-hint" id="va_unknown_hint">A newer version of the app made this step. You can connect, move or delete it here, but it only runs there.</p>
      <fieldset class="lw-pge-next" id="va_next_box"><legend>Goes to</legend><div id="va_next"></div></fieldset>
      <p class="lw-tf-hint" id="va_last_hint">The output is the last step: nothing comes after it.</p>
      <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="va_step_del">Delete step</button>
      <section class="lw-pge-sect" id="va_result" aria-labelledby="va_result_title">
        <h4 id="va_result_title">Last test</h4>
        <div id="va_result_body"></div>
      </section>
    </aside>
  </div>
  <p class="lw-tf-hint" id="va_line" aria-live="polite"></p>
  <p class="lw-tf-err" id="va_err" role="alert"></p>
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-destructive lw-tf-del" id="va_delete">Delete</button>
    <button type="button" class="fl-btn fl-btn-secondary" id="va_cancel">Cancel</button>
    <button type="button" class="fl-btn fl-btn-primary" id="va_save">Save</button>
  </div>
</dialog>

<dialog id="va_discard" class="fl-dialog" aria-labelledby="va_discard_title">
  <h3 id="va_discard_title">Discard your changes?</h3>
  <p>The changes to this plugin are not saved.</p>
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-secondary" id="va_discard_cancel">Keep editing</button>
    <button type="button" class="fl-btn fl-btn-destructive" id="va_discard_ok">Discard</button>
  </div>
</dialog>
</div>`;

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
  return combo
    .split("+")
    .map((k) => k.trim())
    .filter(Boolean)
    .map((k) => el("kbd", "fl-kbd", k));
}

function listRow(a: VoiceAction): HTMLElement {
  const r = el("div", "fl-row");
  const text = el("div", "fl-row-text");
  text.append(el("div", "fl-row-title", a.name), el("div", "fl-row-desc", summary(a)));
  const ctl = el("div", "fl-row-control");
  const k = el("span", "fl-kbd-group");
  const ks = keys(a.trigger.chord ?? "");
  k.replaceChildren(...(ks.length ? ks : [el("span", "fl-kbd-text", "No shortcut")]));
  const on = el("input", "fl-toggle");
  on.type = "checkbox";
  on.setAttribute("role", "switch");
  on.setAttribute("aria-label", `${a.name} on`);
  on.checked = a.enabled;
  on.addEventListener("change", () => {
    const checked = on.checked;
    void saveFrom(
      (items) => items.map((x) => (x.id === a.id ? { ...x, enabled: checked } : x)),
      checked ? `${a.name} is on` : `${a.name} is off`,
    );
  });
  const edit = el("button", "fl-btn fl-btn-secondary fl-btn-sm", "Edit");
  edit.type = "button";
  edit.addEventListener("click", () => open(a.id));
  ctl.append(k, edit, on);
  r.append(text, ctl);
  return r;
}

// ------------------------------------------------------------ graph view

/** Room around the nodes inside the canvas. */
const PAD = 16;
/** The node to focus again after a save re-renders the list (`action/step`). */
let refocus = "";
const ARROWS: Record<string, Point> = {
  ArrowLeft: { x: -1, y: 0 },
  ArrowRight: { x: 1, y: 0 },
  ArrowUp: { x: 0, y: -1 },
  ArrowDown: { x: 0, y: 1 },
};

/** Layout saves, one at a time, each from what the one before saved. */
const saveLayout = layoutSaver(
  () => current().items,
  (items) => save(items, "Layout saved"),
  writes,
);

/** Save step `step`'s new position in action `id`'s layout (if it moved). */
function moveStep(id: string, step: string, p: Point): void {
  refocus = `${id}/${step}`;
  void saveLayout(id, step, p);
}

/** Drag `n` with the pointer: `to` gets each integer position (never
 *  negative), `done` the last one when the button is let go. */
function dragNode(n: HTMLElement, at: () => Point, to: (p: Point) => void, done: (p: Point) => void): void {
  n.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    const from = at();
    const [sx, sy] = [e.clientX, e.clientY];
    let last = from;
    n.setPointerCapture(e.pointerId);
    n.classList.add("is-dragging");
    const move = (m: PointerEvent): void => {
      last = { x: Math.max(0, Math.round(from.x + m.clientX - sx)), y: Math.max(0, Math.round(from.y + m.clientY - sy)) };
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

interface GraphOpts {
  /** A step was let go at `p` (drag, or an arrow key let go). */
  move: (step: string, p: Point) => void;
  /** The editor: the selected node, and what selects one. */
  selected?: string;
  select?: (id: string) => void;
  /** The editor's last test: a badge per node that has a result. */
  badges?: Map<string, Badge>;
}

/** `a` as a graph: HTML nodes over one SVG layer for the edges; the box
 *  scrolls to pan (no zoom). */
function graphView(a: VoiceAction, o: GraphOpts): HTMLElement {
  const laid = ensureLayout(a);
  const pos = new Map<string, Point>(Object.entries(FIXED).map(([k, p]) => [k, { ...p }]));
  for (const s of laid.steps) pos.set(s.id, layoutPoint(laid.layout?.[s.id]) ?? { x: 0, y: 0 });
  const box = el("div", "lw-pg");
  box.setAttribute("role", "group");
  box.setAttribute("aria-label", `${a.name || "New plugin"}: steps`);
  const plane = el("div", "lw-pg-plane");
  const lines = svg("svg", { class: "lw-pg-edges", "aria-hidden": "true" });
  const nodes = new Map<string, HTMLElement>();
  const edges = graphEdges(a);

  const draw = (): void => {
    const all = [...pos.values()];
    const w = Math.max(...all.map((p) => p.x)) + NODE_W + 2 * PAD;
    const h = Math.max(...all.map((p) => p.y)) + NODE_H + 2 * PAD;
    plane.style.width = `${w}px`;
    plane.style.height = `${h}px`;
    lines.setAttribute("width", String(w));
    lines.setAttribute("height", String(h));
    for (const [id, n] of nodes) {
      const p = pos.get(id)!;
      n.style.left = `${p.x + PAD}px`;
      n.style.top = `${p.y + PAD}px`;
    }
    lines.replaceChildren(
      ...edges.map(([f, t]) => {
        const p = pos.get(f)!;
        const q = pos.get(t)!;
        const [x1, y1, x2, y2] = [p.x + NODE_W + PAD, p.y + NODE_H / 2 + PAD, q.x + PAD, q.y + NODE_H / 2 + PAD];
        const c = Math.max(40, Math.abs(x2 - x1) / 2);
        return svg("path", { d: `M${x1} ${y1} C${x1 + c} ${y1} ${x2 - c} ${y2} ${x2} ${y2}` });
      }),
    );
  };

  const node = (id: string, text: string, label: string): HTMLElement => {
    const n = el("div", "lw-pg-node", text);
    n.tabIndex = 0;
    n.dataset.key = `${a.id}/${id}`;
    const sel = o.select ? id === o.selected : undefined;
    const b = o.badges?.get(id);
    if (b) {
      const t = el("span", `lw-pg-badge ${b.ok === null ? "" : b.ok ? "is-ok" : "is-fail"}`, b.text);
      t.title = b.text;
      n.append(t);
    }
    // The badge in words too: a role=img/button node reads only its label.
    for (const [k, v] of Object.entries(nodeAria(id, b ? `${label}. Test: ${b.text}` : label, sel))) n.setAttribute(k, v);
    n.classList.toggle("is-selected", !!sel);
    if (o.select) {
      const pick = o.select;
      n.addEventListener("click", () => pick(id));
      n.addEventListener("keydown", (e) => {
        if (e.key !== "Enter" && e.key !== " ") return;
        e.preventDefault();
        pick(id);
      });
    }
    nodes.set(id, n);
    plane.append(n);
    return n;
  };
  node(TRIGGER_NODE, triggerLabel(a), `Trigger: ${triggerLabel(a)}`).classList.add("is-fixed");
  node(STT_NODE, "Speech to text", "Speech to text").classList.add("is-fixed");
  const how = o.select ? "Enter selects it; drag it, or use the arrow keys, to move it." : "Drag it, or use the arrow keys, to move it.";
  for (const s of laid.steps) {
    const n = node(s.id, stepLabel(s), `${stepLabel(s)}. ${how}`);
    n.classList.add("is-step");
    dragNode(
      n,
      () => pos.get(s.id)!,
      (p) => {
        pos.set(s.id, p);
        draw();
      },
      (p) => o.move(s.id, p),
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
  box.append(plane);
  return box;
}

function render(p: Prefs): void {
  const items = (p.voice_actions ?? EMPTY).items;
  const list = $<HTMLElement>("va_list");
  list.replaceChildren(
    ...(items.length
      ? items.flatMap((a) => [listRow(a), graphView(a, { move: (step, at) => moveStep(a.id, step, at) })])
      : [el("div", "fl-row", "No plugins yet. Make one to send a dictation to a webhook or a script, or to paste and send it at once.")]),
  );
  const full = items.length >= MAX_ACTIONS;
  const nb = $<HTMLButtonElement>("va_new");
  nb.disabled = full;
  nb.title = full ? `At most ${MAX_ACTIONS} plugins` : "";
  galleryFull(full);
  const back = refocus ? list.querySelector<HTMLElement>(`[data-key="${CSS.escape(refocus)}"]`) : null;
  refocus = "";
  back?.focus();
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
/** Each output step's URL and path from before a kind switch, so switching
 *  back while the dialog is open brings them back (never saved). */
const kindStash = new Map<string, { url?: string; path?: string }>();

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
      badges: nodeBadges(shown, source),
      move: (step, p) => {
        draft = moveTo(draft, step, p) ?? draft;
        setTesting(testing);
      },
    }),
  );
  if (had) box.querySelector<HTMLElement>(`[data-key="${CSS.escape(had)}"]`)?.focus();
  // A draft may break core's rules while it is being built; Save waits.
  const problem = draftProblem(tidyAction(draft));
  const line = $<HTMLElement>("va_line");
  line.textContent = problem ?? actionStatus(draft).text;
  line.classList.toggle("err", !!problem);
  $<HTMLButtonElement>("va_save").disabled = !!problem;
  setTesting(testing);
}

function select(id: string): void {
  sel = id;
  refuse();
  drawGraph();
  showInspector();
}

/** Fill the panel for the selected node. */
function showInspector(): void {
  const s = selStep();
  const kind = s?.kind ?? "";
  const sink = !!s && isSinkKind(kind);
  $<HTMLElement>("va_insp_title").textContent = sel === TRIGGER_NODE ? "Plugin" : sel === STT_NODE ? "Speech to text" : s ? stepLabel(s) : "";
  $<HTMLElement>("va_insp_plugin").hidden = sel !== TRIGGER_NODE;
  $<HTMLElement>("va_stt_hint").hidden = sel !== STT_NODE;
  $<HTMLElement>("va_kind_row").hidden = !sink;
  $<HTMLElement>("va_ai_card").hidden = kind !== "interpret";
  $<HTMLElement>("va_hook_card").hidden = kind !== "webhook";
  $<HTMLElement>("va_script_card").hidden = kind !== "script";
  $<HTMLElement>("va_paste_hint").hidden = kind !== "paste";
  $<HTMLElement>("va_unknown_hint").hidden = !s || sink || kind === "interpret";
  $<HTMLElement>("va_last_hint").hidden = !sink;
  $<HTMLElement>("va_step_del").hidden = !s;
  $<HTMLElement>("va_next_box").hidden = sink || sel === TRIGGER_NODE;
  showResult();
  if (sink) $<HTMLSelectElement>("va_kind").value = kind;
  if (kind === "interpret") {
    $<HTMLTextAreaElement>("va_ai_prompt").value = s?.prompt ?? "";
    $<HTMLTextAreaElement>("va_ai_fields").value = fieldsText(s?.fields ?? []);
    $<HTMLElement>("va_ai_out").hidden = true;
  }
  $<HTMLInputElement>("va_url").value = s?.url ?? "";
  $<HTMLInputElement>("va_path").value = s?.path ?? "";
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

/** Edit action `id`, or a new one (pre-filled by a gallery card). */
function open(id: string | null, card?: { l: Linear; template: string }): void {
  const a = id ? current().items.find((x) => x.id === id) : undefined;
  editing = a?.id ?? null;
  const fresh = newActionId(current().items.map((x) => x.id));
  draft = ensureLayout(
    a ? structuredClone(a) : card ? fromLinear(card.l, { id: fresh, template: card.template }) : blankAction(fresh),
  );
  $<HTMLElement>("va_title").textContent = a ? "Edit plugin" : "New plugin";
  $<HTMLInputElement>("va_name").value = draft.name;
  const hold = draft.trigger.kind === "hold";
  $<HTMLInputElement>("va_chord").value = hold ? (draft.trigger.chord ?? "") : triggerLabel(draft);
  $<HTMLInputElement>("va_chord").disabled = !hold;
  $<HTMLButtonElement>("va_chord_rec").disabled = !hold;
  $<HTMLInputElement>("va_enabled").checked = draft.enabled;
  $<HTMLElement>("va_delete").hidden = !a;
  setAddMenu(false);
  refuse();
  sel = TRIGGER_NODE;
  pristine = JSON.stringify(draft);
  shown = [];
  source = "typed";
  testing = false;
  announce("");
  drawGraph();
  showInspector();
  kindStash.clear();
  $<HTMLDialogElement>("va_dlg").showModal();
  $<HTMLInputElement>("va_name").focus();
}

/** Cancel or Esc: close, asking first when that loses changes. */
async function closeEditor(): Promise<void> {
  if (JSON.stringify(draft) !== pristine && !(await askDialog("va_discard", "va_discard_ok", "va_discard_cancel"))) return;
  $<HTMLDialogElement>("va_dlg").close();
}

/** The selected output becomes `kind`; its URL or path from before a
 *  switch away comes back. */
function switchKind(kind: string): void {
  const s = selStep();
  if (!s) return;
  const kept = { ...kindStash.get(sel), ...(s.url !== undefined ? { url: s.url } : {}), ...(s.path !== undefined ? { path: s.path } : {}) };
  kindStash.set(sel, kept);
  edit({ kind, ...(kind === "webhook" ? { url: kept.url ?? "" } : kind === "script" ? { path: kept.path ?? "" } : {}) });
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

async function saveEditor(): Promise<void> {
  const a = ensureLayout(tidyAction(draft));
  const broken = draftProblem(a);
  if (broken) {
    refuse(broken);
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
  $<HTMLDialogElement>("va_dlg").close();
}

async function deleteEditing(): Promise<void> {
  const gone = current().items.find((x) => x.id === editing);
  const problem = await saveFrom((items) => items.filter((x) => x.id !== editing), `Deleted ${gone?.name ?? ""}`.trim());
  if (problem) {
    refuse(problem);
    return;
  }
  $<HTMLDialogElement>("va_dlg").close();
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

/** A finished run's line: a failure goes to the alert, else the status. */
function announce(text: string, failed = false): void {
  $<HTMLElement>("va_test_status").textContent = failed ? "" : text;
  $<HTMLElement>("va_test_err").textContent = failed ? text : "";
}

/** Why Test can't run now: it tests the saved plugin, so the graph must be it. */
function untestable(): string {
  return !editing ? "Save the plugin to test it." : JSON.stringify(draft) !== pristine ? "Save to test your changes." : "";
}

function setTesting(on: boolean): void {
  testing = on;
  const why = untestable();
  const b = $<HTMLButtonElement>("va_test");
  b.disabled = on || !!why;
  $<HTMLElement>("va_test_why").textContent = why;
  b.textContent = on ? "Testing…" : "Test";
  const r = document.getElementById("va_retry") as HTMLButtonElement | null;
  if (r) r.disabled = on || !!why;
}

function details(label: string, text: string): HTMLElement {
  const d = el("details");
  d.append(el("summary", "", label), el("pre", "lw-mono", pretty(text)));
  return d;
}

/** The panel's "Last test" for the selected node, with Retry for a step. */
function showResult(): void {
  const badge = nodeBadges(shown, source).get(sel);
  const r = shown.find((s) => resultNode(s) === sel);
  $<HTMLElement>("va_result").hidden = !badge;
  if (!badge) return;
  const body: HTMLElement[] = [el("p", "lw-tf-hint", badge.text)];
  if (r?.error) body.push(el("p", "lw-tf-err", r.error));
  if (r?.output) body.push(details("Output", r.output));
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

/** Test the saved plugin on the sample (`step` null), or retry one step
 *  on what the earlier steps gave it. */
async function runTest(step: string | null): Promise<void> {
  if (!editing || testing || untestable()) return;
  const text = step ? retryInput(shown, step) : $<HTMLTextAreaElement>("va_test_text").value;
  if (text === null) return;
  announce(step ? `Retrying ${stepName(step)}…` : "Testing…");
  if (!step) {
    shown = [];
    drawGraph();
    showInspector();
  }
  setTesting(true);
  try {
    await invoke("voice_action_test", { id: editing, text, dryRun: $<HTMLInputElement>("va_test_dry").checked, step });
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
  input.placeholder = on ? RECORDING_TEXT : "Ctrl+Alt+W";
  input.classList.toggle("is-recording", on);
  $<HTMLButtonElement>("va_chord_rec").textContent = on ? "Stop" : "Press keys";
}

function setChord(chord: string): void {
  draft = { ...draft, trigger: { ...draft.trigger, chord } };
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

export const pluginsPage: Page = {
  id: "plugins",
  area: "main",
  template: TEMPLATE,
  init(): void {
    initGallery((l, template) => open(null, { l, template }), (msg) => say(msg, false));
    prefsStore.subscribe(render);
    listen("va_test", "click", () => void runTest(null));
    listen("va_test_dry", "change", showResult);
    void onEvent<{ id: string; steps: StepResult[]; retry: boolean; source: RunSource }>("voice-action:steps", (e) => {
      const { id, steps, retry } = e.payload;
      if (id !== editing || !$<HTMLDialogElement>("va_dlg").open) return;
      if (!retry) source = e.payload.source;
      shown = mergeSteps(shown, steps, retry);
      // A held shortcut's report doesn't end a typed run still out.
      if (e.payload.source === "typed") setTesting(false);
      announce(runSummary(steps, stepName), steps.some((s) => !s.ok));
      drawGraph();
      showInspector();
    });
    listen("va_new", "click", () => open(null));
    listen("va_save", "click", () => void saveEditor());
    listen("va_cancel", "click", () => void closeEditor());
    // Esc: closes the Add step menu first; then the editor, asking first
    // when that loses changes.
    $<HTMLDialogElement>("va_dlg").addEventListener("cancel", (e) => {
      e.preventDefault();
      if (!$<HTMLElement>("va_add_menu").hidden) {
        setAddMenu(false);
        $<HTMLElement>("va_add").focus();
      } else void closeEditor();
    });
    listen("va_delete", "click", () => void deleteEditing());
    listen("va_chord_rec", "click", () => void recordChord());
    listen("va_ai_try", "click", () => void previewAi());
    listen("va_path_pick", "click", () => void pickScript());
    listen("va_dlg", "close", stopRecording);
    listen("va_add", "click", () => setAddMenu($<HTMLElement>("va_add_menu").hidden));
    for (const b of $<HTMLElement>("va_add_menu").querySelectorAll<HTMLButtonElement>("button")) {
      b.addEventListener("click", () => add(b.dataset.kind as NewStep));
    }
    // Up/Down move between the menu's choices.
    $<HTMLElement>("va_add_menu").addEventListener("keydown", (e) => {
      if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
      e.preventDefault();
      const bs = [...$<HTMLElement>("va_add_menu").querySelectorAll<HTMLButtonElement>("button")];
      const i = bs.indexOf(document.activeElement as HTMLButtonElement);
      bs[(i + (e.key === "ArrowDown" ? 1 : bs.length - 1)) % bs.length].focus();
    });
    listen<HTMLInputElement>("va_name", "input", (t) => {
      draft = { ...draft, name: t.value };
      drawGraph();
    });
    listen<HTMLInputElement>("va_chord", "input", (t) => {
      stopRecording();
      setChord(t.value);
    });
    listen<HTMLInputElement>("va_enabled", "change", (t) => {
      draft = { ...draft, enabled: t.checked };
      drawGraph();
    });
    listen<HTMLTextAreaElement>("va_ai_prompt", "input", (t) => edit({ prompt: t.value }));
    listen<HTMLTextAreaElement>("va_ai_fields", "input", (t) => edit({ fields: parseFields(t.value) }));
    listen<HTMLInputElement>("va_url", "input", (t) => edit({ url: t.value }));
    listen<HTMLSelectElement>("va_kind", "change", (t) => switchKind(t.value));
    listen("va_step_del", "click", () => {
      kindStash.delete(sel);
      draft = removeStep(draft, sel);
      select(TRIGGER_NODE);
      $<HTMLElement>("va_graph").querySelector<HTMLElement>(`[data-key="${CSS.escape(`${draft.id}/${TRIGGER_NODE}`)}"]`)?.focus();
    });
    $<HTMLElement>("va_next").addEventListener("change", (e) => toggleEdge(e.target as HTMLInputElement));
    const p = prefsStore.get();
    if (p) render(p);
  },
};

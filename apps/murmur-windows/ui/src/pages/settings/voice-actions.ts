// Plugins (a main page; the code keeps its old voice_action names): the
// saved actions (a list) and an editor with
// the trigger (a hold shortcut), an optional AI step that reads fields out
// of the dictation (with a preview, `voice_action_try`) and where the
// dictation goes ("Send to", plus at most one "Also send to"). Everything is `prefs.voice_actions`
// (src/voice_actions.rs), saved through prefsStore; the model and the
// linear editor's view of it are lib/voice-actions.ts. An action of a
// shape this editor can't draw opens read-only.

import { pickPath } from "../../features/models.js";
import { $, el } from "../../lib/dom.js";
import { invoke } from "../../lib/ipc.js";
import { captureChord, RECORDING_TEXT, stopCapture } from "../../lib/keycapture.js";
import { prefsStore, type Prefs } from "../../lib/prefs-store.js";
import type { Page } from "../../lib/router.js";
import { GALLERY, galleryFull, initGallery } from "./voice-action-gallery.js";
import { initTestTab, showTestTab, TEST_PANE, TEST_TABS } from "./voice-action-test.js";
import {
  actionStatus,
  fieldsText,
  fromLinear,
  MAX_ACTIONS,
  MAX_NAME,
  newActionId,
  parseFields,
  sameSink,
  summary,
  toLinear,
  type Linear,
  type Sink,
  type VoiceAction,
  type VoiceActions,
} from "../../lib/voice-actions.js";

const SINKS = `<option value="paste">Paste where you are</option><option value="webhook">Webhook</option><option value="script">Script or program</option>`;

const scriptRow = (id: string): string => `
  <div class="lw-tf-field" id="${id}_row"><label for="${id}">Script</label>
    <span class="lw-tf-keyrow"><input class="fl-input lw-mono-input" id="${id}" readonly placeholder="No file chosen" />
    <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="${id}_pick">Browse</button></span></div>`;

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

<dialog id="va_dlg" class="fl-dialog lw-tf-dialog" aria-labelledby="va_title">
  <h3 id="va_title">New plugin</h3>
  ${TEST_TABS}
  <div id="va_edit_pane" role="tabpanel">
  <label class="lw-tf-field"><span>Name</span>
    <input class="fl-input" id="va_name" maxlength="${MAX_NAME}" placeholder="Send to my notes" /></label>
  <div class="lw-tf-field"><label for="va_chord">Trigger: hold these keys</label>
    <span class="lw-tf-keyrow"><input class="fl-input" id="va_chord" placeholder="Ctrl+Alt+W" spellcheck="false" />
    <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="va_chord_rec">Press keys</button></span></div>
  <label class="lw-tf-field"><span><input type="checkbox" id="va_ai_on" /> Read fields with AI first <em>(optional)</em></span></label>
  <div id="va_ai_card">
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
  <label class="lw-tf-field"><span>Send to</span>
    <select class="fl-select" id="va_primary">${SINKS}</select></label>
  <label class="lw-tf-field" id="va_primary_url_row"><span>Webhook URL</span>
    <input class="fl-input lw-mono-input" id="va_primary_url" spellcheck="false" placeholder="https://hooks.example.com/…" /></label>
  ${scriptRow("va_primary_path")}
  <label class="lw-tf-field"><span>Also send to <em>(optional)</em></span>
    <select class="fl-select" id="va_also"><option value="">Nothing else</option>${SINKS}</select></label>
  <label class="lw-tf-field" id="va_also_url_row"><span>Webhook URL</span>
    <input class="fl-input lw-mono-input" id="va_also_url" spellcheck="false" placeholder="https://hooks.example.com/…" /></label>
  ${scriptRow("va_also_path")}
  <p class="lw-tf-hint" id="va_hook_hint">A webhook gets the cleaned text, the raw transcript, the app you were in and the time, as JSON. https:// or http://; with http:// it crosses the network unencrypted.</p>
  <div class="lw-tf-hint" id="va_script_hint"><p>Runs with your permissions. It gets the dictation as JSON (text, raw, app, time) on its input, never as arguments; the first line it prints shows on the bar (its first error line if it fails). Stopped after 10 s. Keep keys in environment variables. For example, in Python:</p>
    <pre class="lw-mono">import json, sys
d = json.load(sys.stdin)
print("Got", len(d["text"].split()), "words")</pre></div>
  <label class="lw-tf-field"><span><input type="checkbox" id="va_enabled" /> On</span></label>
  <p class="lw-tf-hint" id="va_line" aria-live="polite"></p>
  <p class="lw-tf-hint" id="va_readonly" hidden>This action has steps this editor can't show yet. You can switch it on or off, or delete it.</p>
  </div>
  ${TEST_PANE}
  <p class="lw-tf-err" id="va_err" role="alert"></p>
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-destructive lw-tf-del" id="va_delete">Delete</button>
    <button type="button" class="fl-btn fl-btn-secondary" id="va_cancel">Cancel</button>
    <button type="button" class="fl-btn fl-btn-primary" id="va_save">Save</button>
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
    const items = current().items.map((x) => (x.id === a.id ? { ...x, enabled: on.checked } : x));
    void save(items, on.checked ? `${a.name} is on` : `${a.name} is off`);
  });
  const edit = el("button", "fl-btn fl-btn-secondary fl-btn-sm", "Edit");
  edit.type = "button";
  edit.addEventListener("click", () => open(a.id));
  ctl.append(k, edit, on);
  r.append(text, ctl);
  return r;
}

function render(p: Prefs): void {
  const items = (p.voice_actions ?? EMPTY).items;
  const list = $<HTMLElement>("va_list");
  list.replaceChildren(
    ...(items.length
      ? items.map(listRow)
      : [el("div", "fl-row", "No plugins yet. Make one to send a dictation to a webhook or a script, or to paste and send it at once.")]),
  );
  const full = items.length >= MAX_ACTIONS;
  const nb = $<HTMLButtonElement>("va_new");
  nb.disabled = full;
  nb.title = full ? `At most ${MAX_ACTIONS} plugins` : "";
  galleryFull(full);
}

// ------------------------------------------------------------ editor

let editing: string | null = null;
/** A new action's gallery card (`template`), if it came from one. */
let fromCard = "";

function sinkOf(kind: string, at: "va_primary" | "va_also"): Sink {
  const k = kind === "webhook" || kind === "script" ? kind : "paste";
  return { kind: k, url: $<HTMLInputElement>(`${at}_url`).value, path: $<HTMLInputElement>(`${at}_path`).value };
}

/** "Browse": the picked file is the script (stored with its full path). */
async function pickScript(at: string): Promise<void> {
  try {
    const p = await pickPath("file", "Choose the script to run", SCRIPT_FILES);
    if (!p) return;
    $<HTMLInputElement>(`${at}_path`).value = p;
    refreshEditor();
  } catch (e) {
    console.error("pick_path", e);
  }
}

function readEditor(): Linear {
  const also = $<HTMLSelectElement>("va_also").value;
  return {
    name: $<HTMLInputElement>("va_name").value,
    enabled: $<HTMLInputElement>("va_enabled").checked,
    chord: $<HTMLInputElement>("va_chord").value,
    ai: $<HTMLInputElement>("va_ai_on").checked
      ? { prompt: $<HTMLTextAreaElement>("va_ai_prompt").value, fields: parseFields($<HTMLTextAreaElement>("va_ai_fields").value) }
      : null,
    primary: sinkOf($<HTMLSelectElement>("va_primary").value, "va_primary"),
    also: also ? sinkOf(also, "va_also") : null,
  };
}

/** Show the URL fields a webhook needs, and the line that says what happens. */
function refreshEditor(): void {
  const l = readEditor();
  $<HTMLElement>("va_ai_card").hidden = !l.ai;
  $<HTMLElement>("va_primary_url_row").hidden = l.primary.kind !== "webhook";
  $<HTMLElement>("va_also_url_row").hidden = l.also?.kind !== "webhook";
  $<HTMLElement>("va_hook_hint").hidden = l.primary.kind !== "webhook" && l.also?.kind !== "webhook";
  $<HTMLElement>("va_primary_path_row").hidden = l.primary.kind !== "script";
  $<HTMLElement>("va_also_path_row").hidden = l.also?.kind !== "script";
  $<HTMLElement>("va_script_hint").hidden = l.primary.kind !== "script" && l.also?.kind !== "script";
  $<HTMLElement>("va_line").textContent = actionStatus(l).text;
}

/** Edit action `id`, or a new one (pre-filled by a gallery card). */
function open(id: string | null, card?: { l: Linear; template: string }): void {
  const a = id ? current().items.find((x) => x.id === id) : undefined;
  editing = a?.id ?? null;
  fromCard = a ? "" : (card?.template ?? "");
  const l: Linear = (a && toLinear(a)) ?? card?.l ?? {
    name: a?.name ?? "",
    enabled: a?.enabled ?? true,
    chord: a?.trigger.chord ?? "",
    ai: null,
    primary: { kind: "paste", url: "" },
    also: null,
  };
  const readOnly = !!a && !toLinear(a);
  $<HTMLElement>("va_title").textContent = a ? "Edit plugin" : "New plugin";
  $<HTMLInputElement>("va_name").value = l.name;
  $<HTMLInputElement>("va_chord").value = l.chord;
  $<HTMLInputElement>("va_ai_on").checked = !!l.ai;
  $<HTMLTextAreaElement>("va_ai_prompt").value = l.ai?.prompt ?? "";
  $<HTMLTextAreaElement>("va_ai_fields").value = fieldsText(l.ai?.fields ?? []);
  $<HTMLElement>("va_ai_out").hidden = true;
  $<HTMLSelectElement>("va_primary").value = l.primary.kind;
  $<HTMLInputElement>("va_primary_url").value = l.primary.kind === "webhook" ? l.primary.url : "";
  $<HTMLSelectElement>("va_also").value = l.also?.kind ?? "";
  $<HTMLInputElement>("va_also_url").value = l.also?.kind === "webhook" ? l.also.url : "";
  $<HTMLInputElement>("va_primary_path").value = l.primary.kind === "script" ? (l.primary.path ?? "") : "";
  $<HTMLInputElement>("va_also_path").value = l.also?.kind === "script" ? (l.also.path ?? "") : "";
  $<HTMLInputElement>("va_enabled").checked = l.enabled;
  for (const f of ["va_name", "va_chord", "va_chord_rec", "va_ai_on", "va_ai_prompt", "va_ai_fields", "va_primary", "va_primary_url", "va_primary_path_pick", "va_also", "va_also_url", "va_also_path_pick"]) {
    ($<HTMLElement>(f) as HTMLInputElement).disabled = readOnly;
  }
  $<HTMLElement>("va_readonly").hidden = !readOnly;
  $<HTMLElement>("va_delete").hidden = !a;
  $<HTMLElement>("va_err").textContent = "";
  refreshEditor();
  showTestTab(editing);
  $<HTMLDialogElement>("va_dlg").showModal();
  $<HTMLInputElement>("va_name").focus();
}

/** "Preview": the fields the AI step reads out of the sample text. */
async function previewAi(): Promise<void> {
  const ai = readEditor().ai;
  const out = $<HTMLElement>("va_ai_out");
  const btn = $<HTMLButtonElement>("va_ai_try");
  if (!ai) return;
  out.hidden = false;
  out.classList.remove("err");
  if (!ai.fields.length) {
    out.textContent = "List at least one field.";
    return;
  }
  out.textContent = "Reading…";
  btn.disabled = true;
  try {
    const f = await invoke<Record<string, string | null>>("voice_action_try", {
      prompt: ai.prompt,
      fields: ai.fields.map((x) => ({ name: x.name, hint: x.hint ?? "" })),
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
  const err = $<HTMLElement>("va_err");
  const l = readEditor();
  if (!l.name.trim()) {
    err.textContent = "Give the action a name.";
    $<HTMLInputElement>("va_name").focus();
    return;
  }
  if (l.also && sameSink(l.primary, l.also)) {
    err.textContent = actionStatus(l).text;
    $<HTMLSelectElement>("va_also").focus();
    return;
  }
  const items = current().items.map((x) => structuredClone(x));
  const at = items.findIndex((x) => x.id === editing);
  const base = items[at];
  if (base && !toLinear(base)) {
    // Read-only shape: only the switch changes.
    base.enabled = l.enabled;
  } else if (base) {
    items[at] = fromLinear(l, base);
  } else {
    items.push(fromLinear(l, { id: newActionId(items.map((x) => x.id)), ...(fromCard ? { template: fromCard } : {}) }));
  }
  const problem = await save(items, base ? "Saved" : `Added ${l.name.trim()}`);
  if (problem) {
    err.textContent = problem;
    return;
  }
  $<HTMLDialogElement>("va_dlg").close();
}

async function deleteEditing(): Promise<void> {
  const gone = current().items.find((x) => x.id === editing);
  const problem = await save(
    current().items.filter((x) => x.id !== editing),
    `Deleted ${gone?.name ?? ""}`.trim(),
  );
  if (problem) {
    $<HTMLElement>("va_err").textContent = problem;
    return;
  }
  $<HTMLDialogElement>("va_dlg").close();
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
    if (r.message) $<HTMLElement>("va_err").textContent = r.message;
  }
  refreshEditor();
}

function stopRecording(): void {
  if (!recording) return;
  showRecording(false);
  stopCapture();
}

export const settingsVoiceActionsPage: Page = {
  id: "plugins",
  area: "main",
  template: TEMPLATE,
  init(): void {
    initGallery((l, template) => open(null, { l, template }), (msg) => say(msg, false));
    prefsStore.subscribe(render);
    initTestTab();
    $<HTMLButtonElement>("va_new").addEventListener("click", () => open(null));
    $<HTMLButtonElement>("va_save").addEventListener("click", () => void saveEditor());
    $<HTMLButtonElement>("va_cancel").addEventListener("click", () => $<HTMLDialogElement>("va_dlg").close());
    $<HTMLButtonElement>("va_delete").addEventListener("click", () => void deleteEditing());
    $<HTMLButtonElement>("va_chord_rec").addEventListener("click", () => void recordChord());
    $<HTMLButtonElement>("va_ai_try").addEventListener("click", () => void previewAi());
    $<HTMLButtonElement>("va_primary_path_pick").addEventListener("click", () => void pickScript("va_primary"));
    $<HTMLButtonElement>("va_also_path_pick").addEventListener("click", () => void pickScript("va_also"));
    $<HTMLInputElement>("va_chord").addEventListener("input", stopRecording);
    $<HTMLDialogElement>("va_dlg").addEventListener("close", stopRecording);
    for (const id of ["va_chord", "va_ai_on", "va_ai_fields", "va_primary", "va_primary_url", "va_also", "va_also_url", "va_enabled"]) {
      $<HTMLElement>(id).addEventListener("input", refreshEditor);
      $<HTMLElement>(id).addEventListener("change", refreshEditor);
    }
    const p = prefsStore.get();
    if (p) render(p);
  },
};

// Plugins (a main page; the code keeps its old voice_action names): the
// saved actions (a list) and an editor with
// the trigger (a hold shortcut), an optional AI step that reads fields out
// of the dictation (with a preview, `voice_action_try`) and where the
// dictation goes ("Send to": one output per plugin, D133). Everything is `prefs.voice_actions`
// (src/voice_actions.rs), saved through prefsStore; the model and the
// linear editor's view of it are lib/voice-actions.ts. An action of a
// shape this editor can't draw opens read-only.
//
// Each list row also shows the plugin as a graph (`graphView`): the
// trigger and Speech to text (fixed, never stored), then the steps and
// their edges. Read-only, but a step can be moved (drag, or focus it and
// use the arrow keys); its new integer {x, y} is saved to `layout`.
import { pickPath } from "../features/models.js";
import { $, el, svg } from "../lib/dom.js";
import { invoke } from "../lib/ipc.js";
import { captureChord, RECORDING_TEXT, stopCapture } from "../lib/keycapture.js";
import { prefsStore } from "../lib/prefs-store.js";
import { GALLERY, galleryFull, initGallery } from "./settings/voice-action-gallery.js";
import { initTestTab, showTestTab, TEST_PANE, TEST_TABS } from "./settings/voice-action-test.js";
import { actionStatus, ensureLayout, FIXED, fieldsText, fromLinear, graphEdges, layoutPoint, layoutSaver, nodeAria, MAX_ACTIONS, MAX_NAME, newActionId, NODE_H, NODE_W, parseFields, stepLabel, STT_NODE, summary, toLinear, TRIGGER_NODE, triggerLabel, } from "../lib/voice-actions.js";
const SINKS = `<option value="paste">Paste where you are</option><option value="webhook">Webhook</option><option value="script">Script or program</option>`;
const scriptRow = (id) => `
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
  <p class="lw-tf-hint" id="va_hook_hint">A webhook gets the cleaned text, the raw transcript, the app you were in and the time, as JSON. https:// or http://; with http:// it crosses the network unencrypted.</p>
  <div class="lw-tf-hint" id="va_script_hint"><p>Runs with your permissions. It gets the dictation as JSON (text, raw, app, time) on its input, never as arguments; the first line it prints shows on the bar (its first error line if it fails). Stopped after 10 s. Keep keys in environment variables. For example, in Python:</p>
    <pre class="lw-mono">import json, sys
d = json.load(sys.stdin)
print("Got", len(d["text"].split()), "words")</pre></div>
  <label class="lw-tf-field"><span><input type="checkbox" id="va_enabled" /> On</span></label>
  <p class="lw-tf-hint" id="va_line" aria-live="polite"></p>
  <p class="lw-tf-hint" id="va_readonly" hidden>This plugin's steps are shown in its graph on the page; this form can't change them yet. You can switch it on or off, or delete it.</p>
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
const EMPTY = { v: 1, items: [] };
function current() {
    return prefsStore.get()?.voice_actions ?? EMPTY;
}
let statusTimer = 0;
function say(text, ok = true) {
    const s = $("va_status");
    s.textContent = text;
    s.classList.toggle("err", !ok);
    clearTimeout(statusTimer);
    if (ok)
        statusTimer = setTimeout(() => (s.textContent = ""), 3000);
}
/** Save the whole `voice_actions` block; returns the backend's error, if any. */
async function save(items, okText = "Saved") {
    try {
        await prefsStore.save({ voice_actions: { ...current(), items } });
        say(okText);
        return null;
    }
    catch (e) {
        const msg = String(e);
        say(msg, false);
        render(prefsStore.get());
        return msg;
    }
}
function keys(combo) {
    return combo
        .split("+")
        .map((k) => k.trim())
        .filter(Boolean)
        .map((k) => el("kbd", "fl-kbd", k));
}
function listRow(a) {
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
// ------------------------------------------------------------ graph view
/** Room around the nodes inside the canvas. */
const PAD = 16;
/** The node to focus again after a save re-renders the list (`action/step`). */
let refocus = "";
const ARROWS = {
    ArrowLeft: { x: -1, y: 0 },
    ArrowRight: { x: 1, y: 0 },
    ArrowUp: { x: 0, y: -1 },
    ArrowDown: { x: 0, y: 1 },
};
/** Layout saves, one at a time, each from what the one before saved. */
const saveLayout = layoutSaver(() => current().items, (items) => save(items, "Layout saved"));
/** Save step `step`'s new position in action `id`'s layout (if it moved). */
function moveStep(id, step, p) {
    refocus = `${id}/${step}`;
    void saveLayout(id, step, p);
}
/** Drag `n` with the pointer: `to` gets each integer position (never
 *  negative), `done` the last one when the button is let go. */
function dragNode(n, at, to, done) {
    n.addEventListener("pointerdown", (e) => {
        if (e.button !== 0)
            return;
        const from = at();
        const [sx, sy] = [e.clientX, e.clientY];
        let last = from;
        n.setPointerCapture(e.pointerId);
        n.classList.add("is-dragging");
        const move = (m) => {
            last = { x: Math.max(0, Math.round(from.x + m.clientX - sx)), y: Math.max(0, Math.round(from.y + m.clientY - sy)) };
            to(last);
        };
        const up = () => {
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
/** `a` as a graph: HTML nodes over one SVG layer for the edges; the box
 *  scrolls to pan (no zoom). */
function graphView(a) {
    const laid = ensureLayout(a);
    const pos = new Map(Object.entries(FIXED).map(([k, p]) => [k, { ...p }]));
    for (const s of laid.steps)
        pos.set(s.id, layoutPoint(laid.layout?.[s.id]) ?? { x: 0, y: 0 });
    const box = el("div", "lw-pg");
    box.setAttribute("role", "group");
    box.setAttribute("aria-label", `${a.name}: steps`);
    const plane = el("div", "lw-pg-plane");
    const lines = svg("svg", { class: "lw-pg-edges", "aria-hidden": "true" });
    const nodes = new Map();
    const edges = graphEdges(a);
    const draw = () => {
        const all = [...pos.values()];
        const w = Math.max(...all.map((p) => p.x)) + NODE_W + 2 * PAD;
        const h = Math.max(...all.map((p) => p.y)) + NODE_H + 2 * PAD;
        plane.style.width = `${w}px`;
        plane.style.height = `${h}px`;
        lines.setAttribute("width", String(w));
        lines.setAttribute("height", String(h));
        for (const [id, n] of nodes) {
            const p = pos.get(id);
            n.style.left = `${p.x + PAD}px`;
            n.style.top = `${p.y + PAD}px`;
        }
        lines.replaceChildren(...edges.map(([f, t]) => {
            const p = pos.get(f);
            const q = pos.get(t);
            const [x1, y1, x2, y2] = [p.x + NODE_W + PAD, p.y + NODE_H / 2 + PAD, q.x + PAD, q.y + NODE_H / 2 + PAD];
            const c = Math.max(40, Math.abs(x2 - x1) / 2);
            return svg("path", { d: `M${x1} ${y1} C${x1 + c} ${y1} ${x2 - c} ${y2} ${x2} ${y2}` });
        }));
    };
    const node = (id, text, label) => {
        const n = el("div", "lw-pg-node", text);
        n.tabIndex = 0;
        n.dataset.key = `${a.id}/${id}`;
        for (const [k, v] of Object.entries(nodeAria(id, label)))
            n.setAttribute(k, v);
        nodes.set(id, n);
        plane.append(n);
        return n;
    };
    node(TRIGGER_NODE, triggerLabel(a), `Trigger: ${triggerLabel(a)}`).classList.add("is-fixed");
    node(STT_NODE, "Speech to text", "Speech to text").classList.add("is-fixed");
    for (const s of laid.steps) {
        const n = node(s.id, stepLabel(s), `${stepLabel(s)}. Drag it, or use the arrow keys, to move it.`);
        n.classList.add("is-step");
        dragNode(n, () => pos.get(s.id), (p) => {
            pos.set(s.id, p);
            draw();
        }, (p) => moveStep(a.id, s.id, p));
        // Arrow keys move it (Shift: further); saved when the key is let go.
        n.addEventListener("keydown", (e) => {
            const d = ARROWS[e.key];
            if (!d)
                return;
            e.preventDefault();
            const k = e.shiftKey ? 40 : 8;
            const p = pos.get(s.id);
            pos.set(s.id, { x: Math.max(0, p.x + d.x * k), y: Math.max(0, p.y + d.y * k) });
            draw();
        });
        n.addEventListener("keyup", (e) => {
            if (ARROWS[e.key])
                moveStep(a.id, s.id, pos.get(s.id));
        });
    }
    plane.prepend(lines);
    draw();
    box.append(plane);
    return box;
}
function render(p) {
    const items = (p.voice_actions ?? EMPTY).items;
    const list = $("va_list");
    list.replaceChildren(...(items.length
        ? items.flatMap((a) => [listRow(a), graphView(a)])
        : [el("div", "fl-row", "No plugins yet. Make one to send a dictation to a webhook or a script, or to paste and send it at once.")]));
    const full = items.length >= MAX_ACTIONS;
    const nb = $("va_new");
    nb.disabled = full;
    nb.title = full ? `At most ${MAX_ACTIONS} plugins` : "";
    galleryFull(full);
    const back = refocus ? list.querySelector(`[data-key="${CSS.escape(refocus)}"]`) : null;
    refocus = "";
    back?.focus();
}
// ------------------------------------------------------------ editor
let editing = null;
/** A new action's gallery card (`template`), if it came from one. */
let fromCard = "";
function sinkOf(kind, at) {
    const k = kind === "webhook" || kind === "script" ? kind : "paste";
    return { kind: k, url: $(`${at}_url`).value, path: $(`${at}_path`).value };
}
/** "Browse": the picked file is the script (stored with its full path). */
async function pickScript(at) {
    try {
        const p = await pickPath("file", "Choose the script to run", SCRIPT_FILES);
        if (!p)
            return;
        $(`${at}_path`).value = p;
        refreshEditor();
    }
    catch (e) {
        console.error("pick_path", e);
    }
}
function readEditor() {
    return {
        name: $("va_name").value,
        enabled: $("va_enabled").checked,
        chord: $("va_chord").value,
        ai: $("va_ai_on").checked
            ? { prompt: $("va_ai_prompt").value, fields: parseFields($("va_ai_fields").value) }
            : null,
        primary: sinkOf($("va_primary").value, "va_primary"),
    };
}
/** Show the URL fields a webhook needs, and the line that says what happens. */
function refreshEditor() {
    const l = readEditor();
    $("va_ai_card").hidden = !l.ai;
    $("va_primary_url_row").hidden = l.primary.kind !== "webhook";
    $("va_hook_hint").hidden = l.primary.kind !== "webhook";
    $("va_primary_path_row").hidden = l.primary.kind !== "script";
    $("va_script_hint").hidden = l.primary.kind !== "script";
    $("va_line").textContent = actionStatus(l).text;
}
/** Edit action `id`, or a new one (pre-filled by a gallery card). */
function open(id, card) {
    const a = id ? current().items.find((x) => x.id === id) : undefined;
    editing = a?.id ?? null;
    fromCard = a ? "" : (card?.template ?? "");
    const l = (a && toLinear(a)) ?? card?.l ?? {
        name: a?.name ?? "",
        enabled: a?.enabled ?? true,
        chord: a?.trigger.chord ?? "",
        ai: null,
        primary: { kind: "paste", url: "" },
    };
    const readOnly = !!a && !toLinear(a);
    $("va_title").textContent = a ? "Edit plugin" : "New plugin";
    $("va_name").value = l.name;
    $("va_chord").value = l.chord;
    $("va_ai_on").checked = !!l.ai;
    $("va_ai_prompt").value = l.ai?.prompt ?? "";
    $("va_ai_fields").value = fieldsText(l.ai?.fields ?? []);
    $("va_ai_out").hidden = true;
    $("va_primary").value = l.primary.kind;
    $("va_primary_url").value = l.primary.kind === "webhook" ? l.primary.url : "";
    $("va_primary_path").value = l.primary.kind === "script" ? (l.primary.path ?? "") : "";
    $("va_enabled").checked = l.enabled;
    for (const f of ["va_name", "va_chord", "va_chord_rec", "va_ai_on", "va_ai_prompt", "va_ai_fields", "va_primary", "va_primary_url", "va_primary_path_pick"]) {
        $(f).disabled = readOnly;
    }
    $("va_readonly").hidden = !readOnly;
    $("va_delete").hidden = !a;
    $("va_err").textContent = "";
    refreshEditor();
    showTestTab(editing);
    $("va_dlg").showModal();
    $("va_name").focus();
}
/** "Preview": the fields the AI step reads out of the sample text. */
async function previewAi() {
    const ai = readEditor().ai;
    const out = $("va_ai_out");
    const btn = $("va_ai_try");
    if (!ai)
        return;
    out.hidden = false;
    out.classList.remove("err");
    if (!ai.fields.length) {
        out.textContent = "List at least one field.";
        return;
    }
    out.textContent = "Reading…";
    btn.disabled = true;
    try {
        const f = await invoke("voice_action_try", {
            prompt: ai.prompt,
            fields: ai.fields.map((x) => ({ name: x.name, hint: x.hint ?? "" })),
            text: $("va_ai_sample").value,
        });
        out.textContent = JSON.stringify(f, null, 2);
    }
    catch (e) {
        out.textContent = String(e);
        out.classList.add("err");
    }
    finally {
        btn.disabled = false;
    }
}
async function saveEditor() {
    const err = $("va_err");
    const l = readEditor();
    if (!l.name.trim()) {
        err.textContent = "Give the action a name.";
        $("va_name").focus();
        return;
    }
    const items = current().items.map((x) => structuredClone(x));
    const at = items.findIndex((x) => x.id === editing);
    const base = items[at];
    if (base && !toLinear(base)) {
        // Read-only shape: only the switch changes.
        base.enabled = l.enabled;
    }
    else if (base) {
        items[at] = ensureLayout(fromLinear(l, base));
    }
    else {
        items.push(ensureLayout(fromLinear(l, { id: newActionId(items.map((x) => x.id)), ...(fromCard ? { template: fromCard } : {}) })));
    }
    const problem = await save(items, base ? "Saved" : `Added ${l.name.trim()}`);
    if (problem) {
        err.textContent = problem;
        return;
    }
    $("va_dlg").close();
}
async function deleteEditing() {
    const gone = current().items.find((x) => x.id === editing);
    const problem = await save(current().items.filter((x) => x.id !== editing), `Deleted ${gone?.name ?? ""}`.trim());
    if (problem) {
        $("va_err").textContent = problem;
        return;
    }
    $("va_dlg").close();
}
// "Press keys": the keyboard hook records the chord (lib/keycapture.ts).
let recording = false;
function showRecording(on) {
    recording = on;
    const input = $("va_chord");
    input.placeholder = on ? RECORDING_TEXT : "Ctrl+Alt+W";
    input.classList.toggle("is-recording", on);
    $("va_chord_rec").textContent = on ? "Stop" : "Press keys";
}
async function recordChord() {
    const input = $("va_chord");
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
        input.value || (input.value = before);
        return;
    }
    showRecording(false);
    if ("chord" in r) {
        input.value = r.chord;
    }
    else {
        input.value = before;
        if (r.message)
            $("va_err").textContent = r.message;
    }
    refreshEditor();
}
function stopRecording() {
    if (!recording)
        return;
    showRecording(false);
    stopCapture();
}
export const pluginsPage = {
    id: "plugins",
    area: "main",
    template: TEMPLATE,
    init() {
        initGallery((l, template) => open(null, { l, template }), (msg) => say(msg, false));
        prefsStore.subscribe(render);
        initTestTab();
        $("va_new").addEventListener("click", () => open(null));
        $("va_save").addEventListener("click", () => void saveEditor());
        $("va_cancel").addEventListener("click", () => $("va_dlg").close());
        $("va_delete").addEventListener("click", () => void deleteEditing());
        $("va_chord_rec").addEventListener("click", () => void recordChord());
        $("va_ai_try").addEventListener("click", () => void previewAi());
        $("va_primary_path_pick").addEventListener("click", () => void pickScript("va_primary"));
        $("va_chord").addEventListener("input", stopRecording);
        $("va_dlg").addEventListener("close", stopRecording);
        for (const id of ["va_chord", "va_ai_on", "va_ai_fields", "va_primary", "va_primary_url", "va_enabled"]) {
            $(id).addEventListener("input", refreshEditor);
            $(id).addEventListener("change", refreshEditor);
        }
        const p = prefsStore.get();
        if (p)
            render(p);
    },
};

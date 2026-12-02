// The voice action editor's Test tab: run the saved action on typed text
// (no speech-to-text or cleanup) or hold its shortcut and speak, and see
// each step: what it got, what it gave, how long it took. A dry run stops
// before anything is sent; "Retry this step" runs one step again on what
// it got. The backend runs the real steps (`voice_action_test`,
// src/action_run.rs) and reports them as `voice-action:steps`, also for a
// held shortcut. The editor (voice-actions.ts) places TEST_TABS and
// TEST_PANE and calls showTestTab when it opens.
import { $, el } from "../../lib/dom.js";
import { invoke, onEvent } from "../../lib/ipc.js";
import { mergeSteps, pretty, stepHeading } from "../../lib/action-test.js";
export const TEST_TABS = `
  <div class="fl-tabs" id="vat_tabs"><div class="fl-tabs-list" role="tablist">
    <button type="button" role="tab" class="fl-tab is-active" aria-selected="true" data-tab="edit">Edit</button>
    <button type="button" role="tab" class="fl-tab" aria-selected="false" data-tab="test">Test</button>
  </div></div>`;
export const TEST_PANE = `
  <div id="vat_pane" role="tabpanel" hidden>
    <p class="lw-tf-hint">Tests the saved action. Type a sample, or hold the action's shortcut and speak: its steps show here.</p>
    <label class="lw-tf-field"><span>Sample</span>
      <textarea class="fl-input" id="vat_text" rows="2">remind me to water the plants tomorrow morning</textarea></label>
    <label class="lw-tf-field"><span><input type="checkbox" id="vat_dry" checked /> Dry run: stop before sending, running or pasting</span></label>
    <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="vat_run">Run test</button>
    <p class="lw-tf-err" id="vat_err" role="alert"></p>
    <div id="vat_steps" aria-live="polite"></div>
  </div>`;
/** The saved action under test (`null` = a new one, not testable yet). */
let testing = null;
let shown = [];
function selectTab(test) {
    for (const t of document.querySelectorAll("#vat_tabs .fl-tab")) {
        const on = (t.dataset.tab === "test") === test;
        t.classList.toggle("is-active", on);
        t.setAttribute("aria-selected", String(on));
    }
    $("va_edit_pane").hidden = test;
    $("vat_pane").hidden = !test;
}
function pre(label, text) {
    const d = el("details");
    d.append(el("summary", "", label), el("pre", "lw-mono", pretty(text)));
    return d;
}
function render() {
    $("vat_steps").replaceChildren(...shown.map((s) => {
        const row = el("div", "fl-row");
        const text = el("div", "fl-row-text");
        text.append(el("div", "fl-row-title", stepHeading(s)));
        if (s.error)
            text.append(el("div", "fl-row-desc err", s.error));
        if (s.output)
            text.append(pre("Output", s.output));
        text.append(pre("Input", s.input));
        row.append(text);
        if (s.id) {
            const b = el("button", "fl-btn fl-btn-secondary fl-btn-sm", "Retry this step");
            b.type = "button";
            b.addEventListener("click", () => void run(s.id, s.input));
            const ctl = el("div", "fl-row-control");
            ctl.append(b);
            row.append(ctl);
        }
        return row;
    }));
}
/** A whole run on the sample (`step` null), or one step on `text`. */
async function run(step, text) {
    if (!testing)
        return;
    const err = $("vat_err");
    err.textContent = "";
    if (!step) {
        shown = [];
        $("vat_steps").replaceChildren(el("p", "lw-tf-hint", "Running…"));
    }
    try {
        await invoke("voice_action_test", { id: testing, text, dryRun: $("vat_dry").checked, step });
    }
    catch (e) {
        err.textContent = String(e);
        if (!step)
            render();
    }
}
/** The editor opened action `id` (`null` = new): Edit tab, no results. */
export function showTestTab(id) {
    testing = id;
    shown = [];
    render();
    $("vat_err").textContent = "";
    $("vat_tabs").hidden = !id;
    selectTab(false);
}
export function initTestTab() {
    for (const t of document.querySelectorAll("#vat_tabs .fl-tab")) {
        t.addEventListener("click", () => selectTab(t.dataset.tab === "test"));
    }
    $("vat_run").addEventListener("click", () => void run(null, $("vat_text").value));
    void onEvent("voice-action:steps", (e) => {
        const { id, steps, retry } = e.payload;
        if (id !== testing || !$("va_dlg").open)
            return;
        shown = mergeSteps(shown, steps, retry);
        render();
    });
}

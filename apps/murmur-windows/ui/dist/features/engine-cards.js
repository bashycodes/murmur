// Settings → Engines (pages/settings/engines.ts): each engine row's status badge.
// This PC's models come from `get_model_status` and their events; the
// cloud engines show "Not set up" until saved, then the last Test of
// the saved settings (features/openrouter.ts reports it here). Saving
// another address or key forgets the result (`forgetTest` from the save
// paths, and a changed view). The Murmur server's is features/engines.ts'.
import { engineBadge, localModelBadge } from "../lib/engine-status.js";
import { invoke, onEvent } from "../lib/ipc.js";
import { views } from "../lib/views.js";
/** "on the graphics chip (Intel Arc 140V); " / "on the CPU; " / "" (older engine). */
function where(b) {
    if (!b)
        return "";
    if (b.backend.toLowerCase() !== "cpu")
        return `on the graphics chip (${b.device}); `;
    return b.gpu_error ? "on the CPU (the graphics chip failed to load it); " : "on the CPU; ";
}
/** This PC's AI model line (it moved here from AI cleanup's engine list, D177). */
function aiLine(m, stem) {
    if (m.state === "ready" && m.load_ms != null)
        return `${stem}. Private; ${where(m.backend)}loaded in ${(m.load_ms / 1000).toFixed(1)} s.`;
    if (m.state === "missing")
        return `Model file not found: ${m.path}. Dictation keeps working without cleanup.`;
    return m.message ?? (m.state === "off" ? "Not loaded: no function uses it." : stem);
}
const tested = { own_ai: null, openrouter: null };
/** What the page can see of the saved settings each result is for (the
 *  keys themselves never come back: their savers call forgetTest). */
const testedFor = { own_ai: "", openrouter: "" };
export function showBadge(id, [text, kind]) {
    const b = document.getElementById(`engine_badge_${id}`);
    if (!b)
        return;
    b.textContent = text;
    b.className = `fl-badge fl-badge-${kind}`;
}
function savedSetup(id) {
    if (id === "own_ai") {
        const c = views.or?.cleanup.custom;
        return c?.base_url ? JSON.stringify([c.base_url, c.key.masked]) : "";
    }
    return views.or?.key.set ? views.or.key.masked : "";
}
function render() {
    for (const id of ["own_ai", "openrouter"]) {
        const s = savedSetup(id);
        const ok = s === testedFor[id] ? tested[id] : null;
        showBadge(id, engineBadge(s !== "", ok));
    }
}
/** A Test of the saved settings finished. */
export function testResult(id, ok) {
    testedFor[id] = savedSetup(id);
    tested[id] = ok;
    render();
}
/** New settings were saved: the last result no longer applies. */
export function forgetTest(id) {
    tested[id] = null;
    render();
}
const local = {};
function showLocal(id, m) {
    showBadge(id, localModelBadge(m.state));
    // The This PC row on Engines (D194): an error or warning of either model, else the speech model's state.
    local[id] = localModelBadge(m.state);
    const both = [local.device_speech, local.device_ai].filter((b) => !!b);
    showBadge("pc", both.find((b) => b[1] === "destructive") ?? both.find((b) => b[1] === "warning") ?? both[0]);
    const stem = (m.path ?? "").split(/[\\/]/).pop() ?? "";
    const line = id === "device_ai" ? aiLine(m, stem.replace(/\.gguf$/i, "")) : (m.message ?? (m.state === "off" ? "Not loaded: no function uses it." : stem));
    const e = document.getElementById(`engine_${id}_text`);
    if (e)
        e.textContent = line;
}
export const engineCards = {
    init() {
        views.onOr(render);
        void onEvent("model:status", (e) => showLocal("device_speech", e.payload));
        void onEvent("llm:status", (e) => showLocal("device_ai", e.payload));
        render();
    },
    async load() {
        const m = await invoke("get_model_status");
        showLocal("device_speech", m.status);
        showLocal("device_ai", m.llm);
    },
};

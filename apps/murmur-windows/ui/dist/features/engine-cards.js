// Settings → Engines (pages/settings/engines.ts): each card's status badge.
// This PC's models come from `get_model_status` and their events; the
// connection engines show "Not set up" until saved, then the last Test
// (features/engines.ts and features/openrouter.ts report it here). A saved
// change of address or key forgets the result.
import { engineBadge, localModelBadge } from "../lib/engine-status.js";
import { invoke, onEvent } from "../lib/ipc.js";
import { views } from "../lib/views.js";
const tested = { server: null, own_ai: null, openrouter: null };
/** The saved address or key each result is for. */
const testedFor = { server: "", own_ai: "", openrouter: "" };
function show(id, [text, kind]) {
    const b = document.getElementById(`engine_badge_${id}`);
    if (!b)
        return;
    b.textContent = text;
    b.className = `fl-badge fl-badge-${kind}`;
}
function savedSetup(id) {
    if (id === "server")
        return views.dev?.form.host ?? "";
    if (id === "own_ai")
        return views.or?.cleanup.custom.base_url ?? "";
    return views.or?.key.set ? views.or.key.masked : "";
}
function render() {
    for (const id of ["server", "own_ai", "openrouter"]) {
        const s = savedSetup(id);
        if (s !== testedFor[id]) {
            testedFor[id] = s;
            tested[id] = null;
        }
        show(id, engineBadge(s !== "", tested[id]));
    }
}
/** A Test finished (or the server's last health check came in). */
export function testResult(id, ok) {
    testedFor[id] = savedSetup(id);
    tested[id] = ok;
    render();
}
function showLocal(id, m) {
    show(id, localModelBadge(m.state));
    const stem = (m.path ?? "").split(/[\\/]/).pop() ?? "";
    const line = m.message ?? (m.state === "off" ? "Off: AI cleanup uses the formatting rules only." : stem);
    const e = document.getElementById(`engine_${id}_text`);
    if (e)
        e.textContent = line;
}
export const engineCards = {
    init() {
        views.onDev(render);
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

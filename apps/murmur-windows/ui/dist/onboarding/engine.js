// Setup step 2: where speech runs (this PC, the Murmur server or the cloud), with the server fields.
import { devStore } from "../lib/dev-store.js";
import { $, el } from "../lib/dom.js";
import { invoke } from "../lib/ipc.js";
import { setupCloudCopy } from "../lib/provider-names.js";
import { views } from "../lib/views.js";
import { savedSpeech, speechEngine } from "./rerun.js";
import { chooseFunction, errText, has, refreshDev, saveKey, showCounter, srcView, st, status } from "./state.js";
const ENGINE_ROUTE = { pc: "client", server: "server", cloud: "cloud" };
/** The cloud card is the AI server (D96): speech is on it, or on neither cloud engine and it was when setup opened (D252). */
export function cloudIsOwn() {
    const e = speechEngine();
    return e === "own_ai" || (e !== "openrouter" && st.cloudOwn);
}
export function pickEngine(e) {
    if (!has(e))
        return;
    st.engine = e;
    renderEngine();
}
export function renderEngine() {
    for (const b of document.querySelectorAll("#onboarding [data-ob-engine]")) {
        const id = b.dataset.obEngine;
        const on = id === st.engine;
        b.setAttribute("aria-checked", String(on));
        b.classList.toggle("is-on", on);
        b.disabled = !has(id);
        b.querySelector("[data-ob-na]").hidden = has(id);
        b.querySelector("[data-ob-rec]").hidden = id !== st.recEngine;
    }
    // D96: the cloud card names the AI server when speech runs there.
    const copy = setupCloudCopy(cloudIsOwn() ? "custom" : "openrouter");
    const card = document.querySelector('#onboarding [data-ob-engine="cloud"]');
    if (card) {
        card.querySelector(".lw-ob-card-title").textContent = copy.sttTitle;
        card.querySelector(".lw-ob-card-desc").textContent = copy.sttDesc;
        card.querySelector(".lw-ob-facts").replaceChildren(...copy.sttFacts.map((f) => el("span", undefined, f)));
    }
    placeServerForm();
    $("ob_cloud_detail").hidden = st.engine !== "cloud" || cloudIsOwn();
    $("ob_engine_hint").textContent = "";
    showCounter();
}
export async function testServer() {
    const host = $("ob_host").value.trim();
    const form = devStore.form({ host, token: $("ob_token").value.trim() });
    status("ob_server_status", "Connecting…");
    try {
        const h = await invoke("dev_test_connection", { form });
        if (h.ok) {
            st.serverAiUrl = h.ai_server ?? "";
            status("ob_server_status", `Connected${h.server ? ` to ${h.server}` : ""}${h.rtt_ms ? ` · ${h.rtt_ms.median} ms` : ""}.`, true);
        }
        else
            status("ob_server_status", h.message ?? h.error ?? "No answer.", false);
    }
    catch (e) {
        status("ob_server_status", errText(e), false);
    }
}
/** Save the server fields (address + token) with `patch`; errors go next to them. */
async function saveServer(patch) {
    $("ob_host_err").textContent = "";
    $("ob_token_err").textContent = "";
    const host = $("ob_host").value.trim();
    if (!host) {
        $("ob_host_err").textContent = "Type the Murmur server's address.";
        $("ob_host").focus();
        return false;
    }
    try {
        const token = $("ob_token").value.trim();
        await devStore.save({ ...patch, host, token });
        if (token)
            st.tokenSaves += 1;
        $("ob_token").value = "";
        return true;
    }
    catch (e) {
        if (Array.isArray(e)) {
            for (const f of e) {
                const slot = document.getElementById(`ob_${f.field}_err`);
                if (slot)
                    slot.textContent = f.message;
                else
                    status("ob_server_status", f.message, false);
            }
        }
        else
            status("ob_server_status", String(e), false);
        return false;
    }
}
/** "Connect" on step 4: save the server (downloads only; speech keeps its route), then test it. */
export async function connectServer() {
    if (await saveServer({}))
        await testServer();
}
/** Step 2's server fields live on step 2, or on step 4 while "Murmur server" is picked with none saved. */
export function placeServerForm() {
    const form = $("ob_server_detail");
    const here = st.step === "cleanup" ? st.step : "engine";
    const slot = document.querySelector(`#onboarding [data-ob-server-slot="${here}"]`);
    if (slot && form.parentElement !== slot)
        slot.append(form);
    form.hidden = here === "engine" ? st.engine !== "server" : !srcView().serverForm;
    $("ob_test_conn").textContent = here === "engine" ? "Test" : "Connect";
    $("ob_server_help").textContent =
        here === "engine" ? "No server yet? Pick This PC above, or" : "No server yet? Download from Hugging Face, or";
}
/** Continue on the engine step: turn the picked engine on and put it first. */
export async function applyEngine() {
    const dev = views.dev;
    if (!dev)
        return true;
    if (engineKept())
        return true;
    const order = [ENGINE_ROUTE[st.engine], ...dev.form.route_order.filter((r) => r !== ENGINE_ROUTE[st.engine])];
    if (st.engine === "pc") {
        // An unset server would only add a "not set up" warning.
        await devStore.save({ allow_client: true, allow_server: dev.form.allow_server && !!dev.form.host, route_order: order });
        return speechOn("device");
    }
    if (st.engine === "server")
        return (await saveServer({ allow_server: true, route_order: order })) && speechOn("server");
    // The AI server is set up in Settings → Engines and needs no yes (D121); a refusal shows by Continue.
    if (cloudIsOwn()) {
        await chooseFunction("speech", "own_ai");
        return true;
    }
    // OpenRouter speech: key + this use's consent (D18/D28), then cloud first.
    if (!(await saveKey("ob_stt_key", "ob_cloud_status")))
        return false;
    if (!$("ob_stt_consent").checked) {
        status("ob_cloud_status", "Tick “Send my audio to OpenRouter” to use it.", false);
        return false;
    }
    const s = views.or?.stt;
    try {
        const v = await invoke("dev_or_set_stt", {
            form: { allow: true, consent: true, language: s?.language ?? "", send_dictionary: s?.send_dictionary ?? true, stt_path: s?.stt_path ?? "" },
        });
        views.setOr(v);
        await refreshDev();
        if (views.dev && views.dev.form.route_order[0] !== "cloud")
            await devStore.save({ route_order: order });
        // The tick above is OpenRouter's audio consent.
        await chooseFunction("speech", "openrouter", true);
        status("ob_cloud_status", "");
        return true;
    }
    catch (e) {
        status("ob_cloud_status", errText(e), false);
        return false;
    }
}
/** D177: Speech to text runs on the picked engine (Settings → Functions' write). */
async function speechOn(engine) {
    try {
        await chooseFunction("speech", engine);
        return true;
    }
    catch (e) {
        status(engine === "server" ? "ob_server_status" : "ob_cloud_status", errText(e), false);
        return false;
    }
}
/** Step 2 on a re-run with the engine speech is on now picked and nothing new typed: Continue saves nothing. */
function engineKept() {
    if (!st.rerunSnapshot || st.engine !== savedSpeech())
        return false;
    if (st.engine === "server") {
        return $("ob_host").value.trim() === (views.dev?.form.host.trim() ?? "") && !$("ob_token").value.trim();
    }
    if (st.engine === "cloud")
        return cloudIsOwn() || (!$("ob_stt_key").value.trim() && $("ob_stt_consent").checked);
    return true;
}

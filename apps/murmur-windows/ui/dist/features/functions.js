// Settings → Functions (D177, pages/settings/functions.ts): each row's
// engine (the trailing value) and, on each function's page, its engine
// dropdown from `dev_functions_get` (engines not set up are
// disabled, with a "Set up" link to Engines), saved at once with
// `dev_function_set`. OpenRouter asks its consent first, and a pick that
// moves other functions asks once (the dialogs of Engines → OpenRouter). Read aloud shows only its engine's voice options.
// Each page's read-only "Now: <engine> · <model>" line and its unencrypted
// warning come from the same map, published as `views.fns` for the pages
// that summarise it (Home, Data and privacy, OpenRouter, the sidebar card).
import { $, askDialog, setStatus } from "../lib/dom.js";
import { invoke } from "../lib/ipc.js";
import { prefsStore } from "../lib/prefs-store.js";
import { views } from "../lib/views.js";
import { engineLabel } from "../lib/engine-status.js";
import { OWN_AI_SERVER_FULL } from "../lib/provider-names.js";
import { fnNow, unencryptedLine } from "../lib/privacy-rows.js";
import { CONFIRM, confirmMoves, showOr } from "./openrouter.js";
let tiles = [];
/** What privacy-rows needs besides the map, from the views and prefs. */
export function fnCtx() {
    const p = prefsStore.get();
    // shortcut: the default AI model (no file set) has no name here; read llm:status if it needs one.
    const ai = (p?.llm_model_path ?? "").split(/[\\/]/).pop()?.replace(/\.gguf$/i, "") ?? "";
    return {
        host: views.dev?.form.host ?? "",
        or: views.or,
        pcSpeech: p?.asr_engine === "parakeet" ? "Parakeet" : "Whisper",
        pcAi: ai,
        rulesOnly: p?.cleanup_level === "none",
    };
}
/** `picked`: the dropdown just saved, refilled even though it has focus. */
function render(picked) {
    for (const t of tiles) {
        const sel = document.getElementById(`fn_engine_${t.function}`);
        if (!sel)
            continue;
        // The row's value always follows; a focused dropdown is refilled only once saved.
        const value = $(`fn_value_${t.function}`);
        value.textContent = t.engine ? engineLabel(t.engine) : t.options.every((o) => o.missing) ? "Set up" : "Off";
        value.classList.toggle("is-off", !t.engine);
        $(`fn_now_${t.function}`).textContent = fnNow(t, fnCtx());
        $(`fn_warn_${t.function}`).textContent = unencryptedLine(t, fnCtx());
        if (document.activeElement === sel && sel !== picked)
            continue;
        const opts = t.options.map((o) => {
            // D198: the full name where the two servers sit side by side.
            const name = o.engine === "own_ai" ? OWN_AI_SERVER_FULL : engineLabel(o.engine);
            const opt = new Option(o.missing ? `${name} · ${o.missing}` : name, o.engine);
            opt.disabled = !!o.missing && o.engine !== t.engine;
            return opt;
        });
        if (!t.engine) {
            // Off (D177): nothing ran it at the migration; it fails named until picked.
            const none = new Option(t.automatic ? "Choose an engine" : "Off", "");
            none.disabled = true;
            opts.unshift(none);
        }
        sel.replaceChildren(...opts);
        sel.value = t.engine ?? "";
        $(`fn_setup_${t.function}`).hidden = !t.options.some((o) => o.missing);
    }
    showVoiceRows();
}
/** Read aloud: the voice list for this PC or the Murmur server, the model fields for the own AI server. */
function showVoiceRows() {
    const e = tiles.find((t) => t.function === "read_aloud")?.engine ?? "device";
    for (const r of document.querySelectorAll("[data-fn-own]"))
        r.hidden = e !== "own_ai";
    for (const r of document.querySelectorAll("[data-fn-voice]"))
        r.hidden = e === "own_ai";
    for (const o of $("read_aloud_voice").options) {
        o.hidden = o.value !== "" && o.value.startsWith("server:") !== (e === "server");
    }
}
async function load() {
    try {
        tiles = await invoke("dev_functions_get");
        render();
        views.setFns(tiles);
    }
    catch {
        // Unknown, never "nothing leaves": the summaries show neutral copy.
        views.setFns(null);
    }
}
/** Save one dropdown. A pick that moves other functions (one cloud
 *  provider) or lands on OpenRouter without its consent asks once, then
 *  tries again; cancel changes nothing. */
async function picked(f, sel) {
    const engine = sel.value;
    const set = (answered) => invoke("dev_function_set", { function: f, engine, answered });
    try {
        let r;
        let answered = "";
        // The error is the question to ask; the yes sends it back word for word,
        // so the backend knows the user saw exactly what changes.
        for (;;) {
            try {
                r = await set(answered);
                break;
            }
            catch (e) {
                const msg = String(e);
                if (msg === answered)
                    throw e;
                const audio = f === "speech" || f === "meetings";
                let ok;
                if (msg.startsWith(CONFIRM))
                    ok = await confirmMoves(msg.slice(CONFIRM.length));
                else if (!msg.startsWith("Accept sending"))
                    throw e;
                else if (audio)
                    ok = await askDialog("or_stt_consent_dlg", "or_stt_consent_ok", "or_stt_consent_cancel");
                else
                    ok = await askDialog("or_cleanup_consent_dlg", "or_cleanup_consent_ok", "or_cleanup_consent_cancel");
                if (!ok) {
                    render(sel);
                    return;
                }
                answered = msg;
            }
        }
        tiles = r;
        views.setFns(tiles);
        setStatus(`fn_msg_${f}`, "Saved", true);
        // The old lists, the AI model switch and Read aloud's voice changed with it.
        await prefsStore.load();
        views.setDev(await invoke("dev_get"));
        if (views.or)
            showOr(await invoke("dev_or_get"));
    }
    catch (e) {
        setStatus(`fn_msg_${f}`, String(e), false);
    }
    render(sel);
}
export const functions = {
    init() {
        for (const sel of document.querySelectorAll("[data-function]")) {
            sel.addEventListener("change", () => void picked(sel.dataset.function ?? "", sel));
        }
        // A key, address or model saved elsewhere can set an engine up.
        views.onDev(() => void load());
        views.onOr((v) => {
            // The one-time notices (e.g. this PC no longer takes over from the Murmur server).
            $("fn_notice_box").hidden = !v?.notice;
            $("fn_notice").textContent = v?.notice ?? "";
            void load();
        });
        $("fn_notice_ok").addEventListener("click", () => void invoke("dev_or_ack_notice").then(showOr, () => undefined));
        prefsStore.subscribe(() => render());
    },
    load,
    shown(page, opened) {
        // The list and every function's page (D194).
        if (opened && document.querySelector(`#page_${page} [data-function], #page_${page} [id^="fn_value_"]`))
            void load();
    },
};

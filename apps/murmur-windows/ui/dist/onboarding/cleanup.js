// Setup step 4: AI cleanup (rules, this PC, your server, the cloud or your own AI server).
import { $ } from "../lib/dom.js";
import { mb, models, pickPath, recommendedLlm } from "../features/models.js";
import { invoke } from "../lib/ipc.js";
import { failText } from "../lib/format.js";
import { KEY_FOR_ANOTHER_ADDRESS, addressValue, modelsArgs, ownServerFirst, pickCleanupModel, plainHttpLine } from "../lib/own-ai-server.js";
import { sourceHint } from "../lib/model-source.js";
import { prefsStore } from "../lib/prefs-store.js";
import { doesNotFit, fitText, fitWarning, machineLine } from "../lib/machine-fit.js";
import { cloudMissingLine, enginesFor, levelWhenOn, recommendedCleanup, serverOption } from "../lib/setup-cleanup.js";
import { views } from "../lib/views.js";
import { engines as cleanupEngines } from "../features/ai.js";
import { errText, hasCleanup, keySet, own, panel, refreshDev, serverFacts, srcView, st, status } from "./state.js";
import { placeServerForm } from "./engine.js";
import { renderProgress } from "./model.js";
const SAMPLE = {
    rules: "So lunch is Thursday.",
    pc: "Lunch is on Thursday.",
    server: "Lunch is on Thursday.",
    cloud: "Lunch is on Thursday.",
    own: "Lunch is on Thursday.",
};
/** Step 4's "Download from: Your server | Hugging Face" (D79) and the server fields under it. */
function renderSource(dl) {
    const v = srcView();
    const box = panel("cleanup").querySelector("[data-ob-src-box]");
    box.hidden = !dl && !v.serverButton;
    for (const b of box.querySelectorAll("[data-ob-src]")) {
        const on = b.dataset.obSrc === v.shown;
        b.hidden = b.dataset.obSrc === "server" && !v.serverButton;
        b.classList.toggle("is-on", on);
        b.setAttribute("aria-checked", String(on));
    }
    box.querySelector("[data-ob-src-hint]").textContent = sourceHint(v, views.dev?.form.host.trim() ?? "");
    placeServerForm();
    return v;
}
/** "Choose file" for the cleanup model: the native picker fills the field. */
export async function pickLlm() {
    try {
        const p = await pickPath("file", "Choose an AI cleanup model", [{ name: "GGUF model", pattern: "*.gguf" }, { name: "All files", pattern: "*.*" }]);
        if (p)
            $("ob_llm_path").value = p;
    }
    catch (e) {
        console.error("pick_path", e);
    }
}
export function pickCleanup(c) {
    if (!hasCleanup(c))
        return;
    st.cleanup = c;
    st.cleanupPicked = true;
    renderCleanup();
    // The consent (and what's missing) sits under the options: bring it into
    // view, or at 1040 x 675 it stays below the footer unseen.
    if (c === "cloud")
        $("ob_or_detail").scrollIntoView({ block: "nearest" });
    if (c === "own")
        $("ob_own_detail").scrollIntoView({ block: "nearest" });
}
export function llmLine(s) {
    switch (s?.state) {
        case "ready":
            return `Ready: ${s.path ?? ""}`;
        case "loading":
            return `Loading ${s.path ?? ""}…`;
        case "missing":
            return `Not found: ${s.path ?? ""}. Put the file there or type where it is.`;
        case "plugin_missing":
            return `The cleanup engine is missing next to the app: ${s.message ?? ""}`;
        case "failed":
            return `Could not load it: ${s.message ?? ""}`;
        default:
            return "Empty = the default file in your models folder.";
    }
}
/** The options: selected, Recommended, and "Your server" shown only with a server engine, disabled with
 *  the reason until a server is saved (step 2). Redrawn when the server or its cleanup status changes. */
export function renderCleanupOptions() {
    const facts = serverFacts();
    const server = serverOption(facts);
    // This PC is recommended only when the table picks a cleanup model for it (8 GB RAM, D117).
    const pcFits = models.machine()?.cleanup !== null;
    const rec = recommendedCleanup(facts, hasCleanup("pc"), pcFits);
    for (const b of document.querySelectorAll("#onboarding [data-ob-cleanup]")) {
        const id = b.dataset.obCleanup;
        const on = id === st.cleanup;
        b.setAttribute("aria-checked", String(on));
        b.classList.toggle("is-on", on);
        b.disabled = !hasCleanup(id);
        // "Not in this build" is for a missing engine; the server option says why instead.
        b.querySelector("[data-ob-na]").hidden = id === "server" || hasCleanup(id);
        b.querySelector("[data-ob-rec]").hidden = id !== rec || !hasCleanup(id);
        if (id !== "server")
            continue;
        b.hidden = server.hidden;
        const reason = b.querySelector("[data-ob-reason]");
        reason.textContent = server.reason;
        reason.hidden = !server.reason;
        b.querySelector("[data-ob-desc]").hidden = !!server.reason;
    }
}
export function renderCleanup() {
    renderCleanupOptions();
    $("ob_sample").textContent = SAMPLE[st.cleanup];
    $("ob_llm_detail").hidden = st.cleanup !== "pc";
    $("ob_or_detail").hidden = st.cleanup !== "cloud";
    $("ob_own_detail").hidden = st.cleanup !== "own";
    renderCloudConsent();
    renderOwn();
    status("ob_cleanup_status", "");
    renderLlmModel();
}
/** The cleanup model's file field, its status and the Download row (redrawn as downloads and prefs change). */
export function renderLlmModel() {
    const p = prefsStore.get();
    const path = $("ob_llm_path");
    if (p && document.activeElement !== path)
        path.value = p.llm_model_path ?? "";
    if (st.info)
        path.placeholder = st.info.default_llm_path;
    $("ob_llm_status").textContent = llmLine(st.info?.llm);
    renderLlmDownload();
}
/**
 * The cleanup model setup offers: the machine-class table's pick for this PC
 * (D117: RAM and the graphics chip), else the CPU pick. Below 8 GB RAM the
 * table picks none; the CPU pick is still offered, marked as not fitting.
 */
export function llmEntry() {
    const list = models.catalog().filter((c) => c.engine === "llm");
    return recommendedLlm(list, false) ?? list.find((c) => c.recommended);
}
/** Step 4's "Download from" and Download row for the cleanup model (D79), as on step 3. */
function renderLlmDownload() {
    const e = llmEntry();
    const v = renderSource(!!e?.available);
    $("ob_llm_hf").hidden = !v.hfLinks;
    const row = $("ob_llm_dl");
    row.hidden = !e;
    if (!e)
        return;
    const busy = models.busy(e.id);
    const missing = models.notOnServer(e) && !e.installed;
    $("ob_llm_dl_title").textContent = e.title;
    // Setup's own words: the catalogue's description talks about GPUs.
    const machine = models.machine();
    const fits = fitText(machine, e.id);
    $("ob_llm_dl_desc").textContent = missing
        ? `${mb(e.size)}. Your server doesn't have this one. Ask whoever runs it to add it, or switch to Hugging Face.`
        : doesNotFit(machine, e.id)
            ? `${fitWarning(machine, e.id, e.title)} ${machineLine(machine)}.`
            : `${fits || "Works on any PC"} · ${mb(e.size)}${e.installed ? " · downloaded and checked" : ""}`;
    $("ob_llm_missing").hidden = !missing || busy;
    const start = $("ob_llm_dl_start");
    start.hidden = !v.downloads || !models.canStart(e) || e.installed || busy;
    start.disabled = models.busy();
    start.textContent = models.progress(e.id)?.state === "error" ? "Try again" : "Download";
    $("ob_llm_dl_cancel").hidden = !busy;
    renderProgress($("ob_llm_dl_box"), $("ob_llm_dl_bar"), $("ob_llm_dl_line"), e, busy);
}
/**
 * The Cloud option's consent (OpenRouter, D28): setup asks only for consent;
 * the key is added in Settings → AI provider. The own AI server has its own
 * option and no consent (D121).
 */
export function renderCloudConsent() {
    $("ob_clean_consent_title").textContent = "Send my dictated text to OpenRouter";
    $("ob_clean_consent_desc").textContent =
        "Your words go to openrouter.ai as text, to zero-retention providers only. Your voice is not sent unless Cloud speech to text is also on.";
    // Shown with the option, before Continue moves on: Cloud would be on but
    // skipped until then, and the next cleaner would run instead.
    const missing = $("ob_cloud_missing");
    const line = cloudMissing();
    missing.textContent = line ?? "";
    missing.hidden = !line;
}
/** What setup's Cloud option would still need before it cleans (null = nothing). */
function cloudMissing() {
    return cloudMissingLine({ provider: "openrouter", keySet: keySet(), baseUrl: "", model: "" });
}
/** OpenRouter's saved cleanup consent (the Cloud option's tick). */
export function cloudConsent() {
    return !!views.or?.cleanup.consent;
}
// ---- D121: your own AI server
/** The address the Murmur server recommends: from its last hello, else this run's Test. */
function recommendedAiUrl() {
    return views.or?.cleanup.status.server_ai_url || st.serverAiUrl;
}
/** The address field (saved, typed or recommended), the saved key's hint and the http line. */
export function renderOwn() {
    const cu = views.or?.cleanup.custom;
    const url = $("ob_ai_url");
    const address = addressValue(cu?.base_url ?? "", own.typed, recommendedAiUrl());
    if (document.activeElement !== url && address !== null)
        url.value = address;
    const key = $("ob_ai_key");
    key.placeholder = cu?.key.set ? `saved ${cu.key.masked}` : "sk-…";
    const http = plainHttpLine(url.value);
    $("ob_ai_http").textContent = http;
    $("ob_ai_http").hidden = !http;
}
/**
 * Ask the typed address for its models (typed key, else the saved one, D52).
 * A good answer fills the model list with a preselection and offers the
 * speech model (off). The same address and key are not asked twice.
 */
export async function testOwn() {
    const baseUrl = $("ob_ai_url").value.trim();
    if (!baseUrl) {
        status("ob_cleanup_status", "Type your AI server's address.", false);
        return false;
    }
    const args = modelsArgs(baseUrl, $("ob_ai_key").value);
    const sig = `${baseUrl}\n${args.key ?? ""}`;
    if (own.tested === sig)
        return true;
    own.tested = "";
    status("ob_cleanup_status", "Connecting…");
    try {
        const r = await invoke("dev_or_custom_models", args);
        // The saved key belongs to another address: it is not sent here (D121).
        if (r.error === "consent_needed") {
            status("ob_cleanup_status", KEY_FOR_ANOTHER_ADDRESS, false);
            return false;
        }
        if (!r.models) {
            $("ob_ai_model_row").hidden = true;
            $("ob_ai_stt_row").hidden = true;
            status("ob_cleanup_status", `Could not reach it: ${failText(r.error, r.message)}`, false);
            return false;
        }
        const sel = $("ob_ai_model");
        own.speech = r.speech_models ?? [];
        sel.replaceChildren(...r.models.map((id) => new Option(id, id)));
        sel.value = pickCleanupModel(r.models, own.speech, views.or?.cleanup.custom.model ?? "");
        $("ob_ai_model_row").hidden = r.models.length === 0;
        $("ob_ai_stt_row").hidden = own.speech.length === 0;
        $("ob_ai_stt_desc").textContent = own.speech.length ? `With ${own.speech[0]}. Off: speech stays where step 2 put it.` : "";
        if (r.models.length === 0) {
            status("ob_cleanup_status", "Connected, but the server lists no models. Add one to it first.", false);
            return false;
        }
        own.tested = sig;
        status("ob_cleanup_status", `Connected · ${r.models.length} model${r.models.length === 1 ? "" : "s"}.`, true);
        return true;
    }
    catch (e) {
        status("ob_cleanup_status", errText(e), false);
        return false;
    }
}
/** Continue with your own AI server: once it answered, the typed key (bound
 *  to this address), address and model saved, then it cleans first (D121, no consent). */
async function applyOwn(level) {
    if (!(await testOwn()))
        return false;
    const key = $("ob_ai_key");
    const baseUrl = $("ob_ai_url").value.trim();
    if (key.value.trim()) {
        await invoke("dev_cloud_set_custom_key", { key: key.value.trim(), baseUrl });
        key.value = "";
        own.tested = "";
    }
    const stt = $("ob_ai_stt").checked && own.speech.length > 0;
    const cu = views.or?.cleanup.custom;
    views.setOr(await invoke("dev_or_set_custom_cleanup", {
        form: {
            provider: "custom",
            base_url: baseUrl,
            model: $("ob_ai_model").value,
            timeout_ms: cu?.timeout_ms ?? 4000,
            consent: false,
            stt_model: stt ? own.speech[0] : null,
            // Setting up your own server moves the cloud functions to it (D177): nothing leaves for a third party.
            confirm: true,
        },
    }));
    // First in the cleanup order, the rest after it as fallbacks (also on a re-run).
    views.setOr(await invoke("dev_or_set_cleanup", { form: { ...cleanupForm(true, false), order: ownServerFirst(cleanupEngines()) } }));
    if (stt) {
        const s = views.or?.stt;
        views.setOr(await invoke("dev_or_set_stt", {
            form: { allow: true, consent: false, language: s?.language ?? "", send_dictionary: s?.send_dictionary ?? true, stt_path: s?.stt_path ?? "" },
        }));
        await refreshDev();
    }
    await prefsStore.save({ cleanup_level: level, spoken_cleanup: true, raw_mode: false });
    return true;
}
/** Switch the saved provider (its own fields kept): Cloud is OpenRouter, Keep
 *  may put back either. `consent`: OpenRouter's tick, needed while cleanup is
 *  on. A switch turns the other provider's cloud speech off (D78). */
export async function setProvider(provider, consent) {
    const c = views.or?.cleanup;
    if (!c || c.provider === provider)
        return;
    // D177: moving functions to OpenRouter is confirmed on Settings → Functions only, never here.
    const confirm = provider === "custom";
    try {
        views.setOr(await invoke("dev_or_set_custom_cleanup", {
            form: { provider, base_url: c.custom.base_url, model: c.custom.model, timeout_ms: c.custom.timeout_ms, consent, stt_model: null, confirm },
        }));
    }
    catch (e) {
        const msg = String(e);
        if (!msg.startsWith("Confirm: "))
            throw e;
        throw `${msg.slice("Confirm: ".length)} Choose OpenRouter for them on Settings → Functions.`;
    }
}
export function cleanupForm(allow, consent) {
    const c = views.or?.cleanup;
    return {
        allow,
        consent,
        // Choosing Cloud here makes it the first cleaner (D36); otherwise
        // the cleanup order is kept (undefined = keep).
        order: allow ? ["cloud", "local", "server"] : undefined,
        sort: c?.sort ?? "latency",
        timeout_ms: c?.timeout_ms ?? 2500,
    };
}
export async function applyCleanup() {
    const p = prefsStore.get();
    if (!p)
        return true;
    if (cleanupKept())
        return true;
    const level = levelWhenOn(p.cleanup_level);
    // Read before the saves below: each one redraws the step from the saved prefs.
    const llmPath = $("ob_llm_path").value.trim() || null;
    try {
        if (st.cleanup === "own")
            return await applyOwn(level);
        if (st.cleanup === "cloud") {
            if (!$("ob_clean_consent").checked) {
                status("ob_cleanup_status", `Tick “${$("ob_clean_consent_title").textContent ?? ""}” to use it.`, false);
                return false;
            }
            // OpenRouter; a missing key is added in Settings → AI provider
            // (until then Cloud is on but skipped, and the next cleaner runs).
            await setProvider("openrouter", true);
            views.setOr(await invoke("dev_or_set_cleanup", { form: cleanupForm(true, true) }));
            await prefsStore.save({ cleanup_level: level, spoken_cleanup: true, raw_mode: false });
            return true;
        }
        // Rules, this PC or your server: Cloud cleanup off if it was on.
        if (views.or?.supported && views.or.cleanup.allow) {
            views.setOr(await invoke("dev_or_set_cleanup", { form: cleanupForm(false, false) }));
        }
        // Your server / this PC first in the D36 cleanup order, through the same
        // command as Settings → AI cleanup's switches (features/ai.ts).
        const order = enginesFor(st.cleanup, cleanupEngines());
        if (order)
            views.setOr(await invoke("dev_cleanup_set_engines", { engines: order }));
        if (st.cleanup === "server") {
            // This PC's switch stays as it was: a backup when it is on.
            await prefsStore.save({ cleanup_level: level, spoken_cleanup: true, raw_mode: false });
        }
        else if (st.cleanup === "rules") {
            await prefsStore.save({ llm_enabled: false, cleanup_level: "none", spoken_cleanup: true, raw_mode: false });
        }
        else {
            await prefsStore.save({
                llm_enabled: true,
                cleanup_level: level,
                spoken_cleanup: true,
                raw_mode: false,
                llm_model_path: llmPath,
            });
        }
        return true;
    }
    catch (e) {
        status("ob_cleanup_status", errText(e), false);
        return false;
    }
}
/** Step 4 on a re-run with the saved option still picked (and, on this PC, the same model file): Continue saves nothing. */
function cleanupKept() {
    const b = st.rerunSnapshot;
    if (!b || st.cleanup !== b.cfg.cleanup)
        return false;
    if (st.cleanup === "pc")
        return ($("ob_llm_path").value.trim() || null) === (prefsStore.get()?.llm_model_path ?? null);
    if (st.cleanup === "cloud")
        return $("ob_clean_consent").checked;
    if (st.cleanup === "own")
        return !own.typed && !$("ob_ai_key").value.trim() && $("ob_ai_model").value === (views.or?.cleanup.custom.model ?? "");
    return true;
}

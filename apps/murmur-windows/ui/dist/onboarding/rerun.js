// A re-run of setup (D95): the line saying what Finish changes, and Keep to put it back.
import { $ } from "../lib/dom.js";
import { hebrewEntry, models } from "../features/models.js";
import { devStore } from "../lib/dev-store.js";
import { invoke } from "../lib/ipc.js";
import { languageNames } from "../lib/model-pages.js";
import { prefsStore } from "../lib/prefs-store.js";
import { PARAKEET_TITLE, whisperRow } from "../lib/setup-model.js";
import { CARD_OF, changesLine, savedEngine, setupChanges } from "../lib/setup-diff.js";
import { providerOf } from "../lib/provider-names.js";
import { views } from "../lib/views.js";
import { engines as cleanupEngines } from "../features/ai.js";
import { chooseFunction, chosenFunctions, errText, has, savedCleanup, st } from "./state.js";
import { activeModel } from "./model.js";
import { cleanupForm, cloudConsent } from "./cleanup.js";
import { renderTry } from "./try.js";
/** The engine speech is on now (an address counts trimmed, as everywhere). */
export function speechEngine() {
    const dev = views.dev?.form;
    if (!dev)
        return null;
    const chosen = views.fns?.find((t) => t.function === "speech")?.engine;
    return savedEngine({ route_order: dev.route_order, allow_client: dev.allow_client, allow_server: dev.allow_server, host: dev.host, cloudStt: !!views.or?.stt.allow, own: providerOf(views.or) === "custom", chosen });
}
/** Its card on step 2. */
export function savedSpeech() {
    const e = speechEngine();
    return e && CARD_OF[e];
}
/** Names for the line only; choices are compared as saved. */
const LABELS = {
    modelName: (m) => (m.asr_engine === "parakeet" ? PARAKEET_TITLE : whisperRow(m.model_path, models.catalog()).title),
    hebrewName: (model) => hebrewEntry(model)?.title ?? model,
    languageNames,
};
/** Setup's choices as the saved settings have them now. */
function savedConfig() {
    const p = prefsStore.get();
    return {
        engine: speechEngine(),
        host: views.dev?.form.host.trim() ?? "",
        tokenSaves: st.tokenSaves,
        model: has("pc") && p ? { asr_engine: p.asr_engine, model_path: p.model_path, parakeet_model_dir: p.parakeet_model_dir } : null,
        source: p?.model_source ?? "",
        cleanup: savedCleanup(),
        llmPath: p?.llm_model_path ?? null,
        ptt: p?.shortcuts.ptt || "Right Alt",
        mic: p?.microphone ?? null,
        // Setup's folder import (features/model-folder.ts) sets these too.
        hebrew: p ? { model: p.hebrew_model ?? "", dir: p.hebrew_model_dir ?? null } : undefined,
        lid: p?.lid_model_path ?? null,
        language: p ? { codes: [...p.languages], keyboard: p.keyboard_language === true } : undefined,
    };
}
export async function snapshot() {
    const dev = views.dev?.form;
    const or = views.or;
    const p = prefsStore.get();
    // The saved server (address and token) is kept by the backend, so Keep can put it back without the token ever reaching this page.
    if (has("server"))
        await invoke("setup_server_snapshot").catch((e) => console.error("setup_server_snapshot", e));
    return {
        cfg: savedConfig(),
        functions: await chosenFunctions(),
        dev: { allow_client: !!dev?.allow_client, allow_server: !!dev?.allow_server, route_order: [...(dev?.route_order ?? [])] },
        stt: or?.supported ? { ...or.stt } : null,
        cleanup: or?.supported
            ? { allow: or.cleanup.allow, consent: cloudConsent(), engines: cleanupEngines().map((e) => ({ ...e })) }
            : null,
        prefs: p
            ? {
                asr_engine: p.asr_engine,
                model_path: p.model_path,
                parakeet_model_dir: p.parakeet_model_dir,
                model_source: p.model_source,
                llm_enabled: p.llm_enabled,
                cleanup_level: p.cleanup_level,
                raw_mode: p.raw_mode,
                llm_model_path: p.llm_model_path,
                shortcuts: { ...p.shortcuts },
                microphone: p.microphone,
                hebrew_model: p.hebrew_model,
                hebrew_model_dir: p.hebrew_model_dir ?? null,
                lid_model_path: p.lid_model_path ?? null,
                languages: [...p.languages],
                keyboard_language: p.keyboard_language === true,
            }
            : {},
    };
}
export function changes() {
    return st.rerunSnapshot ? setupChanges(st.rerunSnapshot.cfg, savedConfig(), LABELS) : [];
}
/** Step 5 on a re-run: the line saying what Finish leaves changed, with Keep / Change. */
export function renderSummary() {
    const box = $("ob_summary");
    box.hidden = !st.rerunSnapshot;
    if (!st.rerunSnapshot)
        return;
    const list = changes();
    $("ob_summary_text").textContent = changesLine(list);
    $("ob_summary_keep").hidden = !list.length;
    $("ob_summary_change").hidden = !list.length;
}
/** Keep: put back what each changed choice had when setup opened. */
export async function keepBefore() {
    const b = st.rerunSnapshot;
    if (!b)
        return;
    const keys = new Set(changes().map((c) => c.key));
    const savedPrefs = (...ks) => Object.fromEntries(ks.filter((k) => k in b.prefs).map((k) => [k, b.prefs[k]]));
    try {
        // The server first: the route order below may name it.
        if (keys.has("host") || keys.has("token")) {
            views.setDev(await invoke("setup_server_restore"));
            st.tokenSaves = 0;
            $("ob_host").value = views.dev?.form.host ?? "";
        }
        if (keys.has("engine"))
            await devStore.save(b.dev);
        const back = {};
        if (keys.has("model"))
            Object.assign(back, savedPrefs("asr_engine", "model_path", "parakeet_model_dir"));
        if (keys.has("hebrew"))
            Object.assign(back, savedPrefs("hebrew_model", "hebrew_model_dir"));
        if (keys.has("lid"))
            Object.assign(back, savedPrefs("lid_model_path"));
        if (keys.has("language"))
            Object.assign(back, savedPrefs("languages", "keyboard_language"));
        if (keys.has("source"))
            Object.assign(back, savedPrefs("model_source"));
        if (keys.has("cleanup") || keys.has("llmPath")) {
            if (keys.has("cleanup") && b.cleanup && views.or) {
                if (views.or.cleanup.allow !== b.cleanup.allow) {
                    views.setOr(await invoke("dev_or_set_cleanup", { form: cleanupForm(b.cleanup.allow, b.cleanup.consent) }));
                }
                views.setOr(await invoke("dev_cleanup_set_engines", { engines: b.cleanup.engines }));
            }
            Object.assign(back, savedPrefs("llm_enabled", "cleanup_level", "raw_mode", "llm_model_path"));
        }
        // D177: the functions as they were; one that can't go back without a
        // confirm (it would move another, or OpenRouter asks) is left as is.
        // The AI server's audio consent is never a yes to OpenRouter (D252).
        const sttYes = !!b.stt?.consent && b.stt.provider !== "custom";
        const now = await chosenFunctions();
        const left = [];
        for (const [fn, key] of [["speech", "engine"], ["cleanup", "cleanup"]]) {
            const was = b.functions[fn];
            // `null` = it was off: put back too.
            if (!keys.has(key) || was === undefined || now[fn] === was)
                continue;
            await chooseFunction(fn, was, fn === "speech" && sttYes).catch(() => left.push(fn === "speech" ? "Speech to text" : "AI cleanup"));
        }
        // After speech is back: the consent asked for is that engine's.
        if (keys.has("engine") && !left.includes("Speech to text") && b.stt && views.or && views.or.stt.allow !== b.stt.allow) {
            const s = b.stt;
            views.setOr(await invoke("dev_or_set_stt", {
                form: { allow: s.allow, consent: sttYes, language: s.language, send_dictionary: s.send_dictionary, stt_path: s.stt_path },
            }));
        }
        if (left.length)
            $("ob_summary_text").textContent = `${left.join(" and ")}: choose it again under Settings → Functions.`;
        if (keys.has("ptt"))
            Object.assign(back, savedPrefs("shortcuts"));
        if (keys.has("mic"))
            Object.assign(back, savedPrefs("microphone"));
        if (Object.keys(back).length)
            await prefsStore.save(back);
    }
    catch (e) {
        $("ob_summary_text").textContent = errText(e);
        return;
    }
    if (b.cfg.engine)
        st.engine = CARD_OF[b.cfg.engine];
    st.cleanup = b.cfg.cleanup;
    st.cleanupPicked = false;
    st.modelPick = activeModel();
    st.pick = null;
    renderTry();
    renderSummary();
}

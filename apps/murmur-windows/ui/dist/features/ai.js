// AI cleanup: the cleanup level, the local model's file and the time
// limit on the AI cleanup settings page (design: SettingsCleanup.dc.html).
// Its engine is chosen on Settings → Functions (D177); setup still saves
// the D36 cleanup order with `dev_cleanup_set_engines` (engines() below).
import { $, el } from "../lib/dom.js";
import { invoke } from "../lib/ipc.js";
import { prefsStore } from "../lib/prefs-store.js";
import { cloudTimeout, noAiLevel, rulesAfterLevel, seconds, skippedWarning, timeoutNote } from "../lib/model-pages.js";
import { views } from "../lib/views.js";
import { setCloudTimeouts } from "./openrouter.js";
/** What each cleanup level does (D27), with the design's example of what is pasted. */
const LEVELS = {
    none: [
        "Rules only",
        'Punctuation, fillers, numbers and "scratch that" are handled by fixed rules on this PC. No AI model runs.',
        "So the meeting is on Thursday at 3 and bring the slides.",
    ],
    light: [
        "Light",
        "Removes fillers and fixes grammar and obvious slips. Keeps your wording.",
        "So the meeting is on Thursday at 3, and bring the slides.",
    ],
    medium: [
        "Medium",
        "Also smooths run-on sentences and corrections for clarity.",
        "The meeting is on Thursday at 3. Bring the slides.",
    ],
    high: [
        "High",
        "Also tightens wording and structure. Best for email and docs.",
        "Meeting: Thursday at 3 p.m. Please bring the slides.",
    ],
};
function showLevel() {
    const level = $("cleanup_level").value;
    for (const b of document.querySelectorAll("#level_seg [data-level]")) {
        const on = b.dataset.level === level;
        b.classList.toggle("is-on", on);
        b.setAttribute("aria-checked", String(on));
    }
    const [title, desc, sample] = LEVELS[level] ?? ["", "", ""];
    $("level_title").textContent = title;
    $("level_desc").textContent = desc;
    $("level_sample").textContent = sample;
    showLevelState();
}
/** The D36 default, until the backend's view arrives. */
const DEFAULT_ENGINES = [
    { route: "local", enabled: true },
    { route: "server", enabled: true },
    { route: "cloud", enabled: false },
];
/** The D36 cleanup order as the backend last sent it (setup reads it too). */
export function engines() {
    return views.or?.cleanup.engines ?? DEFAULT_ENGINES;
}
/** The engine is in this build (its row is shown). */
function available(r) {
    if (r === "cloud")
        return !!views.or?.supported;
    if (r === "local")
        return !!views.dev?.caps.local;
    return !!views.dev?.caps.remote;
}
/** The engine's switch is on. */
function engineOn(r) {
    if (r === "local")
        return !!prefsStore.get()?.llm_enabled;
    if (r === "cloud")
        return !!views.or?.cleanup.allow;
    return engines().some((e) => e.route === r && e.enabled);
}
/** The server could clean now: on, set up, and not known to lack an AI model. */
function serverUsable() {
    return engineOn("server") && !!views.dev?.form.host && views.or?.cleanup.status.server_llm !== false;
}
/** The warning on the level (an AI engine is on at a level without AI)
 *  and the formatting rules switch, which only means something at an AI level. */
function showLevelState() {
    const level = $("cleanup_level").value;
    const aiOn = engines().some((e) => available(e.route) && (e.route === "server" ? serverUsable() : engineOn(e.route)));
    const warn = skippedWarning(level, LEVELS[level]?.[0] ?? level, aiOn);
    $("ai_warnings").replaceChildren(...(warn ? [el("li", "", warn)] : []));
    $("rules_row").hidden = noAiLevel(level);
}
/** The cloud engine's own time limit and provider (null: no cloud cleanup in this build). */
function cloudLimit() {
    const v = views.or;
    if (!v?.supported)
        return null;
    const custom = v.cleanup.provider === "custom";
    return {
        provider: v.cleanup.provider,
        ms: custom ? v.cleanup.custom.timeout_ms : v.cleanup.timeout_ms,
        on: v.cleanup.allow,
    };
}
/** One "Give up after" for every engine: both cloud providers' limits
 *  follow it (each within its range; only those two are saved). */
function timeoutPicked() {
    const v = views.or;
    const ms = parseInt($("llm_timeout_ms").value, 10);
    if (!v?.supported || !Number.isFinite(ms))
        return;
    if (cloudTimeout("openrouter", ms) === v.cleanup.timeout_ms && cloudTimeout("custom", ms) === v.cleanup.custom.timeout_ms)
        return;
    void setCloudTimeouts(ms);
}
/** "The cloud still waits …" while its limit differs from the one shown. */
function showTimeoutNote() {
    const c = cloudLimit();
    const ms = parseInt($("llm_timeout_ms").value, 10);
    const note = c && Number.isFinite(ms) ? timeoutNote(ms, c.provider, c.on ? c.ms : null) : "";
    const box = $("cleanup_timeout_note");
    box.textContent = note;
    box.hidden = !note;
}
function fill(p) {
    $("cleanup_level").value = p.cleanup_level;
    showLevel();
    setField("llm_model_path", p.llm_model_path ?? "");
    ensureOption("llm_timeout_ms", String(p.llm_timeout_ms), seconds(p.llm_timeout_ms));
    showTimeoutNote();
    showLevelState();
}
/** Select `value` in a preset list, adding it as a choice when it is not a preset. */
function ensureOption(id, value, label) {
    const sel = $(id);
    if (![...sel.options].some((o) => o.value === value)) {
        const after = [...sel.options].find((o) => Number(o.value) > Number(value));
        sel.add(new Option(label, value), after ?? null);
    }
    sel.value = value;
}
/** Set a field unless the user is typing in it. */
function setField(id, v) {
    const i = $(id);
    if (document.activeElement !== i)
        i.value = v;
}
/** The prefs fields this module owns. Runs after general's collect,
 *  so Rules only can switch the formatting rules back on. */
export function collectAi() {
    const next = {};
    const level = $("cleanup_level").value;
    next.cleanup_level = level;
    // D130: never re-save a hidden Verbatim (none with the rules off).
    next.spoken_cleanup = rulesAfterLevel(level, $("spoken_cleanup").checked);
    // Raw mode only ever skipped the LLM; "No AI" says that now (D27).
    next.raw_mode = false;
    next.llm_model_path = $("llm_model_path").value.trim() || null;
    next.llm_timeout_ms = Math.min(30000, Math.max(200, parseInt($("llm_timeout_ms").value, 10) || 3000));
    return next;
}
/** While the page is on screen the server's answers can change (it was
 *  upgraded, restarted, its circuit closed): re-read the cleanup status.
 *  Cheap: the backend only reconnects when a cached "no AI model" expired. */
const STATUS_POLL_MS = 10000;
let statusPoll;
/** Re-read the cleanup status (does the server have an AI model?); setup's cleanup step calls it too. */
export async function pollCleanupStatus() {
    const v = views.or;
    if (!v || document.hidden)
        return;
    let st;
    try {
        st = await invoke("dev_or_cleanup_status");
    }
    catch {
        return; // older backend
    }
    const prev = v.cleanup.status;
    if (prev.server_llm === st.server_llm &&
        prev.server_llm_model === st.server_llm_model &&
        !!prev.server_circuit?.open === !!st.server_circuit?.open)
        return;
    if (views.or !== v)
        return; // a newer view arrived meanwhile
    views.setOr({ ...v, cleanup: { ...v.cleanup, status: st } });
}
export const ai = {
    init() {
        $("llm_timeout_ms").addEventListener("change", timeoutPicked);
        const level = $("cleanup_level");
        for (const b of document.querySelectorAll("#level_seg [data-level]")) {
            b.addEventListener("click", () => {
                if (level.value === b.dataset.level)
                    return;
                level.value = b.dataset.level ?? "none";
                // Bubbles to the shell, which saves the prefs.
                level.dispatchEvent(new Event("change", { bubbles: true }));
            });
        }
        // D130: Rules only always runs the formatting rules (the switch is
        // shown only at the AI levels).
        level.addEventListener("change", () => {
            const fmt = $("spoken_cleanup");
            fmt.checked = rulesAfterLevel(level.value, fmt.checked);
        });
        level.addEventListener("change", showLevel);
        views.onOr(() => {
            showTimeoutNote();
            showLevelState();
        });
        views.onDev(showLevelState);
        prefsStore.subscribe(fill);
    },
    async load() {
        const model = await invoke("get_model_status");
        $("llm_model_path").placeholder = model.default_llm_path;
        const p = prefsStore.get();
        if (p)
            fill(p);
    },
    shown(page, opened) {
        if (page !== "settings-cleanup") {
            clearInterval(statusPoll);
            statusPoll = undefined;
            return;
        }
        if (opened)
            void pollCleanupStatus();
        statusPoll ?? (statusPoll = setInterval(() => void pollCleanupStatus(), STATUS_POLL_MS));
    },
};

// The server connection on the Engines settings page (design:
// SettingsServer.dc.html) and Speech to text's "Keep model loaded"; the
// engine each function uses is on Functions (D177). The backend
// owns validation (`dev_validate`), so the inline errors and Save use the
// same rules; the token is typed here but stored DPAPI-encrypted. Saves go
// through the dev store: switches save at once, the server form on Save.
import { $, el, setStatus, showSaved } from "../lib/dom.js";
import { devStore } from "../lib/dev-store.js";
import { editsTested, forgetTest, setUnsaved, testResult } from "./engine-cards.js";
import { bareVersion, serverFailText, serverFix, urlTls } from "../lib/format.js";
import { invoke, onEvent } from "../lib/ipc.js";
import { currentAnswer, serverInUse, serverKey } from "../lib/model-pages.js";
import { views } from "../lib/views.js";
/** Switches that save at once (checkbox id = `dev_<field>`). */
const DEV_SWITCHES = ["keep_local_warm"];
/** The server form (Engines page), saved with its Save button. */
const SRV_NUM = ["port", "connect_timeout_ms", "commit_timeout_base_ms"];
const SRV_TEXT = ["host", "tls_pin_sha256", "token"];
/** When a Test button's result came on screen (Infinity while it runs, 0 = none): only newer health replaces it. */
let shownAt = 0;
/** Counts saves of the server form: a Test that began before one says nothing about what is saved now. */
let saves = 0;
let devValid = true;
/** The server form has edits that are not saved yet (a switch's save must not overwrite them). */
let serverDirty = false;
/** Clear was pressed: the saved token is removed on Save. */
let tokenCleared = false;
function setDirty(on) {
    serverDirty = on;
    setUnsaved("server", on);
    showInUse();
}
const HINTS = {
    auth_failed: "Murmur key rejected — copy it again, or ask the server's admin",
    connect_failed: "is murmur-server running / LAN or VPN up?",
    proto_mismatch: "client and server protocol versions differ — update one of them",
    server_not_configured: "enter the server host first",
    timeout: "the server is too slow or stuck",
    busy: "the server is busy with another dictation",
    throttled: "too many wrong keys from this address: wait, then check the Murmur key",
};
function hint(code) {
    return code ? (HINTS[code] ?? "") : "";
}
/** The server card's fields (Engines page) as a form patch. */
function readServer() {
    const f = {};
    for (const k of SRV_TEXT)
        f[k] = $(`dev_${k}`).value;
    for (const k of SRV_NUM) {
        const v = $(`dev_${k}`).value.trim();
        f[k] = v === "" ? -1 : Number(v);
    }
    if (tokenCleared)
        f.token_saved = false;
    return f;
}
/** "1.5 seconds" / "2 minutes" for a saved timeout that is not one of the presets. */
function durationLabel(field, v) {
    const s = field.endsWith("_ms") ? v / 1000 : v;
    if (s >= 60 && s % 60 === 0)
        return `${s / 60} minute${s === 60 ? "" : "s"}`;
    return `${s} second${s === 1 ? "" : "s"}`;
}
/** Set a number field; a preset list gets the saved value as an extra choice when it is not a preset. */
function setNum(field, v) {
    const e = $(`dev_${field}`);
    if (e instanceof HTMLSelectElement && ![...e.options].some((o) => o.value === String(v))) {
        const opt = new Option(durationLabel(field, v), String(v));
        const after = [...e.options].find((o) => Number(o.value) > v);
        e.add(opt, after ?? null);
    }
    e.value = String(v);
}
function fillServer(f) {
    for (const k of SRV_TEXT)
        $(`dev_${k}`).value = f[k];
    for (const k of SRV_NUM) {
        if (k === "port")
            $("dev_port").value = String(f.port);
        else
            setNum(k, f[k]);
    }
    tokenCleared = false;
    showTokenSaved(!!f.token_saved);
}
function fillDev(f) {
    for (const k of DEV_SWITCHES)
        $(`dev_${k}`).checked = f[k];
    // The saved address (an engine fact; each function page says what it sends).
    $("dev_plain").textContent = f.host && !urlTls(f.host) ? "Unencrypted connection" : "";
    if (!serverDirty)
        fillServer(f);
    showPinRow();
    // Keeping this PC's model loaded means nothing while this PC is off.
    $("dev_keep_local_warm").disabled = !f.allow_client;
}
// The saved token never comes back to the page: an empty field
// keeps it; typing replaces it; Clear removes it on Save.
function showTokenSaved(saved) {
    $("dev_token").placeholder = saved
        ? "saved (hidden) — leave empty to keep it"
        : "Paste the key";
}
function showCheck(c) {
    for (const s of document.querySelectorAll("[data-err]"))
        s.textContent = "";
    for (const i of document.querySelectorAll("[data-dev-field]"))
        i.classList.remove("invalid");
    for (const e of c.errors) {
        const slot = document.querySelector(`[data-err="${e.field}"]`);
        if (slot) {
            slot.textContent = e.message;
            // A field in a closed Advanced fold: open it so the error is seen.
            const fold = slot.closest("details");
            if (fold)
                fold.open = true;
        }
        $(`dev_${e.field}`)?.classList.add("invalid");
    }
    devValid = c.errors.length === 0;
    $("dev_save").disabled = !devValid;
    $("dev_test_conn").disabled = !devValid;
    $("dev_warnings").replaceChildren(...c.warnings.map((w) => el("li", w.startsWith("Dictation disabled") ? "err" : "", w)));
}
let checkTimer = 0;
function scheduleCheck() {
    clearTimeout(checkTimer);
    checkTimer = setTimeout(() => {
        if (!views.dev)
            return;
        void invoke("dev_validate", { form: devStore.form(readServer()) }).then(showCheck);
    }, 150);
}
/** A backend error as text; field errors also go next to their fields. */
function errorText(e) {
    const errs = e;
    if (Array.isArray(errs)) {
        showCheck({ errors: errs, warnings: [] });
        const fields = errs.map((x) => x.message).join("; ");
        return `The Murmur server needs fixing first: ${fields}`;
    }
    return String(e);
}
/** A switch or the order changed: save it alone, over the saved form. */
async function saveSwitch(patch) {
    try {
        await devStore.save(patch);
        showSaved("status");
    }
    catch (e) {
        setStatus("status", errorText(e), false);
        if (views.dev)
            fillDev(views.dev.form); // back to what is saved
    }
}
function healthText(h) {
    if (!h.ok)
        return serverFailText(h, hint);
    const r = h.rtt_ms;
    const parts = [
        r ? `OK · median ${r.median} ms (${r.min}-${r.max})` : "OK",
        bareVersion(h.server_version ?? ""),
        h.asr_backend ?? "",
    ].filter(Boolean);
    return parts.join(" · ");
}
/** The server card's result box: `ok` null = neutral (running); `raw` goes behind Details. */
function showResult(ok, lead, rest, raw = "") {
    const box = $("dev_test");
    box.hidden = false;
    box.classList.toggle("is-ok", ok === true);
    box.classList.toggle("is-err", ok === false);
    const t = $("dev_test_text");
    t.replaceChildren();
    if (lead)
        t.append(el("b", undefined, lead), " ");
    t.append(rest);
    if (raw) {
        const d = el("details", "lw-result-details");
        d.append(el("summary", undefined, "Details"), el("span", undefined, raw));
        t.append(d);
    }
}
/** "38 ms · murmur-server 0.6.0 · parakeet · same pipeline version as this app". */
function connectedLine(h) {
    const pp = h.postprocess_match === false
        ? "different pipeline version: results may differ from this PC"
        : h.postprocess_match
            ? "same pipeline version as this app"
            : "";
    return [h.rtt_ms ? `${h.rtt_ms.median} ms` : "", bareVersion(h.server_version ?? ""), h.asr_backend ?? "", pp]
        .filter(Boolean)
        .join(" · ");
}
/** `f`: the address and port the result is for (the fields tested, or the saved ones). */
function showHealth(h, f = {}) {
    if (h.ok)
        return showResult(h.postprocess_match === false ? null : true, "Connected.", connectedLine(h));
    const fix = serverFix(h, f.host ?? "", f.port ?? "");
    // The problem in bold, its fix after it.
    const [lead, ...then] = fix?.split(/(?<=\.) /) ?? [];
    if (fix)
        showResult(false, lead, then.join(" "), healthText(h));
    else
        showResult(false, "Not connected.", healthText(h));
}
/** The last Test connection's answer, and the server ([serverKey]) it is about. */
let tested = null;
/** The newest answer of the server [f] names (default: the saved one). */
function answerOf(f = {}) {
    // No route until the router is loaded.
    if (!views.dev?.route)
        return null;
    return currentAnswer({
        fields: serverKey(devStore.form(f)),
        saved: serverKey(devStore.form()),
        health: views.dev.route.health,
        tested,
    });
}
/** The models the server in the fields runs; hidden while not known. */
function showInUse() {
    const { speech, cleanup } = serverInUse(answerOf(readServer()));
    $("srv_speech").textContent = speech;
    $("srv_speech_row").hidden = !speech;
    $("srv_cleanup").textContent = cleanup;
    $("srv_cleanup_row").hidden = !cleanup;
    $("srv_in_use").hidden = !speech && !cleanup;
}
/** The certificate pin only means something with TLS (an https:// or wss:// address, D138). */
function showPinRow() {
    $("dev_pin_row").hidden = !urlTls($("dev_host").value.trim());
}
function showRoute(r) {
    if (views.dev)
        views.dev.route = r;
    // The backend's health is for the saved settings.
    const h = r.health;
    const newest = answerOf() ?? h;
    if (newest)
        testResult("server", newest.ok);
    // A Test's result stays until something newer is known about that server.
    const same = !views.dev || serverKey(devStore.form(readServer())) === serverKey(devStore.form());
    if (h && (!shownAt || ((h.checked_at_ms ?? 0) > shownAt && same)))
        showHealth(h, views.dev?.form);
    showInUse();
}
function showDev(v) {
    fillDev(v.form);
    showCheck(v.check);
    showRoute(v.route);
}
async function loadDev() {
    try {
        views.setDev(await invoke("dev_get"));
    }
    catch (e) {
        setStatus("status", String(e), false);
    }
}
async function serverSave() {
    if (!devValid)
        return;
    try {
        setDirty(false);
        const typed = readServer();
        await devStore.save(typed);
        saves++;
        // Another key was saved: an answer to the old one says nothing.
        if (typed.token)
            tested = null;
        showInUse();
        forgetTest("server");
        setStatus("dev_status", "Saved — applies to the next dictation", true);
    }
    catch (e) {
        setDirty(true);
        setStatus("dev_status", errorText(e), false);
    }
}
/** The settings were saved while a Test ran: show what is known about the saved ones instead. */
function dropTest() {
    shownAt = 0;
    $("dev_test").hidden = true;
    if (views.dev?.route)
        showRoute(views.dev.route);
}
async function devTestConnection() {
    if (!devValid)
        return;
    shownAt = Infinity;
    showResult(null, "", "Testing…");
    let server = "";
    const began = saves;
    try {
        // A test of edits not saved yet says nothing about the saved settings.
        const saved = !serverDirty;
        const form = devStore.form(readServer());
        server = serverKey(form);
        const h = await invoke("dev_test_connection", { form });
        if (saves !== began)
            return dropTest();
        shownAt = Date.now();
        tested = { server, health: h };
        showInUse();
        if (saved)
            testResult("server", h.ok);
        else
            editsTested("server", h.ok);
        showHealth(h, form);
    }
    catch (e) {
        if (saves !== began)
            return dropTest();
        shownAt = Date.now();
        if (!serverDirty)
            testResult("server", false);
        else
            editsTested("server", false);
        tested = { server, health: { ok: false, checked_at_ms: Date.now() } };
        showInUse();
        showResult(false, "Not connected.", String(e));
    }
}
/** One silent 1 s session through the saved settings (Murmur server: Test a dictation). */
async function devTestSession(show) {
    show(null, "Running a 1 s silent session through the saved settings…");
    try {
        const r = await invoke("dev_test_session");
        const engine = r.engine === "remote" ? "server" : r.engine === "local" ? "client" : "none";
        const ok = r.status === "EMPTY" && r.empty_reason === "no_speech";
        show(ok, `Test session: ${r.status}${r.empty_reason ? ` (${r.empty_reason})` : ""} via ${engine}` +
            `${r.fallback ? ` (fallback: ${r.fallback} — ${hint(r.fallback)})` : ""} in ${r.total_ms} ms` +
            `${r.error ? ` — ${r.error}` : ""}`);
    }
    catch (e) {
        show(false, String(e));
    }
    void refreshRoute();
}
async function refreshRoute() {
    try {
        showRoute(await invoke("dev_route_status"));
    }
    catch {
        /* not loaded yet */
    }
}
export const engines = {
    init() {
        for (const k of DEV_SWITCHES) {
            const box = $(`dev_${k}`);
            box.addEventListener("change", () => void saveSwitch({ [k]: box.checked }));
        }
        for (const i of document.querySelectorAll("[data-dev-field]")) {
            const edited = () => {
                setDirty(true);
                showPinRow();
                scheduleCheck();
            };
            i.addEventListener("input", edited);
            i.addEventListener("change", edited);
        }
        $("dev_save").addEventListener("click", () => void serverSave());
        $("dev_test_conn").addEventListener("click", () => void devTestConnection());
        $("srv_test_dictation").addEventListener("click", () => {
            void devTestSession((ok, text) => {
                shownAt = ok === null ? Infinity : Date.now();
                showResult(ok, ok ? "Dictation works." : ok === false ? "Dictation failed." : "", text);
            });
        });
        $("dev_token_show").addEventListener("click", () => {
            const t = $("dev_token");
            t.type = t.type === "password" ? "text" : "password";
            $("dev_token_show").textContent = t.type === "password" ? "Show" : "Hide";
        });
        $("dev_token_paste").addEventListener("click", () => {
            void navigator.clipboard
                .readText()
                .then((t) => {
                $("dev_token").value = t.trim();
                setDirty(true);
                scheduleCheck();
            })
                .catch(() => setStatus("dev_status", "Clipboard not readable: paste with Ctrl+V", false));
        });
        $("dev_token_clear").addEventListener("click", () => {
            $("dev_token").value = "";
            tokenCleared = true;
            setDirty(true);
            showTokenSaved(false);
            scheduleCheck();
        });
        views.onDev(showDev);
        void onEvent("dev:route", (e) => {
            showRoute(e.payload);
        });
    },
    load: loadDev,
    shown(page, opened) {
        if (opened && page === "settings-speech")
            void refreshRoute();
    },
};

// "Set up with my organization" (D222): the server's address and one key,
// then three commands (src/app/org_page.rs) one after the other: sign in,
// apply the organization setup, get its speech model. One that fails is
// tried again from there; what worked stays done. What shows when is
// lib/setup-org.ts. Also the "Organization" row on Settings › Murmur server.
import { progressLine } from "../features/models.js";
import { $, askDialog, button, el } from "../lib/dom.js";
import { invoke, onEvent } from "../lib/ipc.js";
import { prefsStore } from "../lib/prefs-store.js";
import { asFailure, failureLine, isError, orgView } from "../lib/setup-org.js";
import { views } from "../lib/views.js";
import { has, nextBtn, panel, status } from "./state.js";
let host;
let saved = { address: "", key_saved: false, applied: false, name: "" };
let s = { step: 0, running: false, failed: null, model: false, onboarded: false };
let applied = null;
/** The person said yes to replacing the settings of a working setup, on this run. */
let agreed = false;
let started = 0;
const input = (id) => $(id);
function render() {
    const v = orgView(s);
    nextBtn("org").textContent = v.next;
    nextBtn("org").disabled = s.running;
    const back = panel("org").querySelector('[data-ob="back"]');
    back.textContent = v.back;
    back.disabled = v.backOff;
    for (const id of ["ob_org_address", "ob_org_key", "ob_org_pin"])
        input(id).disabled = s.running;
    if (v.fingerprint)
        $("ob_org_pin_row").hidden = false;
    const same = input("ob_org_address").value.trim() === saved.address;
    input("ob_org_key").placeholder = saved.key_saved && same ? "Saved" : "";
    $("ob_org_steps").hidden = v.marks.every((m) => m === null);
    document.querySelectorAll("[data-ob-org-step]").forEach((row, i) => {
        row.hidden = v.marks[i] === null;
        row.querySelector("[data-ob-org-mark]").textContent = v.marks[i] ?? "";
    });
    $("ob_org_dl").hidden = !(s.running && s.step === 2);
    const p = prefsStore.get();
    if (s.failed)
        status("ob_org_status", failureLine(s.failed), isError(s.failed) ? false : undefined);
    else if (s.step < 3)
        status("ob_org_status", "");
    else if (applied?.ask.length)
        status("ob_org_status", "Your organization uses OpenRouter. Allow it, or finish without it.");
    else if (applied?.notes.length)
        status("ob_org_status", applied.notes.join(" "));
    else
        status("ob_org_status", `Ready. Hold ${p?.shortcuts.ptt || "Right Alt"}, talk, let go.`, true);
    renderAsk();
}
const AUDIO = ["speech", "meetings"];
/** The functions the setup puts on OpenRouter: each waits for the person's yes. */
function renderAsk() {
    const box = $("ob_org_ask");
    const ask = s.step === 3 ? (applied?.ask ?? []) : [];
    box.hidden = !ask.length;
    box.replaceChildren(...ask.map((f) => {
        const title = views.fns?.find((t) => t.function === f)?.title ?? f;
        const row = el("div", "fl-row");
        const text = el("div", "fl-row-text");
        const what = AUDIO.includes(f) ? "Audio" : "Text";
        text.append(el("div", "fl-row-title", `${title} on OpenRouter`), el("div", "fl-row-desc", `${what} goes to openrouter.ai (zero-retention).`));
        const control = el("div", "fl-row-control");
        control.append(button("Allow", () => void allow(f)));
        row.append(text, control);
        return row;
    }));
}
/** The click on Allow is the consent: the backend's question goes back word for word. */
async function allow(f) {
    const engine = "openrouter";
    const set = (answered) => invoke("dev_function_set", { function: f, engine, answered });
    try {
        await set("").catch((e) => {
            if (!String(e).startsWith("Accept sending"))
                throw e;
            return set(String(e));
        });
        if (applied)
            applied.ask = applied.ask.filter((x) => x !== f);
        await host.reload();
        render();
    }
    catch (e) {
        status("ob_org_status", String(e), false);
    }
}
/** The steps from the one that is next, until one stops. */
async function run() {
    const code = s.failed?.code;
    s = { ...s, running: true, failed: null };
    render();
    try {
        if (s.step === 0) {
            const form = {
                address: input("ob_org_address").value,
                key: input("ob_org_key").value,
                fingerprint: input("ob_org_pin").value,
                plain_ok: code === "plaintext",
            };
            await invoke("org_connect", { form });
            input("ob_org_key").value = "";
            await done();
        }
        if (s.step === 1) {
            applied = await invoke("org_apply", { again: agreed });
            s.model = applied.model;
            await done();
        }
        if (s.step === 2) {
            started = Date.now();
            if (s.model)
                await invoke("org_install_model", { openFolder: code === "folder" });
            await done();
        }
    }
    catch (e) {
        s = { ...s, failed: asFailure(e) };
    }
    s = { ...s, running: false };
    render();
    nextBtn("org").focus({ preventScroll: true });
}
async function done() {
    await host.reload();
    saved = await invoke("org_view");
    s = { ...s, step: (s.step + 1) };
    render();
}
export const orgStep = {
    init(h) {
        host = h;
        // Another address or key starts over: what is done was done with the old one.
        for (const id of ["ob_org_address", "ob_org_key", "ob_org_pin"]) {
            input(id).addEventListener("input", () => {
                s = { ...s, step: 0, failed: null };
                render();
            });
            input(id).addEventListener("keydown", (e) => {
                if (e.key === "Enter" && !s.running)
                    void orgStep.next();
            });
        }
        void onEvent("model:download", (e) => {
            if (!s.running || s.step !== 2)
                return;
            const p = e.payload;
            const pct = p.total ? Math.floor((p.received / p.total) * 100) : 0;
            const bar = $("ob_org_bar");
            bar.setAttribute("aria-valuenow", String(pct));
            bar.firstElementChild.style.width = `${pct}%`;
            $("ob_org_dl_line").textContent = progressLine({ ...p, started });
        });
        views.onDev(() => void orgRow());
    },
    /** `go`: connect with what is saved, without a click (Reset). */
    async open(go) {
        saved = await invoke("org_view").catch(() => saved);
        s = { step: 0, running: false, failed: null, model: false, onboarded: !!prefsStore.get()?.onboarded };
        applied = null;
        agreed = false;
        input("ob_org_address").value = saved.address;
        input("ob_org_key").value = "";
        input("ob_org_pin").value = "";
        $("ob_org_pin_row").hidden = true;
        render();
        input(saved.address ? "ob_org_key" : "ob_org_address").focus();
        if (go)
            await orgStep.next();
    },
    async next() {
        if (s.running)
            return;
        if (s.step === 3)
            return host.finish();
        if (s.failed?.code === "no_setup")
            return s.onboarded ? host.finish() : host.general();
        if (s.onboarded && !agreed) {
            if (!(await askDialog("ob_org_dlg", "ob_org_dlg_ok", "ob_org_dlg_cancel")))
                return;
            agreed = true;
        }
        await run();
    },
    back() {
        if (s.running) {
            void invoke("model_download_cancel", { id: "organization" });
            return;
        }
        input("ob_org_key").value = "";
        if (s.onboarded)
            host.finish();
        else
            host.welcome();
    },
};
/** Settings › Murmur server › Organization. */
async function orgRow() {
    if (!has("server"))
        return;
    const v = await invoke("org_view").catch(() => null);
    if (!v)
        return;
    $("org_setup").hidden = v.applied;
    $("org_reset").hidden = !v.applied;
    $("org_name").textContent = v.applied ? v.name : "";
}

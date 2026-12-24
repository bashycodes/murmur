// Model files on this PC: native pickers ("Browse"), help links that open in
// the browser (open_external, allowlisted hosts only), and the model
// downloader (D31) that Settings and setup share: catalogue, confirm dialog,
// progress from `model:download`, Use and Delete. A download starts only from
// the dialog's Download button, never by itself (D9). "Import from file…"
// installs the same catalogue model from a folder, .zip or file on this PC
// (model_import_start, no network), checked against the same fingerprints.
// With a server set, "Download models from" (D79) picks its library (the
// default) or Hugging Face.
import { $, askDialog, html } from "../lib/dom.js";
import { invoke, onEvent } from "../lib/ipc.js";
import { onServer } from "../lib/model-source.js";
import { confirmFacts } from "../lib/download-confirm.js";
import { isSpeech } from "../lib/folder-checklist.js";
import { isHebrewCode } from "../lib/lid-warning.js";
import { fitText } from "../lib/machine-fit.js";
import { llmModelChip } from "../lib/model-pages.js";
import { prefsStore } from "../lib/prefs-store.js";
import { views } from "../lib/views.js";
let catalog = [];
/** The language-ID model is on disk (`lid_model_present`, D34); undefined = not known (older backend). */
let lidPresent;
/** undefined = not asked yet. */
let serverLib;
const progress = new Map();
const listeners = [];
const notify = () => listeners.forEach((l) => l());
/** "148 MB" (decimal, like the sizes download pages show). */
export function mb(bytes) {
    return `${Math.max(1, Math.round(bytes / 1e6))} MB`;
}
/** "312 of 661 MB · about 20 seconds left · from huggingface.co". */
export function progressLine(p, entry) {
    const imp = p.via === "import" || p.state === "importing";
    if (p.state === "verifying")
        return "Checking the fingerprint…";
    if (p.state === "error")
        return `${imp ? "Import" : "Download"} failed: ${p.error ?? "unknown error"}`;
    if (p.state === "cancelled")
        return `${imp ? "Import" : "Download"} cancelled. Nothing was kept.`;
    if (p.state === "done")
        return imp ? "Imported and checked." : "Downloaded and checked.";
    const got = Math.round(p.received / 1e6);
    let left = "";
    const secs = p.started ? (Date.now() - p.started) / 1000 : 0;
    if (secs > 2 && p.received > 0) {
        const rest = ((p.total - p.received) / p.received) * secs;
        left = rest < 60 ? ` · about ${Math.max(1, Math.round(rest / 5) * 5)} seconds left` : ` · about ${Math.round(rest / 60)} min left`;
    }
    if (imp)
        return `Copying ${got} of ${mb(p.total)}${left} · from this PC`;
    const host = entry?.from_server || p.id.startsWith("server:") ? "the Murmur server" : entry ? new URL(entry.files[0]?.url ?? entry.page).host : "";
    return `${got} of ${mb(p.total)}${left}${host ? ` · from ${host}` : ""}`;
}
// ------------------------------------------------------------ pickers + links
/** Where "Set up a server" points (murmur-server's instructions). */
export const SERVER_HELP = "https://github.com/bashycodes/murmur/blob/main/docs/server-setup.md";
export async function pickPath(kind, title, filters) {
    return invoke("pick_path", { kind, title, filters: filters ?? null });
}
export function openExternal(url) {
    void invoke("open_external", { url }).catch((e) => console.error("open_external", e));
}
const PICKS = {
    model_path: { kind: "file", title: "Choose a Whisper model", filters: [{ name: "Whisper model (ggml)", pattern: "*.bin" }, { name: "All files", pattern: "*.*" }] },
    parakeet_model_dir: { kind: "folder", title: "Choose the Parakeet model folder" },
    llm_model_path: { kind: "file", title: "Choose an AI cleanup model", filters: [{ name: "GGUF model", pattern: "*.gguf" }, { name: "All files", pattern: "*.*" }] },
};
/** "Browse": put the picked path in the field and save it like a typed one. */
async function browse(field) {
    const spec = PICKS[field];
    if (!spec)
        return;
    try {
        const p = await pickPath(spec.kind, spec.title, spec.filters);
        if (!p)
            return;
        const i = $(field);
        i.value = p;
        i.dispatchEvent(new Event("change", { bubbles: true }));
    }
    catch (e) {
        console.error("pick_path", e);
    }
}
// ------------------------------------------------------------ catalogue + downloads
/** This PC against the machine-class table (`machine_fit`, D117); undefined until it answers. */
let machineFit;
/** Ask the backend again (RAM, free disk, the GPU probes; installed models change the disk line). */
function refreshMachine() {
    invoke("machine_fit")
        .then((m) => {
        machineFit = m;
        notify();
    })
        .catch((e) => console.error("machine_fit", e));
}
export const models = {
    catalog() {
        return catalog;
    },
    /** The machine-class table's answer for this PC (D117); undefined until it answers. */
    machine() {
        return machineFit;
    },
    entry(id) {
        return catalog.find((c) => c.id === id);
    },
    /** Can this build download anything? */
    canDownload() {
        return catalog.some((c) => c.available);
    },
    /** Can this build import anything from a file (any build with a local engine)? */
    canImport() {
        return catalog.some((c) => c.importable);
    },
    progress(id) {
        return progress.get(id);
    },
    busy(id) {
        return [...progress.values()].some((p) => (!id || p.id === id) && (p.state === "downloading" || p.state === "importing" || p.state === "verifying"));
    },
    onChange(l) {
        listeners.push(l);
    },
    /** The language-ID model (D34) is on disk; undefined until the first refresh answers. */
    lidPresent() {
        return lidPresent;
    },
    async refresh() {
        const [c, lid] = await Promise.all([
            invoke("model_catalog"),
            invoke("lid_model_present").catch(() => undefined),
        ]);
        // A note about a delete is old news once a model came or went another way.
        if (c.some((e) => models.entry(e.id)?.installed === !e.installed))
            llmNote = spkNote = "";
        catalog = c;
        lidPresent = lid;
        notify();
        // Not awaited: the first ask loads the GPU probes (up to a second).
        refreshMachine();
        return catalog;
    },
    /** Downloads come from the server's library (D41; "Download from" = Murmur server, D79). */
    fromServer() {
        return catalog.some((c) => c.from_server);
    },
    /** Downloads come from the server, and its library (read) has no usable copy of `e`. */
    notOnServer(e) {
        return !!e?.from_server && onServer(e.id, serverLib) === false;
    },
    /** Download can be pressed for `e` (this build can fetch it, from where downloads come from now). */
    canStart(e) {
        return !!e?.available && !models.notOnServer(e);
    },
    server() {
        return serverLib;
    },
    /** The server's library (`server_models`; asks the server). */
    async refreshServer() {
        serverLib = await invoke("server_models").catch((e) => ({ configured: true, error: String(e), models: [] }));
        notify();
        return serverLib;
    },
    /** Download (after the confirm dialog) or, when installed, re-check and select a server model. */
    async serverStart(id) {
        const m = serverLib?.models.find((x) => x.id === id);
        if (!m || !m.slot || models.busy())
            return;
        if (!m.installed && !(await confirmServer(m)))
            return;
        const pid = m.catalogue_id ?? serverProgressId(m.id);
        progress.set(pid, { id: pid, received: 0, total: m.size, state: m.installed ? "verifying" : "downloading", started: Date.now() });
        notify();
        try {
            if (m.catalogue_id)
                await invoke("model_download_start", { id: m.catalogue_id });
            else
                await invoke("server_model_download", { id: m.id });
        }
        catch (err) {
            progress.set(pid, { id: pid, received: 0, total: m.size, state: "error", error: String(err), started: 0 });
            notify();
        }
    },
    /** The confirm dialog (3a); downloads only when the user presses Download there.
     *  `autoDetect` (the folder checklist): once English, Hebrew and language
     *  detection are all there, the language becomes "Automatic". */
    async confirmAndStart(id, opts = {}) {
        const e = models.entry(id);
        if (!e || !models.canStart(e) || models.busy())
            return;
        if (!(await confirm(e)))
            return;
        progress.set(id, { id, received: 0, total: e.size, state: "downloading", started: Date.now() });
        notify();
        try {
            await invoke("model_download_start", { id, autoDetect: opts.autoDetect === true });
        }
        catch (err) {
            progress.set(id, { id, received: 0, total: e.size, state: "error", error: String(err), started: 0 });
            notify();
        }
    },
    async cancel(id) {
        await invoke("model_download_cancel", { id }).catch(() => false);
    },
    /** "Import from file…": the import dialog, then the picker, then model_import_start. */
    async importFlow(id) {
        const e = models.entry(id);
        if (!e || !e.importable || models.busy())
            return;
        const path = await askImport(e);
        if (!path)
            return;
        progress.set(id, { id, received: 0, total: e.size, state: "importing", started: Date.now(), via: "import" });
        notify();
        try {
            await invoke("model_import_start", { id, path });
        }
        catch (err) {
            progress.set(id, { id, received: 0, total: e.size, state: "error", error: String(err), started: 0, via: "import" });
            notify();
        }
    },
};
/** `model:download` id of a custom server model (server_library::progress_id). */
export const serverProgressId = (id) => `server:${id}`;
/** File names of the model's single file (whisper ggml, GGUF): "*.bin" / "*.gguf". */
function singleFilePattern(e) {
    if (e.engine === "parakeet" || e.engine === "sherpa_online")
        return null;
    const ext = e.files[0]?.name.split(".").pop();
    return ext ? `*.${ext}` : null;
}
/** The import dialog: what is needed, then a folder or a .zip / file picker. The picked path, or null. */
function askImport(e) {
    $("imp_title").textContent = `Import ${e.title}`;
    const list = $("imp_files");
    list.replaceChildren(...e.files.map((f) => {
        const li = document.createElement("li");
        li.className = "lw-mono";
        li.textContent = `${f.name} · ${mb(f.size)}${f.extra ? " · optional, for auto-detect" : ""}`;
        return li;
    }));
    const single = singleFilePattern(e);
    $("imp_file").textContent = single ? "Choose .zip or model file…" : "Choose .zip…";
    const d = $("imp_dialog");
    return new Promise((resolve) => {
        const done = (pick) => {
            for (const b of ["imp_folder", "imp_file", "imp_cancel"])
                $(b).onclick = null;
            d.oncancel = null;
            d.close();
            if (!pick)
                return resolve(null);
            const filters = [
                { name: single ? "Model file or zip" : "Zip", pattern: single ? `${single};*.zip` : "*.zip" },
                { name: "All files", pattern: "*.*" },
            ];
            const title = pick === "folder" ? `Choose the folder with ${e.title}` : `Choose ${e.title} (.zip${single ? " or model file" : ""})`;
            pickPath(pick, title, pick === "file" ? filters : undefined)
                .then(resolve)
                .catch((err) => {
                console.error("pick_path", err);
                resolve(null);
            });
        };
        $("imp_folder").onclick = () => done("folder");
        $("imp_file").onclick = () => done("file");
        $("imp_cancel").onclick = () => done(null);
        d.oncancel = (ev) => {
            ev.preventDefault();
            done(null);
        };
        d.showModal();
        $("imp_cancel").focus();
    });
}
function confirm(e) {
    const f = confirmFacts(e, serverName());
    return askDownload(f.title, f.from, f.size, f.files, f.dest, e.from_server ? CHECK_PINNED_SERVER : CHECK_PINNED);
}
/** The configured server's host ("" before the engine settings load). */
function serverHost() {
    return views.dev?.form.host.trim() ?? "";
}
/** "From" in the confirm dialog for a download from the server. */
function serverName() {
    const host = serverHost();
    return host ? `Murmur server, ${host}` : "The Murmur server's model library";
}
/** A server is set (and this build talks to servers). */
export function hasServer() {
    return !!views.dev?.caps.remote && serverHost() !== "";
}
/** The same dialog for a model from the server's library. */
function confirmServer(m) {
    return askDownload(m.title, serverName(), m.size, m.files, m.dest, m.catalogue_id ? CHECK_PINNED_SERVER : CHECK_SERVER);
}
function askDownload(title, from, size, files, dest, check) {
    $("dl_title").textContent = `Download ${title}?`;
    $("dl_from").textContent = from;
    $("dl_size").textContent = files > 1 ? `${mb(size)} in ${files} files` : mb(size);
    $("dl_dest").textContent = dest;
    $("dl_check").textContent = check;
    $("dl_ok").textContent = `Download ${mb(size)}`;
    const d = $("dl_confirm");
    return new Promise((resolve) => {
        const done = (ok) => {
            $("dl_ok").onclick = null;
            $("dl_cancel").onclick = null;
            d.oncancel = null;
            d.close();
            resolve(ok);
        };
        $("dl_ok").onclick = () => done(true);
        $("dl_cancel").onclick = () => done(false);
        d.oncancel = (ev) => {
            ev.preventDefault();
            done(false);
        };
        d.showModal();
        $("dl_cancel").focus();
    });
}
const CHECK_PINNED = "Against a built-in SHA-256. A mismatch is deleted, never loaded.";
const CHECK_PINNED_SERVER = "Against a built-in SHA-256. A mismatch is deleted, never loaded.";
const CHECK_SERVER = "Against the Murmur server's SHA-256. A mismatch is deleted, never loaded.";
const CHECK = `<svg class="lw-ico" viewBox="0 0 24 24" aria-hidden="true"><path d="M5 12.5l4.5 4.5L19 7"></path></svg>`;
const DIALOG = `
<dialog class="fl-dialog lw-dl-dialog" id="dl_confirm" aria-labelledby="dl_title">
  <div class="lw-dl-head">
    <h2 class="fl-serif lw-dl-title" id="dl_title">Download?</h2>
    <p class="lw-dl-lead">Only this is downloaded.</p>
  </div>
  <dl class="lw-dl-facts">
    <dt>From</dt><dd class="lw-mono" id="dl_from"></dd>
    <dt>Size</dt><dd id="dl_size"></dd>
    <dt>Saved to</dt><dd class="lw-mono" id="dl_dest"></dd>
    <dt>Checked</dt><dd id="dl_check">${CHECK_PINNED}</dd>
  </dl>
  <ul class="lw-dl-bullets">
    <li>${CHECK}Nothing about you, your audio or your settings is sent.</li>
    <li>${CHECK}Only happens when you press Download. No automatic updates.</li>
  </ul>
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-ghost" id="dl_cancel">Cancel</button>
    <button type="button" class="fl-btn fl-btn-primary" id="dl_ok">Download</button>
  </div>
</dialog>`;
const IMPORT_DIALOG = `
<dialog class="fl-dialog lw-dl-dialog" id="imp_dialog" aria-labelledby="imp_title">
  <div class="lw-dl-head">
    <h2 class="fl-serif lw-dl-title" id="imp_title">Import</h2>
    <p class="lw-dl-lead">From a folder, .zip or model file on this PC. Nothing is downloaded.</p>
  </div>
  <dl class="lw-dl-facts">
    <dt>Needs</dt><dd><ul class="lw-imp-files" id="imp_files"></ul></dd>
    <dt>Checked</dt><dd>Against built-in SHA-256s. On a mismatch nothing is installed.</dd>
  </dl>
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-ghost" id="imp_cancel">Cancel</button>
    <button type="button" class="fl-btn fl-btn-secondary" id="imp_folder">Choose folder…</button>
    <button type="button" class="fl-btn fl-btn-primary" id="imp_file">Choose .zip…</button>
  </div>
</dialog>`;
// ------------------------------------------------------------ Settings → Speech to text row
function renderSettingsRow() {
    const sel = document.getElementById("dl_model");
    if (!sel)
        return;
    const row = $("dl_row");
    row.hidden = !models.canDownload() && !models.canImport();
    const keep = sel.value;
    sel.replaceChildren(...catalog
        .filter((c) => (c.available || c.importable) && !c.language && isSpeech(c))
        .map((c) => new Option(`${c.title} · ${mb(c.size)}${c.installed ? " · downloaded" : c.id === machineFit?.speech ? " · recommended" : ""}`, c.id)));
    if (keep && catalog.some((c) => c.id === keep))
        sel.value = keep;
    const id = sel.value;
    const p = models.progress(id);
    const busy = models.busy();
    const e = models.entry(id);
    const missing = models.notOnServer(e);
    showCredit($("dl_credit"), e);
    $("dl_start").hidden = models.busy(id) || !models.canStart(e);
    $("dl_start").disabled = busy;
    $("dl_missing").hidden = !missing || !!e?.installed;
    $("dl_import").hidden = models.busy(id) || !e?.importable;
    $("dl_import").disabled = busy;
    $("dl_stop").hidden = !models.busy(id);
    const line = $("dl_status");
    const bar = $("dl_bar");
    bar.hidden = !models.busy(id);
    if (p && models.busy(id))
        bar.firstElementChild.style.width = `${p.total ? Math.round((p.received / p.total) * 100) : 0}%`;
    if (!p) {
        line.textContent = missing && !e?.installed ? NOT_ON_SERVER : fitText(machineFit, id);
        line.className = "hint";
        return;
    }
    line.textContent = progressLine(p, models.entry(id));
    line.className = `hint ${p.state === "error" ? "err" : p.state === "done" ? "ok" : ""}`;
}
/** "Licence · model page" under a model's row. */
function showCredit(box, e) {
    box.replaceChildren();
    box.hidden = !e;
    if (e)
        box.append(e.license ? `${e.license} · ` : "", html(extLink(e.page, "model page")));
}
/** Under a catalogue model the server lacks (D79). */
const NOT_ON_SERVER = "Not on the Murmur server. Ask its admin, or download from Hugging Face.";
/** The "Not on the Murmur server" badge (design: OnboardModel / SettingsSpeech). */
export const NOT_ON_SERVER_BADGE = (id) => `<span class="fl-badge fl-badge-light" id="${id}" hidden>Not on the Murmur server</span>`;
// ------------------------------------------------------------ Settings → AI cleanup row
/** The file the app loads when no cleanup model is set (core_adapter DEFAULT_LLM_FILE, D11). */
const DEFAULT_LLM_FILE = "qwen2.5-1.5b-instruct-q4_k_m.gguf";
/** The previous default, still loaded when it is the only one there (core_adapter LEGACY_LLM_FILE). */
const LEGACY_LLM_FILE = "qwen2.5-0.5b-instruct-q4_k_m.gguf";
const isFile = (c, f) => c.dest.endsWith(`\\${f}`) || c.dest.endsWith(`/${f}`);
/** The outcome of a delete, until the selection changes or a model comes or goes. */
let llmNote = "";
const llmModels = () => catalog.filter((c) => c.engine === "llm");
/** undefined = not asked yet, null = asking. */
let llmBackend;
/** Ask once which device cleanup would use (the backend loads the engine plugin for it). */
function askLlmBackend() {
    if (llmBackend !== undefined)
        return;
    llmBackend = null;
    invoke("llm_backend")
        .then((b) => {
        llmBackend = b;
    })
        .catch((err) => {
        llmBackend = { gpu: false, backend: "", device: "", plugin: null, error: String(err) };
    })
        .finally(renderLlmRow);
}
/**
 * The recommended cleanup model for this PC: the machine-class table's pick
 * (D117, `machine_fit`: RAM and the GPU) once it has answered, else the GPU
 * pick when a GPU runs cleanup and the CPU pick otherwise. Below 8 GB RAM
 * the table picks none: undefined.
 */
export function recommendedLlm(list, gpu, machine = machineFit) {
    if (machine)
        return machine.cleanup ? list.find((c) => c.id === machine.cleanup) : undefined;
    return list.find((c) => (gpu ? c.recommended_gpu : c.recommended));
}
/** The one line under "This PC model": where cleanup runs (the list marks the pick for it). */
function hardwareLine(b) {
    if (!b)
        return "";
    return b.gpu ? `Runs on the graphics chip (${b.device}).` : "Runs on the CPU.";
}
/** Local cleanup runs with this catalogue model (path set to it, or empty = the default file). */
export function llmInUse(c, p = prefsStore.get()) {
    if (!p?.llm_enabled)
        return false;
    const path = p.llm_model_path?.trim();
    if (path)
        return path === c.dest;
    // Empty = the default file, or the old default when only that one is there (core_adapter default_llm_path).
    const list = llmModels();
    const legacyOnly = !list.some((x) => x.installed && isFile(x, DEFAULT_LLM_FILE)) &&
        list.some((x) => x.installed && isFile(x, LEGACY_LLM_FILE));
    return isFile(c, legacyOnly ? LEGACY_LLM_FILE : DEFAULT_LLM_FILE);
}
function renderLlmRow() {
    const sel = document.getElementById("llm_dl_model");
    if (!sel)
        return;
    const list = llmModels();
    $("llm_dl_row").hidden = list.length === 0;
    if (list.length)
        askLlmBackend();
    const rec = recommendedLlm(list, Boolean(llmBackend?.gpu));
    const keep = sel.value;
    // The recommendation moves once the backend answers (GPU → Llama 3B).
    const keepIt = keep && list.some((c) => c.id === keep) && sel.dataset.rec === rec?.id;
    sel.dataset.rec = rec?.id ?? "";
    sel.replaceChildren(...list.map((c) => new Option(`${c.title} · ${mb(c.size)}${c.installed ? (llmInUse(c) ? " · in use" : " · downloaded") : c === rec ? " · recommended" : ""}`, c.id)));
    if (keepIt)
        sel.value = keep;
    else {
        // Open on the model in use, else the one recommended for this PC.
        const pick = list.find((c) => c.installed && llmInUse(c)) ?? rec;
        if (pick)
            sel.value = pick.id;
    }
    $("llm_dl_hw").textContent = hardwareLine(llmBackend);
    const e = models.entry(sel.value);
    const start = $("llm_dl_start");
    const stop = $("llm_dl_stop");
    const use = $("llm_dl_use");
    const del = $("llm_dl_delete");
    const imp = $("llm_dl_import");
    const bar = $("llm_dl_bar");
    const line = $("llm_dl_status");
    const busy = Boolean(e && models.busy(e.id));
    const inUse = Boolean(e && e.installed && llmInUse(e));
    const missing = models.notOnServer(e);
    $("llm_dl_missing").hidden = !e || e.installed || busy || !missing;
    const chip = $("llm_dl_chip");
    const c = llmModelChip({ installed: Boolean(e?.installed), inUse, busy });
    chip.hidden = !c;
    if (c) {
        chip.textContent = c.text;
        chip.className = `fl-badge fl-badge-${c.kind}`;
    }
    start.hidden = !e || e.installed || busy || !models.canStart(e);
    start.disabled = models.busy();
    if (e)
        start.textContent = `Download ${mb(e.size)}…`;
    imp.hidden = !e || e.installed || busy || !e.importable;
    imp.disabled = models.busy();
    stop.hidden = !busy;
    bar.hidden = !busy;
    use.hidden = !e || !e.installed || busy || inUse;
    del.hidden = !e || !e.installed || busy;
    const set = (text, cls = "") => {
        line.textContent = text;
        line.className = `hint${cls ? ` ${cls}` : ""}`;
    };
    if (!e)
        return set("");
    const p = models.progress(e.id);
    if (p && busy) {
        bar.firstElementChild.style.width = `${p.total ? Math.round((p.received / p.total) * 100) : 0}%`;
        return set(progressLine(p, e));
    }
    if (p?.state === "error")
        return set(progressLine(p, e), "err");
    if (llmNote)
        return set(llmNote);
    if (p?.state === "cancelled" && !e.installed)
        return set(progressLine(p, e));
    if (!e.installed) {
        line.replaceChildren();
        line.className = "hint";
        if (missing) {
            line.append(`${e.desc}. ${NOT_ON_SERVER}`);
            return;
        }
        line.append(`${e.desc}.${fitSuffix(e.id)}`);
        if (!e.available)
            line.append(" ", html(extLink(e.page, "Get it from its model page")), e.importable ? ", then Import from file." : ".");
        if (e.license)
            line.append(` ${e.license}.`);
        return;
    }
    set(`${e.desc}.${fitSuffix(e.id)}`);
}
/** " Doesn't fit: needs 8 GB RAM." after a model's line (D117); "" when it fits or nothing is known. */
function fitSuffix(id) {
    const f = machineFit?.fit[id];
    return f && !f.fits ? ` ${fitText(machineFit, id)}.` : "";
}
async function useLlm(id) {
    const e = models.entry(id);
    if (!e?.installed)
        return;
    llmNote = "";
    await prefsStore.save({ llm_enabled: true, llm_model_path: e.dest }).catch((err) => {
        llmNote = `Could not switch: ${String(err)}`;
    });
    renderLlmRow();
}
/** Ask, then delete a downloaded model; `note` gets the outcome for its row. */
async function deleteModel(e, effect, note) {
    if (!e?.installed || models.busy(e.id))
        return;
    $("llm_del_title").textContent = `Delete ${e.title}?`;
    $("llm_del_body").textContent = `Frees ${mb(e.size)}. ${effect}`;
    if (!(await askDialog("llm_del_confirm", "llm_del_ok", "llm_del_cancel")))
        return;
    let outcome = "Deleted.";
    try {
        await invoke("model_delete", { id: e.id });
    }
    catch (err) {
        outcome = `Could not delete: ${String(err)}`;
    }
    progress.delete(e.id);
    await prefsStore.load().catch(() => { });
    await models.refresh().catch(() => { });
    note(outcome);
    notify();
}
async function deleteLlm(id) {
    const e = models.entry(id);
    const effect = e && llmInUse(e) ? "AI cleanup on this PC turns off." : "You can download it again any time.";
    await deleteModel(e, effect, (s) => {
        llmNote = s;
    });
}
/** Settings → AI cleanup → This PC model: pick, download, use or delete a cleanup model. */
export const LLM_DOWNLOAD_ROW = `
<div class="fl-row lw-dl-row" id="llm_dl_row" data-needs="local" hidden>
  <div class="fl-row-text">
    <div class="fl-row-title"><label for="llm_dl_model">This PC model</label></div>
    <div class="fl-row-desc"><span id="llm_dl_hw"></span><span class="lw-status-sub"><span class="lw-dl-bar" id="llm_dl_bar" hidden><span></span></span><span id="llm_dl_status"></span></span></div>
  </div>
  <div class="fl-row-control">
    <select id="llm_dl_model" class="fl-select lw-model-select" aria-label="AI cleanup model on this PC"></select>
    <span class="fl-badge fl-badge-light" id="llm_dl_chip" hidden></span>
    ${NOT_ON_SERVER_BADGE("llm_dl_missing")}
    <button type="button" class="fl-btn fl-btn-secondary" id="llm_dl_start">Download…</button>
    <button type="button" class="fl-btn fl-btn-secondary" id="llm_dl_import" hidden>Import from file…</button>
    <button type="button" class="fl-btn fl-btn-secondary" id="llm_dl_use" hidden>Use</button>
    <button type="button" class="fl-btn fl-btn-secondary" id="llm_dl_delete" hidden>Delete…</button>
    <button type="button" class="fl-btn fl-btn-secondary" id="llm_dl_stop" hidden>Cancel</button>
  </div>
</div>`;
const LLM_DELETE_DIALOG = `
<dialog id="llm_del_confirm" class="fl-dialog" aria-labelledby="llm_del_title">
  <h3 id="llm_del_title">Delete?</h3>
  <p id="llm_del_body"></p>
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-secondary" id="llm_del_cancel">Cancel</button>
    <button type="button" class="fl-btn fl-btn-destructive" id="llm_del_ok">Delete</button>
  </div>
</dialog>`;
/** prefs.hebrew_model → catalogue id. */
export const HEBREW_IDS = {
    zipformer: "zipformer-he-int8",
    parakeet_he: "parakeet-tdt-0.6b-v3-he-int8",
    ivrit_turbo: "ivrit-whisper-large-v3-turbo-q5_0",
};
let heStatus = null;
/** Where whisper would run on this PC (`whisper_backend`); undefined = not asked, null = asking. */
let whisperBackend;
/** Ask once (the backend loads the GPU whisper plugin, murmur_whisper_vulkan.dll, to list the GPUs). */
function askWhisperBackend() {
    if (whisperBackend !== undefined)
        return;
    whisperBackend = null;
    invoke("whisper_backend")
        .then((b) => {
        whisperBackend = b;
    })
        .catch((err) => {
        whisperBackend = { gpu: false, backend: "CPU", device: "CPU", plugin: null, error: String(err) };
    })
        .finally(renderHebrewRow);
}
const onGpu = (b) => b.backend.toLowerCase() !== "cpu";
/** "Runs on …" for a loaded Hebrew model; `whisper` = the model is a whisper one (GPU possible). */
export function runsOnLine(b, whisper) {
    if (!b)
        return "";
    if (onGpu(b))
        return ` Runs on the graphics chip (${b.device}, ${b.backend}).`;
    if (!whisper)
        return " Runs on the CPU.";
    // Older backends without cpu_why: the full error, else no reason.
    const why = b.cpu_why ?? (b.gpu_error ? `the graphics chip failed (${b.gpu_error})` : "");
    return ` Runs on the CPU${why ? `: ${why}` : ""}, so expect slow dictations; Zipformer is faster.`;
}
/** Where a Hebrew model would run before it is loaded, from the whisper probe. */
function wouldRunLine(e, rec) {
    if (e.engine !== "whisper")
        return "";
    const b = whisperBackend;
    if (!b)
        return "";
    if (b.gpu)
        return ` This PC runs it on its graphics chip (${b.device}, ${b.backend}).`;
    const why = b.cpu_why ?? "no graphics chip found";
    return ` It would run on the CPU, slowly: ${why}.${rec && rec.id !== e.id ? ` Recommended here: ${rec.title}.` : ""}`;
}
/** True when `languages` forces Hebrew (exactly one, `he`/`he-IL`/`iw`). */
export function hebrewChosen(languages) {
    return languages?.length === 1 && isHebrewCode(languages[0]);
}
/** The Hebrew model folder from the server's library (D41) the prefs use instead of the catalogue one; "" = none. */
export function hebrewServerDir(prefs = prefsStore.get()) {
    return prefs?.hebrew_model_dir?.trim() ?? "";
}
/** The catalogue entry of the chosen Hebrew model (undefined = none). */
export function hebrewEntry(choice) {
    return models.entry(HEBREW_IDS[choice ?? ""] ?? "");
}
/** A Hebrew model is chosen and on disk (catalogue `installed`). */
export function hebrewReady(choice) {
    if (choice !== "none" && hebrewServerDir())
        return true;
    return Boolean(hebrewEntry(choice)?.installed);
}
function renderHebrewRow() {
    const sel = document.getElementById("hebrew_model");
    if (!sel)
        return;
    if (models.entry(HEBREW_IDS.ivrit_turbo))
        askWhisperBackend();
    // "(recommended)" follows where whisper runs: ivrit turbo on a GPU, Zipformer on the CPU.
    const hebrew = catalog.filter((c) => c.language === "he");
    const rec = machineFit
        ? hebrew.find((c) => c.id === machineFit?.hebrew)
        : hebrew.find((c) => (whisperBackend?.gpu ? c.recommended_gpu : c.recommended));
    for (const o of Array.from(sel.options)) {
        const c = models.entry(HEBREW_IDS[o.value] ?? "");
        const base = o.dataset.label ?? o.textContent ?? "";
        o.dataset.label = base;
        o.textContent = c && c === rec ? `${base} (recommended)` : base;
    }
    const e = hebrewEntry(sel.value);
    const wantHe = hebrewChosen(prefsStore.get()?.languages);
    const line = $("he_status");
    const credit = $("he_credit");
    const start = $("he_download");
    const stop = $("he_stop");
    const imp = $("he_import");
    const bar = $("he_bar");
    const busy = Boolean(e && models.busy(e.id));
    const complete = e ? (e.complete ?? e.installed) : false;
    const missing = models.notOnServer(e);
    $("he_missing").hidden = !e || e.installed || busy || !missing;
    start.hidden = !e || complete || busy || !models.canStart(e);
    start.disabled = models.busy();
    imp.hidden = !e || complete || busy || !e.importable;
    imp.disabled = models.busy();
    stop.hidden = !busy;
    bar.hidden = !busy;
    credit.replaceChildren();
    if (e?.license) {
        credit.append(`${e.license} · `, html(extLink(e.page, "model page")));
    }
    credit.hidden = !e;
    if (e)
        start.textContent = `Download ${mb(e.missing || e.size)}…`;
    const set = (text, cls = "") => {
        line.textContent = text;
        line.className = `hint${cls ? ` ${cls}` : ""}`;
        // A Hebrew problem (Hebrew chosen, no model) opens the Advanced fold the row sits in.
        const fold = line.closest("details");
        if (cls === "err" && fold)
            fold.open = true;
    };
    if (!e) {
        set(wantHe ? "Your language is Hebrew, but with no Hebrew model it uses This PC model." : "Hebrew uses This PC model.", wantHe ? "err" : "");
        return;
    }
    const p = models.progress(e.id);
    if (p && busy) {
        bar.firstElementChild.style.width = `${p.total ? Math.round((p.received / p.total) * 100) : 0}%`;
        set(progressLine(p, e));
        return;
    }
    if (p?.state === "error") {
        set(progressLine(p, e), "err");
        return;
    }
    const custom = hebrewServerDir();
    if (custom) {
        set(`Uses ${custom} (from the Murmur server).`, "ok");
        return;
    }
    if (!e.installed) {
        const how = missing
            ? "not on the Murmur server; ask its admin, or download from Hugging Face"
            : e.available
                ? "press Download"
                : e.importable
                    ? "get it from its model page, then Import from file"
                    : "get it from its model page";
        set(`Not downloaded yet: ${how} (${mb(e.size)}).${wantHe ? " Until then Hebrew uses This PC model." : ""}${wouldRunLine(e, rec)}${fitSuffix(e.id)}`, wantHe ? "err" : "");
        if (!e.available)
            credit.append(" · ", html(extLink(e.page, "Download page")));
        return;
    }
    // Installed before the language-ID model came with it (H6).
    const noLid = complete
        ? ""
        : ` Auto-detect needs a ${mb(e.missing ?? 0)} language-ID model: ${e.available ? "press Download" : "get it from the Whisper model page"}${e.importable ? ` or import ${e.files.find((f) => f.extra)?.name ?? "it"}` : ""}.`;
    switch (heStatus?.state) {
        case "ready":
            set(`Ready for Hebrew (loaded in ${heStatus.load_ms} ms).${runsOnLine(heStatus.backend, e.engine === "whisper")}${noLid}`, "ok");
            break;
        case "loading":
            set("Loading…");
            break;
        case "failed":
            set(`Failed to load: ${heStatus.message}`, "err");
            break;
        case "missing":
            set(`Not found: ${heStatus.path}`, "err");
            break;
        default:
            set("Downloaded. Loads when this PC's engine is in use.");
    }
}
/** Settings → Speech to text: the Hebrew model (D33 route) row. */
export const HEBREW_ROW = `
<div class="fl-row lw-dl-row" id="he_row">
  <div class="fl-row-text">
    <div class="fl-row-title"><label for="hebrew_model">Hebrew model</label></div>
    <div class="fl-row-desc">Used when you speak Hebrew.<span class="lw-status-sub"><span class="lw-dl-bar" id="he_bar" hidden><span></span></span><span id="he_status"></span></span><span class="lw-status-sub lw-he-credit" id="he_credit" hidden></span></div>
  </div>
  <div class="fl-row-control">
    <select id="hebrew_model" class="fl-select lw-model-select" data-save="prefs" aria-label="Hebrew model">
      <option value="zipformer">Zipformer</option>
      <option value="ivrit_turbo">ivrit.ai Whisper turbo</option>
      <option value="parakeet_he">Parakeet</option>
      <option value="none">None</option>
    </select>
    ${NOT_ON_SERVER_BADGE("he_missing")}
    <button type="button" class="fl-btn fl-btn-secondary" id="he_download" hidden>Download…</button>
    <button type="button" class="fl-btn fl-btn-secondary" id="he_import" hidden>Import from file…</button>
    <button type="button" class="fl-btn fl-btn-secondary" id="he_stop" hidden>Cancel</button>
  </div>
</div>`;
// ------------------------------------------------------------ Speaker labels in meetings (D223)
/** The outcome of a delete, until a model comes or goes. */
let spkNote = "";
const speakersModel = () => catalog.find((c) => c.engine === "speakers");
function renderSpeakersRow() {
    const row = document.getElementById("spk_row");
    if (!row)
        return;
    const e = speakersModel();
    row.hidden = !e;
    if (!e)
        return;
    const p = models.progress(e.id);
    const busy = models.busy(e.id);
    const missing = models.notOnServer(e);
    const show = (id, on) => {
        const b = $(id);
        b.hidden = !on;
        return b;
    };
    show("spk_missing", !e.installed && !busy && missing);
    const start = show("spk_download", !e.installed && !busy && models.canStart(e));
    start.disabled = models.busy();
    start.textContent = `Download ${mb(e.size)}…`;
    show("spk_import", !e.installed && !busy && !!e.importable).disabled = models.busy();
    show("spk_stop", busy);
    show("spk_delete", e.installed && !busy);
    $("spk_bar").hidden = !busy;
    if (p && busy)
        $("spk_bar").firstElementChild.style.width = `${p.total ? Math.round((p.received / p.total) * 100) : 0}%`;
    const line = $("spk_status");
    const tell = p && (busy || p.state === "error" || (p.state === "cancelled" && !e.installed));
    line.textContent = tell ? progressLine(p, e) : spkNote || (e.installed ? "Downloaded." : missing ? NOT_ON_SERVER : "");
    line.className = `hint${p?.state === "error" ? " err" : ""}`;
    showCredit($("spk_credit"), e);
}
/** Settings → Speech to text → Advanced: the speaker-label model. */
export const SPEAKERS_ROW = `
<div class="fl-row lw-dl-row" id="spk_row" hidden>
  <div class="fl-row-text">
    <div class="fl-row-title">Speaker labels</div>
    <div class="fl-row-desc">Speaker 1, 2, 3 in meetings instead of Others.<span class="lw-status-sub"><span class="lw-dl-bar" id="spk_bar" hidden><span></span></span><span id="spk_status"></span></span><span class="lw-status-sub lw-he-credit" id="spk_credit" hidden></span></div>
  </div>
  <div class="fl-row-control">
    ${NOT_ON_SERVER_BADGE("spk_missing")}
    <button type="button" class="fl-btn fl-btn-secondary" id="spk_download" hidden>Download…</button>
    <button type="button" class="fl-btn fl-btn-secondary" id="spk_import" hidden>Import from file…</button>
    <button type="button" class="fl-btn fl-btn-secondary" id="spk_stop" hidden>Cancel</button>
    <button type="button" class="fl-btn fl-btn-secondary" id="spk_delete" hidden>Delete…</button>
  </div>
</div>`;
// ------------------------------------------------------------ Settings → Engines → Murmur server: Models on the Murmur server (D41)
const KIND_LABEL = {
    stt: "Speech to text",
    hebrew: "Hebrew",
    llm: "AI cleanup",
    lid: "Language detection",
    vad: "Voice activity",
};
const SLOT_LABEL = {
    stt_whisper: "the model on this PC (Whisper)",
    stt_parakeet: "the model on this PC (Parakeet)",
    hebrew_zipformer: "the Hebrew model (streaming)",
    hebrew_parakeet: "the Hebrew model (Parakeet)",
    hebrew_whisper: "the Hebrew model (Whisper)",
    llm: "AI cleanup on this PC",
    lid: "language detection (auto-detect → Hebrew)",
    speakers: "speaker labels in meetings",
};
function serverRow(m) {
    const pid = m.catalogue_id ?? serverProgressId(m.id);
    const p = models.progress(pid);
    const busy = models.busy(pid);
    const row = document.createElement("div");
    row.className = "lw-srv-model";
    row.dataset.srvId = m.id;
    const text = document.createElement("div");
    text.className = "lw-srv-text";
    const title = document.createElement("div");
    title.className = "fl-row-title";
    title.textContent = m.title;
    const meta = document.createElement("div");
    meta.className = "fl-row-desc";
    meta.textContent = `${m.slot === "speakers" ? "Speaker labels" : KIND_LABEL[m.kind]}${m.language ? ` · ${m.language}` : ""} · ${mb(m.size)}${m.engine ? ` · ${m.engine}` : ""}${m.catalogue_id ? " · same as the built-in model" : ""}`;
    const status = document.createElement("div");
    status.className = "hint lw-srv-status";
    text.append(title, meta, status);
    const ctl = document.createElement("div");
    ctl.className = "fl-row-control";
    const btn = (label, act) => {
        const b = document.createElement("button");
        b.type = "button";
        b.className = "fl-btn fl-btn-secondary";
        b.textContent = label;
        b.dataset.srvAct = act;
        b.dataset.srvId = m.id;
        return b;
    };
    if (!m.slot) {
        status.textContent = `Can't be used here: ${m.reason ?? "unknown"}.`;
    }
    else if (busy) {
        const bar = html(`<span class="lw-dl-bar"><span style="width:${p && p.total ? Math.round((p.received / p.total) * 100) : 0}%"></span></span>`);
        status.append(bar, p ? progressLine(p, models.entry(m.catalogue_id ?? "")) : "");
        ctl.append(btn("Cancel", "cancel"));
    }
    else {
        if (p?.state === "error") {
            status.textContent = progressLine(p);
            status.classList.add("err");
        }
        else if (p?.state === "cancelled" && !m.installed) {
            status.textContent = progressLine(p);
        }
        else if (m.in_use) {
            status.textContent = `Downloaded and in use for ${SLOT_LABEL[m.slot]}.`;
            status.classList.add("ok");
        }
        else if (m.installed) {
            status.textContent = `Downloaded. Press Use for ${SLOT_LABEL[m.slot]}.`;
        }
        else {
            status.textContent = `For ${SLOT_LABEL[m.slot]}.`;
        }
        if (!m.installed) {
            const b = btn(`Download ${mb(m.size)}…`, "start");
            b.disabled = models.busy();
            ctl.append(b);
        }
        else if (!m.in_use) {
            const b = btn("Use", "start");
            b.disabled = models.busy();
            ctl.append(b);
        }
    }
    row.append(text, ctl);
    return row;
}
function renderServerModels() {
    const box = document.getElementById("srv_models");
    if (!box)
        return;
    const group = $("srv_group");
    const lib = serverLib;
    group.hidden = !lib?.configured;
    if (!lib?.configured)
        return;
    const note = $("srv_note");
    if (lib.error) {
        note.textContent = `Could not read the Murmur server's library: ${lib.error}`;
        note.className = "hint err";
    }
    else if (!lib.models.length) {
        note.textContent = "The Murmur server lists no models.";
        note.className = "hint";
    }
    else {
        note.textContent = "";
        note.className = "hint";
    }
    box.replaceChildren(...(lib.models ?? []).map(serverRow));
}
/** Settings → Engines → Murmur server: the server's model library (shown when a server is set).
 *  The wrapper takes data-needs, so applyNeeds can't unhide a group with no server. */
export const SERVER_MODELS_GROUP = `
<div data-needs="local">
<section class="lw-section" id="srv_group" hidden>
  <h3 class="fl-group-title lw-title-badge">Models on the Murmur server <button type="button" class="fl-btn fl-btn-ghost lw-btn-sm" id="srv_refresh">Refresh</button></h3>
  <div class="fl-group">
    <div class="fl-row">
      <div class="fl-row-text"><div class="fl-row-desc">Download one to use it on this PC.<span class="lw-status-sub" id="srv_note"></span></div></div>
    </div>
    <div id="srv_models" class="lw-srv-list"></div>
  </div>
</section>
</div>`;
// ------------------------------------------------------------ Download models from (D79)
/** Settings → Speech to text → Advanced: where downloads come from, shown while a server is set. */
export const SOURCE_ROW = `
<div class="fl-row" id="src_row" hidden>
  <div class="fl-row-text">
    <div class="fl-row-title"><label for="model_source">Download from</label></div>
    <div class="fl-row-desc">Speech and cleanup models. The Murmur server works offline.</div>
  </div>
  <div class="fl-row-control">
    <select id="model_source" class="fl-select lw-w220" data-save="prefs" aria-label="Download models from">
      <option value="server">Murmur server</option>
      <option value="huggingface">Hugging Face</option>
    </select>
  </div>
</div>`;
/** Where downloads come from now: the backend's answer (server_library::Origin), seen in the catalogue. */
export function downloadSource() {
    return models.fromServer() ? "server" : "huggingface";
}
let sourceKey = "";
/** Show the source row, and re-read the catalogue and the server's library when the server or the choice changed. */
function sourceChanged() {
    const row = document.getElementById("src_row");
    if (row)
        row.hidden = !hasServer();
    const key = `${serverHost()}|${prefsStore.get()?.model_source ?? ""}`;
    if (key === sourceKey)
        return;
    const first = sourceKey === "";
    sourceKey = key;
    if (first)
        return;
    serverLib = undefined;
    void models
        .refresh()
        .then(() => (models.fromServer() ? models.refreshServer() : undefined))
        .catch(() => { });
}
/** Pick where downloads come from (setup's switch; Settings saves through data-save). */
export async function setDownloadSource(source) {
    await prefsStore.save({ model_source: source });
}
export const modelsFeature = {
    init() {
        document.body.append(html(DIALOG));
        document.body.append(html(LLM_DELETE_DIALOG));
        document.body.append(html(IMPORT_DIALOG));
        // Browse buttons next to path fields (data-browse = the field's id).
        document.addEventListener("click", (e) => {
            const t = e.target;
            const b = t.closest("[data-browse]");
            if (b)
                void browse(b.dataset.browse ?? "");
            const link = t.closest("[data-open-url]");
            if (link) {
                e.preventDefault();
                openExternal(link.dataset.openUrl ?? "");
            }
        });
        const sel = document.getElementById("dl_model");
        sel?.addEventListener("change", renderSettingsRow);
        document.getElementById("dl_start")?.addEventListener("click", () => {
            void models.confirmAndStart($("dl_model").value);
        });
        document.getElementById("dl_stop")?.addEventListener("click", () => void models.cancel($("dl_model").value));
        document.getElementById("dl_import")?.addEventListener("click", () => void models.importFlow($("dl_model").value));
        models.onChange(renderSettingsRow);
        models.onChange(renderLlmRow);
        prefsStore.subscribe(() => renderLlmRow());
        const llmSel = () => $("llm_dl_model").value;
        document.getElementById("llm_dl_model")?.addEventListener("change", () => {
            llmNote = "";
            renderLlmRow();
        });
        document.getElementById("llm_dl_start")?.addEventListener("click", () => {
            llmNote = "";
            void models.confirmAndStart(llmSel());
        });
        document.getElementById("llm_dl_stop")?.addEventListener("click", () => void models.cancel(llmSel()));
        document.getElementById("llm_dl_import")?.addEventListener("click", () => {
            llmNote = "";
            void models.importFlow(llmSel());
        });
        document.getElementById("llm_dl_use")?.addEventListener("click", () => void useLlm(llmSel()));
        document.getElementById("llm_dl_delete")?.addEventListener("click", () => void deleteLlm(llmSel()));
        models.onChange(renderSpeakersRow);
        document.getElementById("spk_download")?.addEventListener("click", () => {
            spkNote = "";
            void models.confirmAndStart(speakersModel()?.id ?? "");
        });
        document.getElementById("spk_import")?.addEventListener("click", () => {
            spkNote = "";
            void models.importFlow(speakersModel()?.id ?? "");
        });
        document.getElementById("spk_stop")?.addEventListener("click", () => void models.cancel(speakersModel()?.id ?? ""));
        document.getElementById("spk_delete")?.addEventListener("click", () => {
            void deleteModel(speakersModel(), "Meetings say Others again.", (s) => {
                spkNote = s;
            });
        });
        models.onChange(renderHebrewRow);
        models.onChange(renderServerModels);
        document.getElementById("srv_refresh")?.addEventListener("click", () => void models.refreshServer());
        document.addEventListener("click", (ev) => {
            const b = ev.target.closest("[data-srv-act]");
            if (!b)
                return;
            const id = b.dataset.srvId ?? "";
            if (b.dataset.srvAct === "start")
                void models.serverStart(id);
            else {
                const m = serverLib?.models.find((x) => x.id === id);
                if (m)
                    void models.cancel(m.catalogue_id ?? serverProgressId(m.id));
            }
        });
        prefsStore.subscribe(() => renderHebrewRow());
        prefsStore.subscribe(sourceChanged);
        views.onDev(sourceChanged);
        document.getElementById("hebrew_model")?.addEventListener("change", renderHebrewRow);
        document.getElementById("he_download")?.addEventListener("click", () => {
            const e = hebrewEntry($("hebrew_model").value);
            if (e)
                void models.confirmAndStart(e.id);
        });
        document.getElementById("he_import")?.addEventListener("click", () => {
            const e = hebrewEntry($("hebrew_model").value);
            if (e)
                void models.importFlow(e.id);
        });
        document.getElementById("he_stop")?.addEventListener("click", () => {
            const e = hebrewEntry($("hebrew_model").value);
            if (e)
                void models.cancel(e.id);
        });
        void onEvent("model:hebrew", (ev) => {
            heStatus = ev.payload;
            renderHebrewRow();
        });
        void onEvent("model:download", (ev) => {
            const p = ev.payload;
            const prev = progress.get(p.id);
            const started = prev?.started || Date.now();
            // An import keeps its wording through verifying / done / error.
            const via = p.state === "importing" || (prev?.via === "import" && p.state !== "downloading") ? "import" : undefined;
            progress.set(p.id, { ...p, started, via });
            if (p.state === "done" || p.state === "error" || p.state === "cancelled") {
                // The backend pointed the engine at the new model: take its prefs.
                if (p.state === "done")
                    void prefsStore.load().catch(() => { });
                void models.refresh().catch(() => { });
                if (serverLib?.configured)
                    void models.refreshServer();
            }
            notify();
        });
    },
    async load() {
        const info = await invoke("get_model_status").catch(() => ({ hebrew: null }));
        heStatus = info.hebrew ?? null;
        await models.refresh();
        if (models.fromServer())
            void models.refreshServer();
    },
};
/** A "Browse" button for a path field (`field` = the input's id). */
export function browseButton(field, label = "Browse") {
    return `<button type="button" class="fl-btn fl-btn-secondary" data-browse="${field}">${label}</button>`;
}
/** Inline link that opens `url` in the browser (allowlisted hosts only). */
export function extLink(url, text, cls = "lw-link") {
    return `<a class="${cls}" href="${url}" data-open-url="${url}">${text}</a>`;
}
/** Settings → Speech to text → Advanced: download or import another speech model. */
export const DOWNLOAD_ROW = `
<div class="fl-row lw-dl-row" id="dl_row" hidden>
  <div class="fl-row-text">
    <div class="fl-row-title"><label for="dl_model">Other models</label></div>
    <div class="fl-row-desc">Download one, or import one you copied here.<span class="lw-status-sub"><span class="lw-dl-bar" id="dl_bar" hidden><span></span></span><span id="dl_status"></span></span><span class="lw-status-sub lw-he-credit" id="dl_credit" hidden></span></div>
  </div>
  <div class="fl-row-control">
    <select id="dl_model" class="fl-select lw-model-select" aria-label="Model to download"></select>
    ${NOT_ON_SERVER_BADGE("dl_missing")}
    <button type="button" class="fl-btn fl-btn-secondary" id="dl_start">Download…</button>
    <button type="button" class="fl-btn fl-btn-secondary" id="dl_import" hidden>Import from file…</button>
    <button type="button" class="fl-btn fl-btn-secondary" id="dl_stop" hidden>Cancel</button>
  </div>
</div>`;

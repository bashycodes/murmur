// Settings → Data and privacy (docs/design/app-design/SettingsPrivacy.dc.html):
// what leaves this PC (one row per function on an engine off this PC, from
// the Functions map, D177; changed on each function's page), history
// retention, back up & restore (D240), and the opt-in debug log (README
// "Debug log").
import { $, askDialog, el, setStatus, showSaved } from "../../lib/dom.js";
import { leaveRows } from "../../lib/privacy-rows.js";
import { fnCtx } from "../../features/functions.js";
import { dateTime } from "../../lib/format.js";
import { invoke, onEvent } from "../../lib/ipc.js";
import { ICON, iconSvg } from "../../lib/icons.js";
import { group, heading, row, toggle } from "../../lib/markup.js";
import { prefsStore } from "../../lib/prefs-store.js";
import { router } from "../../lib/router.js";
import { views } from "../../lib/views.js";
import { reloadHistory } from "../home.js";
/** A "What leaves this PC" row: icon tile, title + desc, On/Unencrypted, Edit →. */
function leave(title, desc, cloud, warn, page) {
    const r = el("div", "fl-row lw-leave");
    r.innerHTML = `<span class="lw-tile">${iconSvg(cloud ? ICON.cloud : ICON.server)}</span>
    <div class="fl-row-text"><div class="fl-row-title"></div><div class="fl-row-desc"></div></div>
    <span class="fl-badge ${warn ? "fl-badge-warning" : "fl-badge-success"}">${warn ? "Unencrypted" : "On"}</span>
    <button type="button" class="lw-link lw-leave-edit" data-go="${page}">Edit →</button>`;
    r.querySelector(".fl-row-title").textContent = title;
    r.querySelector(".fl-row-desc").textContent = desc;
    return r;
}
const TEMPLATE = `
${heading("Data and privacy", "No account, no telemetry. Everything that can leave this PC.")}
${group("What leaves this PC", `<div class="fl-row lw-leave" id="leave_none">
    <span class="lw-tile">${iconSvg(ICON.chip)}</span>
    <div class="fl-row-text"><div class="fl-row-title">Nothing</div><div class="fl-row-desc">Everything runs on this PC. Nothing is sent over the network.</div></div>
  </div>
  <div class="fl-row lw-leave" id="leave_unknown" hidden>
    <span class="lw-tile">${iconSvg(ICON.chip)}</span>
    <div class="fl-row-text"><div class="fl-row-title">Not known yet</div><div class="fl-row-desc">Functions didn't load. Each function's page shows its engine.</div></div>
    <button type="button" class="lw-link lw-leave-edit" data-go="settings-functions">Functions →</button>
  </div><div id="leave_rows"></div>`)}
${group("History", row("Keep dictation history", "Shown on Home. Stored only on this PC.", `<select id="retention" class="fl-select lw-w160" aria-label="Keep dictation history">
      <option value="keep">Forever</option>
      <option value="days_30">30 days</option>
      <option value="days_7">7 days</option>
      <option value="never">Don't keep</option>
    </select>`) +
    row("Keep recordings for retry", "So Retry on Home can transcribe them again.", `<select id="retry_audio_keep" class="fl-select lw-w160" aria-label="Keep recordings for retry">
        <option value="0">Don't keep</option>
        <option value="5">Newest 5</option>
        <option value="10">Newest 10</option>
        <option value="20">Newest 20</option>
        <option value="50">Newest 50</option>
        <option value="100">Newest 100</option>
      </select>`) +
    row("Delete all history", "Erases every saved dictation from disk. This can't be undone.", `<button type="button" id="hist_clear" class="fl-btn fl-btn-destructive">Delete</button>`))}
${group("Back up & restore", row("Back up to a file", "Not encrypted. No keys, models, audio or plugin scripts.", `<button type="button" id="bk_save" class="fl-btn fl-btn-secondary">Back up…</button>`) +
    row("Restore from a file", "Replaces this PC's settings and data.", `<button type="button" id="bk_open" class="fl-btn fl-btn-secondary">Restore…</button>`))}
<p class="lw-status-line"><span id="bk_status" role="status"></span></p>
${group("Troubleshooting", row("Debug log", `For bug reports. <b>Includes what you said.</b> Never uploaded.`, toggle("dev_debug_log", "Debug log")) +
    row("Log file", `<span id="dev_debug_count">Empty</span>`, `<button type="button" class="fl-btn fl-btn-ghost" id="dev_debug_clear">Clear</button>
       <button type="button" class="fl-btn fl-btn-secondary" id="dev_debug_open">Open folder</button>`, `id="dev_debug_file"`))}
<p class="lw-status-line"><span id="priv_status"></span></p>

<dialog id="hist_clear_dlg" class="fl-dialog">
  <h3>Delete all history?</h3>
  <p>Every saved dictation is erased from this PC. This can't be undone.</p>
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-secondary" id="hist_clear_cancel">Cancel</button>
    <button type="button" class="fl-btn fl-btn-destructive" id="hist_clear_ok">Delete all</button>
  </div>
</dialog>

<dialog id="bk_ask" class="fl-dialog" aria-labelledby="bk_ask_title">
  <h3 id="bk_ask_title">Replace this PC's data?</h3>
  <p id="bk_ask_body"></p>
  <p>This can't be undone. Murmur restarts.</p>
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-secondary" id="bk_ask_cancel">Cancel</button>
    <button type="button" class="fl-btn fl-btn-destructive" id="bk_ask_ok">Replace</button>
  </div>
</dialog>

<dialog id="bk_no" class="fl-dialog" aria-labelledby="bk_no_title">
  <h3 id="bk_no_title">Nothing was restored</h3>
  <p id="bk_no_why"></p>
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-primary" id="bk_no_ok">OK</button>
  </div>
</dialog>

<dialog id="dev_debug_off" class="fl-dialog">
  <h3>Debug log turned off</h3>
  <p id="dev_debug_off_body">The log still holds transcripts of earlier dictations. Delete it now?</p>
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-secondary" id="dev_debug_keep">Keep the file</button>
    <button type="button" class="fl-btn fl-btn-destructive" id="dev_debug_delete">Delete the log</button>
  </div>
</dialog>`;
/** The summary rows: which functions send audio or text off this PC. */
function showLeaves() {
    const rows = leaveRows(views.fns, fnCtx());
    $("leave_unknown").hidden = rows !== null;
    $("leave_none").hidden = rows === null || rows.length > 0;
    $("leave_rows").replaceChildren(...(rows ?? []).map((r) => leave(r.title, r.desc, r.cloud, r.warn, r.page)));
}
/** Older files may hold `day` (24 hours, before the redesign): show it as is. */
function showRetention(r) {
    const s = $("retention");
    if (r === "day" && ![...s.options].some((o) => o.value === "day"))
        s.add(new Option("24 hours", "day"));
    s.value = r;
}
async function saveRetention() {
    try {
        await prefsStore.save({ retention: $("retention").value });
        showSaved("priv_status");
        await reloadHistory();
    }
    catch (e) {
        setStatus("priv_status", String(e), false);
    }
}
/** A value saved outside the list (another count) is shown as is. */
function showRetryKeep(n) {
    const s = $("retry_audio_keep");
    const v = String(n ?? 20);
    if (![...s.options].some((o) => o.value === v))
        s.add(new Option(`Newest ${v}`, v));
    s.value = v;
}
async function saveRetryKeep() {
    try {
        await prefsStore.save({ retry_audio_keep: Number($("retry_audio_keep").value) });
        showSaved("priv_status");
        await reloadHistory();
    }
    catch (e) {
        setStatus("priv_status", String(e), false);
    }
}
async function clearHistory() {
    if (!(await askDialog("hist_clear_dlg", "hist_clear_ok", "hist_clear_cancel")))
        return;
    try {
        await invoke("history_clear");
        setStatus("priv_status", "History deleted", true);
    }
    catch (e) {
        setStatus("priv_status", String(e), false);
    }
    await reloadHistory();
}
// ------------------------------------------------------ back up & restore
/** `f` with both buttons off: a large backup takes seconds. */
async function backupBusy(f) {
    const buttons = [$("bk_save"), $("bk_open")];
    for (const b of buttons)
        b.disabled = true;
    setStatus("bk_status", "", true);
    try {
        await f();
    }
    finally {
        for (const b of buttons)
            b.disabled = false;
    }
}
async function backUp() {
    try {
        setStatus("bk_status", (await invoke("backup_save")) ?? "", true);
    }
    catch (e) {
        setStatus("bk_status", String(e), false);
    }
}
async function restore() {
    try {
        const f = await invoke("backup_open");
        if (!f)
            return;
        const yes = await askDialog("bk_ask", "bk_ask_ok", "bk_ask_cancel", () => {
            const made = Date.parse(f.created);
            const day = Number.isNaN(made) ? "" : ` on ${dateTime(made)}`;
            $("bk_ask_body").textContent = `The backup was made${day} with Murmur ${f.app_version}. It holds ${f.holds.join(", ")}.${f.too_old ? ` ${f.too_old}` : ""}`;
        });
        if (!yes)
            return void (await invoke("backup_cancel"));
        setStatus("bk_status", "Restoring…", true);
        await invoke("backup_restore");
    }
    catch (e) {
        setStatus("bk_status", "", true);
        await askDialog("bk_no", "bk_no_ok", "bk_no_ok", () => ($("bk_no_why").textContent = String(e)));
    }
}
/** Murmur restarted for a restore: say here how it went. */
export async function showRestored() {
    const o = await invoke("backup_outcome");
    if (!o)
        return false;
    router.go("settings-privacy");
    setStatus("bk_status", o.text, o.ok);
    $("bk_status").scrollIntoView({ block: "center" });
    return true;
}
// ------------------------------------------------------------- debug log
function showDebugLog(v) {
    $("dev_debug_log").checked = v.enabled;
    $("dev_debug_file").title = v.path;
    const n = v.count;
    let line = n === null ? "Not readable" : n === 0 ? "Empty" : n === 1 ? "1 entry" : `${n} entries`;
    if (v.stats.write_errors > 0)
        line += ` · ${v.stats.write_errors} write errors (ignored)`;
    if (v.stats.dropped > 0)
        line += ` · ${v.stats.dropped} dropped`;
    $("dev_debug_count").textContent = line;
}
async function debugCall(cmd, args, okText) {
    try {
        const v = await invoke(cmd, args);
        setStatus("priv_status", okText, true);
        return v;
    }
    catch (e) {
        setStatus("priv_status", String(e), false);
        return null;
    }
}
async function loadDebugLog() {
    try {
        showDebugLog(await invoke("debug_log_status"));
    }
    catch (e) {
        setStatus("priv_status", String(e), false);
    }
}
/** Turning the log off offers to delete what it already holds. */
function askClearDebugLog(count) {
    $("dev_debug_off_body").textContent =
        `The log still holds ${count === 1 ? "1 entry" : `${count} entries`} with transcripts of earlier dictations. Delete it now?`;
    return askDialog("dev_debug_off", "dev_debug_delete", "dev_debug_keep");
}
async function debugLogToggled() {
    const on = $("dev_debug_log").checked;
    const v = await debugCall("debug_log_set", { enabled: on }, on ? "Debug log on: transcripts are being written" : "Debug log off");
    if (!v) {
        $("dev_debug_log").checked = !on;
        return;
    }
    showDebugLog(v);
    if (!on && (v.count ?? 0) > 0 && (await askClearDebugLog(v.count ?? 0))) {
        const c = await debugCall("debug_log_clear", {}, "Debug log off and deleted");
        if (c)
            showDebugLog(c);
    }
}
export const settingsPrivacyPage = {
    id: "settings-privacy",
    area: "settings",
    template: TEMPLATE,
    init() {
        $("retention").addEventListener("change", () => void saveRetention());
        $("hist_clear").addEventListener("click", () => void clearHistory());
        $("retry_audio_keep").addEventListener("change", () => void saveRetryKeep());
        $("bk_save").addEventListener("click", () => void backupBusy(backUp));
        $("bk_open").addEventListener("click", () => void backupBusy(restore));
        $("dev_debug_log").addEventListener("change", () => void debugLogToggled());
        $("dev_debug_open").addEventListener("click", () => void debugCall("debug_log_open_folder", {}, "Opened the log folder"));
        $("dev_debug_clear").addEventListener("click", () => void debugCall("debug_log_clear", {}, "Debug log deleted").then((v) => v && showDebugLog(v)));
        prefsStore.subscribe((p) => {
            showRetention(p.retention);
            showRetryKeep(p.retry_audio_keep);
            showLeaves();
        });
        views.onFns(showLeaves);
        void onEvent("history:changed", () => {
            if ($("dev_debug_log").checked)
                void loadDebugLog();
        });
        void loadDebugLog();
    },
    show() {
        showLeaves();
        void loadDebugLog();
    },
};

// Settings → Apps (D201): the Local API, an OpenAI-compatible endpoint on
// 127.0.0.1 that other apps on this PC use for speech to text. The switch
// and port save at once (`local_api_set`); keys are made by hand, shown
// once in a copy box, and removed with a confirm. Key names are user
// data: textContent only. Docs: docs/local-api.md.
import { $, askDialog, el, setStatus } from "../../lib/dom.js";
import { dateTime } from "../../lib/format.js";
import { invoke } from "../../lib/ipc.js";
import { group, heading, row, toggle } from "../../lib/markup.js";
/** The base URL apps are given. */
export const baseUrl = (port) => `http://127.0.0.1:${port}/v1`;
/** The Last used cell. */
export const lastUsedText = (k) => (k.last_used_ms ? dateTime(k.last_used_ms) : "Never");
export const settingsAppsPage = {
    id: "settings-apps",
    area: "settings",
    template: `
${heading("Apps", "Other apps on this PC can use Murmur for speech to text.")}
${group("", row("Local API", "OpenAI-compatible, on this PC only. Apps get your usual dictation text.", toggle("api_on", "Local API")) +
        row("Port", `Base URL: <code id="api_url"></code>`, `<input id="api_port" type="number" min="1024" max="65535" class="fl-input is-narrow" aria-label="Port" />`))}
<section class="lw-section">
  <h3 class="fl-group-title">Keys</h3>
  <div class="fl-group">
    <table class="lw-keys">
      <thead><tr><th>Name</th><th>Last used</th><th class="act" aria-label="Remove"></th></tr></thead>
      <tbody id="api_keys_rows"></tbody>
    </table>
    <p class="lw-empty-row" id="api_keys_empty">No keys yet.</p>
  </div>
</section>
<div class="lw-actions lw-actions-tight">
  <button type="button" id="api_new" class="fl-btn fl-btn-primary">New key</button>
  <span id="api_status" class="lw-status"></span>
</div>

<dialog id="api_name_dlg" class="fl-dialog" aria-labelledby="api_name_title">
  <h3 id="api_name_title">New key</h3>
  <input id="api_name" class="fl-input" maxlength="64" spellcheck="false" autocomplete="off" placeholder="App name" aria-label="App name" />
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-secondary" id="api_name_cancel">Cancel</button>
    <button type="button" class="fl-btn fl-btn-primary" id="api_name_ok">Create</button>
  </div>
</dialog>

<dialog id="api_secret_dlg" class="fl-dialog" aria-labelledby="api_secret_title">
  <h3 id="api_secret_title">Key created</h3>
  <p>Copy it now, it is shown once.</p>
  <div class="lw-secret">
    <input id="api_secret" class="fl-input lw-mono-input" readonly spellcheck="false" autocomplete="off" aria-label="The new key" />
    <button type="button" class="fl-btn fl-btn-secondary" id="api_secret_copy">Copy</button>
  </div>
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-primary" id="api_secret_done">Done</button>
  </div>
</dialog>

<dialog id="api_remove_dlg" class="fl-dialog" aria-labelledby="api_remove_title">
  <h3 id="api_remove_title"></h3>
  <p>Apps using it stop working at once.</p>
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-secondary" id="api_remove_cancel">Cancel</button>
    <button type="button" class="fl-btn fl-btn-destructive" id="api_remove_ok">Remove</button>
  </div>
</dialog>`,
    init() {
        $("api_on").addEventListener("change", () => void save());
        $("api_port").addEventListener("change", () => void save());
        $("api_new").addEventListener("click", () => void create());
        $("api_name").addEventListener("keydown", (e) => {
            if (e.key === "Enter")
                $("api_name_ok").click();
        });
        $("api_secret_copy").addEventListener("click", () => {
            void invoke("clipboard_copy", { text: $("api_secret").value });
        });
        const dlg = $("api_secret_dlg");
        $("api_secret_done").addEventListener("click", () => dlg.close());
        // However it closes, the key leaves the page.
        dlg.addEventListener("close", () => ($("api_secret").value = ""));
    },
    show(opened) {
        if (opened)
            void load();
    },
};
function render(v) {
    const on = $("api_on");
    on.checked = v.on;
    on.disabled = !v.available;
    $("api_port").value = String(v.port);
    $("api_url").textContent = baseUrl(v.port);
    const rows = v.keys.map((k) => {
        const tr = el("tr");
        const remove = el("button", "fl-btn fl-btn-ghost fl-btn-sm", "Remove");
        remove.type = "button";
        remove.addEventListener("click", () => void removeKey(k));
        const act = el("td", "act");
        act.append(remove);
        tr.append(el("td", "name", k.name), el("td", "", lastUsedText(k)), act);
        return tr;
    });
    $("api_keys_rows").replaceChildren(...rows);
    $("api_keys_empty").hidden = rows.length > 0;
    if (!v.available)
        setStatus("api_status", "This build has no local API", false);
}
async function load() {
    try {
        render(await invoke("local_api_get"));
    }
    catch (e) {
        setStatus("api_status", String(e), false);
    }
}
async function save() {
    const on = $("api_on").checked;
    const port = parseInt($("api_port").value, 10);
    try {
        render(await invoke("local_api_set", { on, port }));
        setStatus("api_status", "", true);
    }
    catch (e) {
        setStatus("api_status", String(e), false);
        await load();
    }
}
async function create() {
    const name = $("api_name");
    name.value = "";
    if (!(await askDialog("api_name_dlg", "api_name_ok", "api_name_cancel", () => name.focus())))
        return;
    try {
        const c = await invoke("local_api_create_key", { name: name.value });
        const input = $("api_secret");
        input.value = c.secret;
        $("api_secret_dlg").showModal();
        input.select();
        setStatus("api_status", "", true);
    }
    catch (e) {
        setStatus("api_status", String(e), false);
    }
    await load();
}
async function removeKey(k) {
    $("api_remove_title").textContent = `Remove ${k.name}?`;
    if (!(await askDialog("api_remove_dlg", "api_remove_ok", "api_remove_cancel")))
        return;
    try {
        render(await invoke("local_api_remove_key", { id: k.id }));
    }
    catch (e) {
        setStatus("api_status", String(e), false);
    }
}

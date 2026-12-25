// The sidebar's update card (D232): a newer Murmur on the server, one click
// that installs it, and what became of the click. Hidden otherwise.
import { $ } from "./lib/dom.js";
import { invoke, onEvent } from "./lib/ipc.js";
import { whatsNew } from "./whats-new.js";
const TITLE = {
    none: "",
    available: "Update available",
    downloading: "Downloading update",
    waiting: "Update is ready",
    installing: "Installing update",
    failed: "Update failed",
};
let view = { state: "none" };
function text(v) {
    if (v.state === "downloading")
        return `${v.percent}%`;
    if (v.state === "waiting")
        return `Installs after your ${v.busy}.`;
    if (v.state === "installing")
        return "Murmur opens again by itself.";
    return v.state === "failed" ? v.error : "";
}
/** A line, hidden when empty. */
function line(id, s) {
    const e = $(id);
    if (e.textContent !== s)
        e.textContent = s;
    e.hidden = !s;
}
function render(v) {
    view = v;
    $("update_card").hidden = v.state === "none";
    line("update_title", TITLE[v.state]);
    line("update_version", v.state === "none" ? "" : `Murmur ${v.version}`);
    line("update_notes", v.state === "available" ? (v.notes[0] ?? "") : "");
    line("update_text", text(v));
    line("update_go", v.state === "available" ? "Update" : v.state === "failed" ? "Try again" : "");
}
export const updateCard = {
    async init() {
        $("update_notes").addEventListener("click", () => {
            if (view.state === "available")
                whatsNew.show({ version: view.version, items: view.notes });
        });
        $("update_go").addEventListener("click", () => void invoke("update_install"));
        await onEvent("update:changed", (e) => render(e.payload));
        // Null in a build without updates.
        render((await invoke("update_state")) ?? { state: "none" });
    },
};

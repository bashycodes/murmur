// Small DOM helpers shared by every page. User text always goes in with
// textContent; `html()` is only for the pages' own static templates.
import { SavedHint } from "./saved-hint.js";
import { Serial } from "./serial.js";
export const $ = (id) => document.getElementById(id);
export function el(tag, cls, text) {
    const e = document.createElement(tag);
    if (cls)
        e.className = cls;
    if (text !== undefined)
        e.textContent = text;
    return e;
}
export function button(label, onClick, cls = "fl-btn fl-btn-secondary fl-btn-sm") {
    const b = el("button", cls, label);
    b.type = "button";
    b.addEventListener("click", onClick);
    return b;
}
export function setStatus(id, text, ok) {
    const s = $(id);
    s.textContent = text;
    s.classList.toggle("ok", ok);
    s.classList.toggle("err", !ok);
}
/** The control the user last changed, and when (the row the save marks). */
let lastChange = null;
globalThis.document?.addEventListener("change", (e) => (lastChange = { el: e.target, at: Date.now() }), true);
/** What a save may mark: a settings row, a list or table row, a style card, the meetings card. */
const SAVED_ROWS = ".fl-row, .fl-list-row, .fl-option, .lw-mt-detect, tr";
/** Long enough for a consent or confirm dialog between the change and the save. */
const CHANGE_FRESH_MS = 15000;
let savedHint = null;
/** A setting saved: clear the status line `statusId` (an old error) and show
 *  the check on `row`, or else on the changed control's row, with one "Saved"
 *  for screen readers (W17). */
export function showSaved(statusId, row) {
    setStatus(statusId, "", true);
    if (!savedHint) {
        const live = el("span", "lw-sr");
        live.setAttribute("role", "status");
        document.body.append(live);
        savedHint = new SavedHint((r, on) => r.classList.toggle("is-saved", on), 
        // A tick after the region is inserted, or the first "Saved" is not read.
        (on) => (on ? setTimeout(() => (live.textContent = "Saved"), 50) : (live.textContent = "")));
    }
    // An older change was some other edit; a removed control has no row to mark.
    const c = lastChange && Date.now() - lastChange.at < CHANGE_FRESH_MS ? lastChange.el : null;
    lastChange = null;
    savedHint.saved(row ?? (c?.isConnected ? c.closest(SAVED_ROWS) : null) ?? null);
}
/** A page's static markup (never user text) as nodes. */
export function html(markup) {
    const t = document.createElement("template");
    t.innerHTML = markup.trim();
    return t.content;
}
const SVG_NS = "http://www.w3.org/2000/svg";
export function svg(tag, attrs, text) {
    const e = document.createElementNS(SVG_NS, tag);
    for (const [k, v] of Object.entries(attrs))
        e.setAttribute(k, String(v));
    if (text !== undefined)
        e.textContent = text;
    return e;
}
/** One turn at a time per dialog: a second ask while it is open waits. */
const dialogTurns = new Map();
/** Show a <dialog> with an OK and a Cancel button; resolves to the choice.
 *  Asked again while it is open, the new ask waits for the open one to be
 *  answered (taking over its buttons would leave the first never answered).
 *  `prepare` fills the dialog's text just before it is shown. */
export function askDialog(id, okId, cancelId, prepare) {
    let turns = dialogTurns.get(id);
    if (!turns) {
        turns = new Serial();
        dialogTurns.set(id, turns);
    }
    return turns.run(() => {
        prepare?.();
        return showDialog(id, okId, cancelId);
    });
}
function showDialog(id, okId, cancelId) {
    const d = $(id);
    return new Promise((resolve) => {
        const done = (ok) => {
            $(okId).onclick = null;
            $(cancelId).onclick = null;
            d.oncancel = null;
            d.close();
            resolve(ok);
        };
        $(okId).onclick = () => done(true);
        $(cancelId).onclick = () => done(false);
        d.oncancel = (e) => {
            e.preventDefault();
            done(false);
        };
        d.showModal();
    });
}
/**
 * Time today, else date + time. Fine for a single status stamp; tables use
 * format.ts `dateTime`, a fixed format, so a column never mixes the two forms.
 */
export function when(ts) {
    const d = new Date(ts);
    const today = new Date();
    return d.toDateString() === today.toDateString()
        ? d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })
        : d.toLocaleString([], { dateStyle: "medium", timeStyle: "short" });
}
/** Set a field unless the user is typing in it. */
export function setValue(id, v) {
    const i = $(id);
    if (document.activeElement !== i)
        i.value = v;
}

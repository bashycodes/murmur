// The single owner of prefs.json on this page: the ONLY caller of
// `set_prefs`. Pages save a patch of the fields they own; the backend
// lays it over the saved prefs, so a save never rolls back another page's,
// or the backend's own. Field names mirror `src/prefs.rs` (snake_case).
import { invoke } from "./ipc.js";
let current = null;
/** What each save under way sends, oldest first. */
let sending = [];
const listeners = [];
/** `p` with the saves under way: what the pages show. */
function shownFrom(p) {
    return Object.assign({ ...p }, ...sending);
}
function publish(p) {
    current = p;
    const shown = shownFrom(p);
    for (const l of listeners)
        l(shown);
}
export const prefsStore = {
    /** The last saved (or loaded) prefs; null before `load()`. */
    get() {
        return current;
    },
    /** Called with the new prefs after every load, save or adopt, and in them
     *  what other saves still send: a page must not go back to the old value. */
    subscribe(l) {
        listeners.push(l);
    },
    async load() {
        const p = await invoke("get_prefs");
        publish(p);
        return p;
    },
    /** Save `patch` over the saved prefs. Throws the backend's error. */
    async save(patch) {
        if (!current)
            throw new Error("prefs not loaded yet");
        // A copy: the same patch may be sent twice.
        const mine = { ...patch };
        sending.push(mine);
        try {
            await invoke("set_prefs", { prefs: patch });
        }
        finally {
            sending = sending.filter((s) => s !== mine);
        }
        const next = { ...current, ...patch };
        publish(next);
        return next;
    },
    /** Save the fields of a page that the user changed. Those that still show
     *  the last known value are not sent: the backend may have a newer one (a
     *  model import). */
    async saveShown(shown) {
        if (!current)
            throw new Error("prefs not loaded yet");
        const was = shownFrom(current);
        const changed = Object.entries(shown).filter(([k, v]) => JSON.stringify(v) !== JSON.stringify(was[k]));
        return prefsStore.save(Object.fromEntries(changed));
    },
    /** Take prefs the backend changed itself (e.g. `suggestion_accept`). */
    adopt(p) {
        publish(p);
    },
};

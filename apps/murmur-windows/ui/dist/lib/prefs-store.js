// The single owner of prefs.json on this page: the ONLY caller of
// `set_prefs`. Pages save a patch of the fields they own; the backend
// lays it over the saved prefs, so a save never rolls back another page's,
// or the backend's own. Field names mirror `src/prefs.rs` (snake_case).
import { invoke } from "./ipc.js";
let current = null;
/** What the saves under way send, and how many there are. */
let sending = {};
let saves = 0;
const listeners = [];
function publish(p) {
    current = p;
    for (const l of listeners)
        l(p);
}
export const prefsStore = {
    /** The last saved (or loaded) prefs; null before `load()`. */
    get() {
        return current;
    },
    /** Called with the new prefs after every load, save or adopt. */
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
        sending = { ...sending, ...patch };
        saves += 1;
        try {
            await invoke("set_prefs", { prefs: patch });
        }
        finally {
            saves -= 1;
            if (!saves)
                sending = {};
        }
        const next = { ...current, ...patch };
        publish(next);
        return next;
    },
    /** Save the fields of a page that the user changed. Those that still show
     *  the last known value are not sent: the backend may have a newer one (a
     *  model import). */
    async saveShown(shown) {
        const was = { ...current, ...sending };
        const changed = Object.entries(shown).filter(([k, v]) => JSON.stringify(v) !== JSON.stringify(was[k]));
        return prefsStore.save(Object.fromEntries(changed));
    },
    /** Take prefs the backend changed itself (e.g. `suggestion_accept`). */
    adopt(p) {
        publish(p);
    },
};

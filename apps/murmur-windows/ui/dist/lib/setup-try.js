// Setup's "Now try it" step (D75): the line under the practice box. A press
// that cannot start (no speech model, no server) says why here too, not only
// on the pill. Pure, so `npm test` runs it on the
// built dist without a page.
/** While the check's line is shown, look again this often (a server that
 *  comes up, a model that finishes loading clears it). */
export const RECHECK_MS = 5000;
/** A backend sentence without its final full stop, to put inside ours. */
const bare = (m) => m.trim().replace(/\.+$/, "");
/** Before the user talks: `null` = ready, nothing to say. `downloading`: a
 *  speech model download started in the model step is still running. */
export function readinessLine(r, downloading = false) {
    if (r.state === "ready")
        return null;
    if (downloading) {
        return { text: "The speech model is still downloading. Hold the shortcut once it's done.", bad: false };
    }
    return {
        text: `Dictation can't work yet. ${r.message} You can fix it later in Settings.`,
        bad: true,
    };
}
/** A failed readiness call (e.g. the app is still starting). */
export function readinessErrorLine(e) {
    return { text: `Couldn't check whether dictation is ready: ${String(e)}`, bad: true };
}
/** A dictation made since setup opened arrived; not one that failed (its row says why), nor a change to an older one. */
export const arrived = (row, openedAt) => !!row && row.ts >= openedAt && !row.error;
/** Why a finished dictation gave no text. */
export const notHeard = (l) => `That didn't work: ${bare(l.notice ?? l.empty_reason ?? l.error ?? l.status)}. Try again.`;
/** While and after the user holds the shortcut. `null` = keep the current line
 *  (resting, or a finished dictation, which `dev:route` / history report). */
export function pillLine(s) {
    switch (s.state) {
        case "active_ptt":
            return { text: "Listening… let go when you're done.", bad: false };
        case "active_locked":
            return { text: "Listening…", bad: false };
        case "processing":
            return { text: "Turning your words into text…", bad: false };
        case "error":
            return {
                text: `That didn't work: ${bare(s.message ?? "unknown error")}. Try again.`,
                bad: true,
            };
        case "notice":
            return { text: `${bare(s.message ?? "Nothing came through")}. Hold the shortcut, speak, then let go.`, bad: true };
        default:
            return null;
    }
}

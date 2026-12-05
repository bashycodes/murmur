// What the Murmur bar's bubble shows for a pill state (src/overlay.ts).
// Pure, so `npm test` checks it on the built dist.
import { fixFor } from "./fix-for.js";
/** How much of the selection the "Reading aloud" bubble shows. */
export const READING_CHARS = 80;
/** `lead` ("Reading aloud", or "Paused") and the start of `text` on one line. */
export function reading(text, lead = "Reading aloud") {
    const t = text.trim().replace(/\s+/g, " ");
    return `${lead}: ${t.length > READING_CHARS ? `${t.slice(0, READING_CHARS).trimEnd()}…` : t}`;
}
/** The bubble of a pill state; null = none of its own (the live transcript
 *  or a cloud notice may use the bubble then). */
export function bubbleFor(s) {
    const text = s.message ?? "";
    if (!text)
        return null;
    if (s.state === "answer")
        return { text, kind: "answer", fix: null };
    if (s.state === "speaking") {
        if (s.generating)
            return { text: "Generating…", kind: "speaking", fix: null, generating: true };
        return s.paused
            ? { text: reading(text, "Paused"), kind: "speaking", fix: null, pause: "resume" }
            : // A missing voice ("No Hebrew voice installed") leads while the default one reads.
                { text: reading(text, s.notice ? `${s.notice} · Reading aloud` : undefined), kind: "speaking", fix: null, pause: "pause" };
    }
    if (s.state === "error" || s.state === "notice")
        return { text, kind: s.state, fix: fixFor(text) };
    return null;
}

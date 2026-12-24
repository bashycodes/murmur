// Setup's "Set up with my organization" (D222, src/org_setup.rs): what the
// page shows for each state of its three steps. Pure, so `npm test` runs it
// on the built dist without a page.
/** An error of `invoke` as a failure (Tauri's own errors are plain text). */
export function asFailure(e) {
    const f = e;
    return typeof f?.text === "string" ? { code: f.code ?? "", text: f.text } : { code: "", text: String(e) };
}
export function orgView(s) {
    const code = s.failed?.code ?? "";
    const started = s.step > 0 || s.running || !!s.failed;
    const mark = (i) => {
        if (!started || (i === 2 && s.step > 1 && !s.model))
            return null;
        if (s.step > i)
            return "Done";
        if (s.step < i)
            return "";
        if (s.running)
            return "Working…";
        return code === "folder" || code === "no_setup" ? "" : "Not done";
    };
    let next = "Connect";
    if (s.running)
        next = s.step === 0 ? "Connecting…" : "Setting up…";
    else if (s.step === 3)
        next = "Finish";
    else if (code === "folder")
        next = "Open folder";
    else if (code === "no_setup")
        next = s.onboarded ? "Close" : "Continue";
    else if (s.failed)
        next = "Try again";
    return {
        next,
        back: s.running && s.step === 2 ? "Stop" : "Back",
        backOff: s.running && s.step < 2,
        anyway: code === "plaintext",
        fingerprint: code === "cert_untrusted" || code === "cert_mismatch",
        marks: [0, 1, 2].map(mark),
    };
}
/** What is left to do after the last step, all of it; empty = ready. */
export function leftLine(notes, ask) {
    return [...notes, ...(ask ? ["Your organization uses OpenRouter. Allow it, or finish without it."] : [])].join(" ");
}
/** Red, or only the next question or what the person asked for. */
export function isError(f) {
    return !["folder", "no_setup", "cancelled"].includes(f.code);
}
/** The line for a failure; a folder is named before it is opened. */
export function failureLine(f) {
    return f.code === "folder" ? `The speech model is in ${f.text}. Open it only if you know this folder.` : f.text;
}

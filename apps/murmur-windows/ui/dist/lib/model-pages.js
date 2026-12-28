// Pure rules behind the decluttered Speech to text and AI cleanup pages:
// the This PC model status chip, the "AI engines are skipped" warning, the
// formatting rules that follow the cleanup level (D27), the one "Give up
// after" that sets every cleanup engine's time limit, the Murmur server
// engine lines (D98) and `languageNames` ("he" → "Hebrew"). No DOM, so
// node tests run them on the built dist.
/** Windows paths compare without case and with either slash. */
const samePath = (a, b) => a.replace(/\//g, "\\").toLowerCase() === b.replace(/\//g, "\\").toLowerCase();
/** The catalogue model the This PC engine loads: `engine`'s entry at `path` (empty = `defaultPath`). */
export function pcModelEntry(catalog, engine, path, defaultPath) {
    const want = path.trim() || defaultPath;
    if (!want)
        return undefined;
    return catalog.find((c) => c.engine === engine && !c.language && samePath(c.dest, want));
}
/**
 * The status chip of the This PC model. `status` is the backend's model
 * state (`model:status`). A cold model nobody loaded yet is "idle" (D94) and
 * reads "On standby"; an installed model that is not ready reads "Installed",
 * never "Loading".
 */
export function pcModelChip(o) {
    const chip = (text, kind) => ({ text, kind, download: false });
    if (o.busy)
        return chip("Downloading…", "light");
    if (o.status === "ready")
        return chip("Ready", "success");
    if (o.status === "failed")
        return chip("Failed", "destructive");
    if (o.entry && !o.entry.installed)
        return o.canDownload ? { text: "", kind: "light", download: true } : chip("Not downloaded", "warning");
    if (o.status === "missing")
        return chip("Missing", "destructive");
    if (o.status === "idle")
        return chip("On standby", "light");
    return o.entry ? chip("Installed", "light") : chip("", "light");
}
/**
 * The chip next to AI cleanup's "This PC model": shown only for a model
 * that is here and not downloading ("In use" when cleanup loads it); a
 * model not here yet gets Download / Import buttons instead (null).
 */
export function llmModelChip(o) {
    if (!o.installed || o.busy)
        return null;
    return o.inUse ? { text: "In use", kind: "success", download: false } : { text: "Installed", kind: "light", download: false };
}
/** The level that runs no AI model (D27): Rules only. */
export const noAiLevel = (level) => level === "none";
/** The inline warning under the cleanup order: an AI engine is on but the level runs no AI. */
export function skippedWarning(level, levelName, aiEngineOn) {
    return aiEngineOn && noAiLevel(level) ? `AI engines are skipped at ${levelName}.` : "";
}
/** The backend's accepted cloud cleanup limits (murmur-router CLEANUP_TIMEOUT_RANGE_MS, CUSTOM_…). */
const CLOUD_RANGE = {
    openrouter: [800, 8000],
    custom: [800, 30000],
};
/** The cloud's time limit for the one "Give up after" value: the same, within what the provider accepts. */
export function cloudTimeout(provider, ms) {
    const [lo, hi] = CLOUD_RANGE[provider];
    return Math.min(hi, Math.max(lo, ms));
}
/** "2.5 seconds". */
export const seconds = (ms) => `${ms / 1000} seconds`;
/**
 * Under "Give up after" while the cloud engine is on and still has its own
 * limit (saved before the two were merged): says so until a time is picked.
 * `cloudMs` null = the cloud is off or not in this build.
 */
export function timeoutNote(localMs, provider, cloudMs) {
    if (cloudMs === null || cloudMs === cloudTimeout(provider, localMs))
        return "";
    return `The cloud still waits ${seconds(cloudMs)}; pick a time to use one for all.`;
}
/** English names of language codes ("he" → "Hebrew"); the codes without Intl.DisplayNames. */
export function languageNames(codes) {
    try {
        const dn = new Intl.DisplayNames(["en"], { type: "language" });
        return codes.map((c) => {
            try {
                return dn.of(c) ?? c;
            }
            catch {
                return c;
            }
        });
    }
    catch {
        return codes;
    }
}
/** The server's own words: very long ones are cut. */
const cut = (s, max = 80) => (s.length > max ? `${s.slice(0, max)}…` : s);
const modelName = (m) => cut(m?.title || m?.id || "");
/** The server's default speech model by title; an older server names no `models`: its `asr_model`. */
export function serverSpeechModel(h) {
    return h?.ok ? modelName(h.models?.speech) || cut(h.asr_model ?? "") : "";
}
/**
 * The models the Murmur server runs, from its health answer: "Parakeet · Hebrew: Zipformer" and
 * the AI cleanup model ("" = none, not named, or the server didn't answer).
 */
export function serverInUse(h) {
    if (!h?.ok)
        return { speech: "", cleanup: "" };
    const languages = Object.entries(h.models?.languages ?? {}).filter(([, m]) => modelName(m));
    const names = languageNames(languages.map(([code]) => code));
    const speech = [serverSpeechModel(h), ...languages.map(([, m], i) => `${names[i]}: ${modelName(m)}`)];
    return { speech: cut(speech.filter(Boolean).join(" · "), 300), cleanup: h.llm ? modelName(h.models?.cleanup) : "" };
}
/** What makes it another server, or another key; an empty token with `token_saved` is the saved one. */
export function serverKey(f) {
    return JSON.stringify([f.host, f.port, f.tls_pin_sha256, f.token, !f.token && !!f.token_saved]);
}
/** Failures that say the server can't be used; not `busy`, which an answering server says. */
const DOWN = ["connect_failed", "cert_untrusted", "timeout", "disconnected", "auth_failed", "proto_mismatch", "throttled"];
/**
 * When the saved server was last seen failing (Unix ms; 0 = not). The circuit alone isn't enough: it
 * can close again after 5 s, before a longer dictation ends and reports.
 */
export function serverDownAt(r, nowMs) {
    const l = r.last;
    const failed = l?.engine === "remote" && l.status === "ERROR" && DOWN.includes(l.fallback ?? "");
    return Math.max(r.circuit.open ? nowMs : 0, failed ? l.at_ms : 0);
}
/**
 * The newest answer of the server in the form's fields ([fields], a [serverKey]): the router's for
 * the saved server, or a Test's. None after the saved server failed ([downAt]) until it answers again.
 */
export function currentAnswer(o) {
    const isSaved = o.fields === o.saved;
    const at = (h) => h.checked_at_ms ?? 0;
    const test = o.tested?.server === o.fields ? o.tested.health : null;
    const known = isSaved ? o.health : null;
    const h = test && known ? (at(known) > at(test) ? known : test) : (test ?? known);
    return h && isSaved && at(h) <= o.downAt ? null : h;
}

// Plugins (the Plugins page; code keeps the old voice-action names): the stored model
// (`murmur_core::actions`, src/voice_actions.rs) and the linear editor's
// view of it. Pure, so tests/voice-actions.test.mjs can run it.
//
// The stored model is a graph (steps with ids and `next` edges, `entry` =
// the trigger's edges) so a node editor can load the same actions later.
// This editor draws only one shape: the trigger, an optional AI step that
// reads fields out of the dictation, then a primary sink and at most one
// "also" sink, both sent the same dictation. Any other shape
// opens read-only (`toLinear` returns null) and is saved back untouched.
/** Most actions (`murmur_core::actions::MAX_ACTIONS`; the backend checks again). */
export const MAX_ACTIONS = 20;
export const MAX_NAME = 40;
function isSink(s) {
    return !!s && ["paste", "webhook", "script"].includes(s.kind) && (s.next ?? []).length === 0;
}
/** The editor's view of `a`, or null when it is a shape the editor can't draw. */
export function toLinear(a) {
    if (a.trigger.kind !== "hold")
        return null;
    const first = a.entry.length === 1 ? a.steps.find((s) => s.id === a.entry[0]) : undefined;
    const aiStep = first?.kind === "interpret" ? first : undefined;
    const ids = aiStep ? (aiStep.next ?? []) : a.entry;
    const n = ids.length;
    if (n < 1 || n > 2 || a.steps.length !== n + (aiStep ? 1 : 0))
        return null;
    const sinks = ids.map((id) => a.steps.find((s) => s.id === id));
    if (!sinks.every(isSink))
        return null;
    const [p, also] = sinks.map((s) => ({
        kind: s.kind,
        url: s.url ?? "",
        ...(s.kind === "script" ? { path: s.path ?? "" } : {}),
    }));
    const ai = aiStep ? { prompt: aiStep.prompt ?? "", fields: (aiStep.fields ?? []).map((f) => ({ ...f })) } : null;
    return { name: a.name, enabled: a.enabled, chord: a.trigger.chord ?? "", ai, primary: p, also: also ?? null };
}
/** The fields box's text: one field per line, `name: hint`. */
export function fieldsText(fields) {
    return fields.map((f) => (f.hint?.trim() ? `${f.name}: ${f.hint.trim()}` : f.name)).join("\n");
}
/** The fields typed in the box (one per line or `;`-separated, `name: hint`). */
export function parseFields(text) {
    return text
        .split(/[\n;]/)
        .map((line) => {
        const at = line.indexOf(":");
        const name = (at < 0 ? line : line.slice(0, at)).trim();
        const hint = at < 0 ? "" : line.slice(at + 1).trim();
        return hint ? { name, hint } : { name };
    })
        .filter((f) => f.name);
}
/** `s` as a step: `old`'s id, and its other keys while the kind stays. */
function step(s, old, id) {
    const rest = { ...(old && old.kind === s.kind ? old : { id, kind: s.kind }) };
    delete rest.url;
    delete rest.path;
    if (s.kind === "webhook")
        return { ...rest, id, kind: "webhook", url: s.url.trim(), next: [] };
    if (s.kind === "script")
        return { ...rest, id, kind: "script", path: (s.path ?? "").trim(), next: [] };
    return { ...rest, id, kind: "paste", next: [] };
}
/** The stored action for an editor's `l`. Everything else of `base` stays:
 *  its id, template, layout, unknown keys, and each step's id (so a graph
 *  editor's positions still match); only a new step gets a new id. */
export function fromLinear(l, base) {
    const oldAi = base.steps?.find((s) => s.kind === "interpret");
    const old = (oldAi?.next ?? base.entry ?? []).map((id) => base.steps?.find((s) => s.id === id));
    const taken = (base.steps ?? []).map((s) => s.id);
    const fresh = (want) => {
        let id = want;
        for (let k = 2; taken.includes(id); k++)
            id = `${want}_${k}`;
        taken.push(id);
        return id;
    };
    const sinks = [l.primary, ...(l.also ? [l.also] : [])];
    const steps = sinks.map((s, i) => step(s, old[i], old[i]?.id ?? fresh(i ? "also" : "send")));
    const entry = steps.map((s) => s.id);
    if (l.ai) {
        const ai = {
            ...(oldAi ?? {}),
            id: oldAi?.id ?? fresh("ai"),
            kind: "interpret",
            prompt: l.ai.prompt.trim(),
            fields: l.ai.fields.map((f) => (f.hint?.trim() ? { name: f.name.trim(), hint: f.hint.trim() } : { name: f.name.trim() })),
            next: entry,
        };
        return {
            ...base,
            id: base.id,
            name: l.name.trim(),
            enabled: l.enabled,
            trigger: { kind: "hold", chord: l.chord.trim() },
            entry: [ai.id],
            steps: [ai, ...steps],
        };
    }
    return {
        ...base,
        id: base.id,
        name: l.name.trim(),
        enabled: l.enabled,
        trigger: { kind: "hold", chord: l.chord.trim() },
        entry,
        steps,
    };
}
/** Two sinks that would paste twice, POST to one URL or run one script twice. */
export function sameSink(a, b) {
    if (a.kind !== b.kind)
        return false;
    if (a.kind === "script")
        return (a.path ?? "").trim().toLowerCase() === (b.path ?? "").trim().toLowerCase();
    return a.kind === "paste" || a.url.trim() === b.url.trim();
}
/** The file name of a script path (Windows or / separators). */
export function fileName(path) {
    return path.trim().split(/[\\/]/).pop() ?? "";
}
/** A new action id (`va_` + 4 characters) none of `taken` has. */
export function newActionId(taken, random = Math.random) {
    for (;;) {
        const id = `va_${Math.floor(random() * 36 ** 4)
            .toString(36)
            .padStart(4, "0")}`;
        if (!taken.includes(id))
            return id;
    }
}
/** The URL without its query string: never shown in full (it may hold a token). */
export function redactUrl(url) {
    const u = url.trim();
    const cut = u.search(/[?#]/);
    return cut < 0 ? u : `${u.slice(0, cut)}?…`;
}
/** A URL the backend will at least try to check (https:// or http://). */
export function looksLikeUrl(url) {
    return /^https?:\/\/\S+$/i.test(url.trim());
}
/** Where one sink sends, in a few words. */
export function sinkLabel(s) {
    if (s.kind === "paste")
        return "Paste where you are";
    if (s.kind === "script")
        return s.path?.trim() ? `Script ${fileName(s.path)}` : "Script (no file yet)";
    return s.url.trim() ? `Webhook ${redactUrl(s.url)}` : "Webhook (no URL yet)";
}
/** One line for the list: where the action sends. */
export function summary(a) {
    const l = toLinear(a);
    if (!l)
        return "Made elsewhere: open it to see its steps";
    const sinks = [l.primary, ...(l.also ? [l.also] : [])].map(sinkLabel).join(" + ");
    return l.ai ? `AI reads ${l.ai.fields.map((f) => f.name).join(", ") || "fields"}, then ${sinks}` : sinks;
}
/** The line under the editor: what is missing, or what happens. */
export function actionStatus(l) {
    const sinks = [l.primary, ...(l.also ? [l.also] : [])];
    if (l.also && sameSink(l.primary, l.also)) {
        return { ready: false, text: "“Also send to” is the same as “Send to”: pick another place or nothing." };
    }
    const bad = sinks.find((s) => s.kind === "webhook" && s.url.trim() && !looksLikeUrl(s.url));
    if (bad)
        return { ready: false, text: "The URL must start with https:// or http://." };
    if (sinks.some((s) => s.kind === "webhook" && !s.url.trim()))
        return { ready: false, text: "Off until you set a URL." };
    if (sinks.some((s) => s.kind === "script" && !s.path?.trim()))
        return { ready: false, text: "Off until you choose a script." };
    if (l.ai && !l.ai.fields.length)
        return { ready: false, text: "Off until you list the fields for the AI step." };
    const names = l.ai?.fields.map((f) => f.name) ?? [];
    if (new Set(names).size < names.length)
        return { ready: false, text: "Two fields share a name." };
    const k = l.chord.trim();
    if (!k)
        return { ready: false, text: "Off until you set a shortcut." };
    if (!l.enabled)
        return { ready: false, text: "Switched off." };
    const where = sinks.map((s) => s.kind === "paste" ? "pasted where you are" : s.kind === "script" ? `given to ${fileName(s.path ?? "")}` : `sent to ${redactUrl(s.url)}`);
    const pasted = sinks.some((s) => s.kind === "paste");
    return {
        ready: true,
        text: `On: hold ${k}, speak and let go. ${l.ai ? "AI reads the fields, then the text is" : "The text is"} ${where.join(" and ")}${pasted ? "" : " and not pasted"}.`,
    };
}

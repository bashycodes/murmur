// The voice action editor's Test tab, its pure part: the step results the
// backend reports (`voice-action:steps`, src/action_run.rs) and how a
// retry folds into the rows on screen.
/** A run's steps on screen after a report: a retry replaces its step's row
 *  (or adds it), anything else is a new run. */
export function mergeSteps(shown, steps, retry) {
    if (!retry)
        return steps;
    const out = [...shown];
    for (const s of steps) {
        const at = out.findIndex((x) => x.id === s.id);
        if (at >= 0)
            out[at] = s;
        else
            out.push(s);
    }
    return out;
}
/** A row's heading: `hook · ok · 120 ms`. */
export function stepHeading(s) {
    return `${s.id || "action"} · ${s.ok ? "ok" : "failed"} · ${s.ms} ms`;
}
/** JSON shown indented, anything else as it came. */
export function pretty(text) {
    try {
        const v = JSON.parse(text);
        if (v && typeof v === "object")
            return JSON.stringify(v, null, 2);
    }
    catch {
        // not JSON
    }
    return text;
}

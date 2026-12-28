// Settings → Engines: the badge each engine card shows. Pure, so `npm test`
// checks it on the built dist.
/** A connection engine: not set up wins, then what is known about the saved
 *  settings (`null` = nothing since they were set up or changed). `edited`:
 *  the fields name another one, so a good answer says whose it is. */
export function engineBadge(setUp, test, edited = false) {
    if (!setUp)
        return ["Not set up", "light"];
    if (test === null)
        return ["Not tested", "light"];
    if (test && edited)
        return ["Saved settings: connected", "success"];
    return test ? ["Connected", "success"] : ["Error", "destructive"];
}
/** A model on this PC (speech `ModelStatus` or AI `LlmStatus` state). */
export function localModelBadge(state) {
    switch (state) {
        case "ready":
            return ["Loaded", "success"];
        case "idle":
            return ["Installed", "light"];
        case "loading":
            return ["Loading", "light"];
        case "off":
            return ["Off", "light"];
        case "missing":
            return ["Not installed", "warning"];
        default:
            return ["Error", "destructive"];
    }
}
/** An engine's name in Settings → Functions' dropdowns (D177). */
export function engineLabel(e) {
    return { device: "This PC", server: "Murmur server", own_ai: "AI server", openrouter: "OpenRouter" }[e] ?? e;
}

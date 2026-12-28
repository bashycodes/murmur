// The last DevView (`dev_get` / `dev_set`), OrView (`dev_or_*`) and
// Functions map (`dev_functions_get`) the page received, shared by every
// page that shows engine or cloud state. The page that fetched a view
// publishes it; others subscribe instead of reaching into each other.
const devListeners = [];
const orListeners = [];
const fnListeners = [];
const routeListeners = [];
export const views = {
    dev: null,
    or: null,
    /** D177: Settings → Functions (`dev_functions_get`); null until loaded or when it failed. */
    fns: null,
    onDev(l) {
        devListeners.push(l);
    },
    /** `views.dev.route` changed alone (a dictation, a Test). */
    onRoute(l) {
        routeListeners.push(l);
    },
    onOr(l) {
        orListeners.push(l);
    },
    onFns(l) {
        fnListeners.push(l);
    },
    setDev(v) {
        views.dev = v;
        for (const l of devListeners)
            l(v);
    },
    setRoute(r) {
        if (!views.dev)
            return;
        views.dev.route = r;
        for (const l of routeListeners)
            l();
    },
    /** null = a build without OpenRouter. */
    setOr(v) {
        const prev = views.or;
        views.or = v;
        for (const l of orListeners)
            l(v, prev);
    },
    setFns(v) {
        views.fns = v;
        for (const l of fnListeners)
            l();
    },
};

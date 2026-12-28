// The last DevView (`dev_get` / `dev_set`), OrView (`dev_or_*`) and
// Functions map (`dev_functions_get`) the page received, shared by every
// page that shows engine or cloud state. The page that fetched a view
// publishes it; others subscribe instead of reaching into each other.

import type { CleanupStatus, DevView, FunctionTile, OrView, RouteView } from "./types.js";

type DevListener = (v: DevView) => void;
type OrListener = (v: OrView | null, prev: OrView | null) => void;

const devListeners: DevListener[] = [];
const orListeners: OrListener[] = [];
const fnListeners: (() => void)[] = [];
const routeListeners: (() => void)[] = [];

export const views = {
  dev: null as DevView | null,
  or: null as OrView | null,
  /** D177: Settings → Functions (`dev_functions_get`); null until loaded or when it failed. */
  fns: null as FunctionTile[] | null,

  onDev(l: DevListener): void {
    devListeners.push(l);
  },
  /** `views.dev.route` changed alone (a dictation, a Test). */
  onRoute(l: () => void): void {
    routeListeners.push(l);
  },
  onOr(l: OrListener): void {
    orListeners.push(l);
  },
  onFns(l: () => void): void {
    fnListeners.push(l);
  },

  setDev(v: DevView): void {
    views.dev = v;
    for (const l of devListeners) l(v);
  },
  setRoute(r: RouteView): void {
    if (!views.dev) return;
    views.dev.route = r;
    for (const l of routeListeners) l();
  },
  /** null = a build without OpenRouter. */
  setOr(v: OrView | null): void {
    const prev = views.or;
    views.or = v;
    for (const l of orListeners) l(v, prev);
  },
  /** The cleanup status was read again (a contact with the server, the poll): told on when what pages show changed. */
  setCleanup(st: CleanupStatus): void {
    const v = views.or;
    if (!v) return;
    const prev = v.cleanup.status;
    if (
      prev.server_llm === st.server_llm &&
      prev.server_llm_model === st.server_llm_model &&
      !!prev.server_circuit?.open === !!st.server_circuit?.open
    )
      v.cleanup.status = st;
    else views.setOr({ ...v, cleanup: { ...v.cleanup, status: st } });
  },
  setFns(v: FunctionTile[] | null): void {
    views.fns = v;
    for (const l of fnListeners) l();
  },
};

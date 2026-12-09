// Settings → Engines (pages/settings/engines.ts): each card's status badge.
// This PC's models come from `get_model_status` and their events; the
// connection engines show "Not set up" until saved, then the last Test
// (features/engines.ts and features/openrouter.ts report it here). A saved
// change of address or key forgets the result.

import { engineBadge, localModelBadge, type Badge } from "../lib/engine-status.js";
import { invoke, onEvent } from "../lib/ipc.js";
import type { Feature } from "../lib/router.js";
import type { ModelStatus } from "../lib/types.js";
import { views } from "../lib/views.js";

type Conn = "server" | "own_ai" | "openrouter";
type Local = { state: string; path?: string; message?: string };

const tested: Record<Conn, boolean | null> = { server: null, own_ai: null, openrouter: null };
/** The saved address or key each result is for. */
const testedFor: Record<Conn, string> = { server: "", own_ai: "", openrouter: "" };

function show(id: string, [text, kind]: Badge): void {
  const b = document.getElementById(`engine_badge_${id}`);
  if (!b) return;
  b.textContent = text;
  b.className = `fl-badge fl-badge-${kind}`;
}

function savedSetup(id: Conn): string {
  if (id === "server") return views.dev?.form.host ?? "";
  if (id === "own_ai") return views.or?.cleanup.custom.base_url ?? "";
  return views.or?.key.set ? views.or.key.masked : "";
}

function render(): void {
  for (const id of ["server", "own_ai", "openrouter"] as Conn[]) {
    const s = savedSetup(id);
    if (s !== testedFor[id]) {
      testedFor[id] = s;
      tested[id] = null;
    }
    show(id, engineBadge(s !== "", tested[id]));
  }
}

/** A Test finished (or the server's last health check came in). */
export function testResult(id: Conn, ok: boolean): void {
  testedFor[id] = savedSetup(id);
  tested[id] = ok;
  render();
}

function showLocal(id: "device_speech" | "device_ai", m: Local): void {
  show(id, localModelBadge(m.state));
  const stem = (m.path ?? "").split(/[\\/]/).pop() ?? "";
  const line = m.message ?? (m.state === "off" ? "Off: AI cleanup uses the formatting rules only." : stem);
  const e = document.getElementById(`engine_${id}_text`);
  if (e) e.textContent = line;
}

export const engineCards: Feature = {
  init(): void {
    views.onDev(render);
    views.onOr(render);
    void onEvent<ModelStatus>("model:status", (e) => showLocal("device_speech", e.payload));
    void onEvent<Local>("llm:status", (e) => showLocal("device_ai", e.payload));
    render();
  },
  async load(): Promise<void> {
    const m = await invoke<{ status: ModelStatus; llm: Local }>("get_model_status");
    showLocal("device_speech", m.status);
    showLocal("device_ai", m.llm);
  },
};

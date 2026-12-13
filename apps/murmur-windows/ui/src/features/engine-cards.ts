// Settings → Engines (pages/settings/engines.ts): each engine row's status badge.
// This PC's models come from `get_model_status` and their events; the
// connection engines show "Not set up" until saved, then the last Test of
// the saved settings (features/engines.ts and features/openrouter.ts report
// it here). Saving another address, port, fingerprint, token or key
// forgets the result (`forgetTest` from the save paths, and a changed view).

import { engineBadge, localModelBadge, type Badge } from "../lib/engine-status.js";
import { invoke, onEvent } from "../lib/ipc.js";
import type { Feature } from "../lib/router.js";
import type { ModelStatus } from "../lib/types.js";
import { views } from "../lib/views.js";

type Conn = "server" | "own_ai" | "openrouter";
type Local = {
  state: string;
  path?: string;
  message?: string;
  load_ms?: number;
  backend?: { backend: string; device: string; gpu_error?: string };
};

/** "on the graphics chip (Intel Arc 140V); " / "on the CPU; " / "" (older engine). */
function where(b: Local["backend"]): string {
  if (!b) return "";
  if (b.backend.toLowerCase() !== "cpu") return `on the graphics chip (${b.device}); `;
  return b.gpu_error ? "on the CPU (the graphics chip failed to load it); " : "on the CPU; ";
}

/** This PC's AI model line (it moved here from AI cleanup's engine list, D177). */
function aiLine(m: Local, stem: string): string {
  if (m.state === "ready" && m.load_ms != null) return `${stem}. Private; ${where(m.backend)}loaded in ${(m.load_ms / 1000).toFixed(1)} s.`;
  if (m.state === "missing") return `Model file not found: ${m.path}. Dictation keeps working without cleanup.`;
  return m.message ?? (m.state === "off" ? "Not loaded: no function uses it." : stem);
}

const tested: Record<Conn, boolean | null> = { server: null, own_ai: null, openrouter: null };
/** What the page can see of the saved settings each result is for (the
 *  token and keys themselves never come back: their savers call forgetTest). */
const testedFor: Record<Conn, string> = { server: "", own_ai: "", openrouter: "" };

/** Edits not saved yet on the setup page (only the server form tracks this):
 *  undefined = none, null = not tested, else their last Test result. */
const edits: Record<Conn, boolean | null | undefined> = { server: undefined, own_ai: undefined, openrouter: undefined };

function show(id: string, [text, kind]: Badge): void {
  const b = document.getElementById(`engine_badge_${id}`);
  if (!b) return;
  b.textContent = text;
  b.className = `fl-badge fl-badge-${kind}`;
}

function savedSetup(id: Conn): string {
  if (id === "server") {
    const f = views.dev?.form;
    return f?.host ? JSON.stringify([f.host, f.port, f.tls_pin_sha256, f.token_saved]) : "";
  }
  if (id === "own_ai") {
    const c = views.or?.cleanup.custom;
    return c?.base_url ? JSON.stringify([c.base_url, c.key.masked]) : "";
  }
  return views.or?.key.set ? views.or.key.masked : "";
}

function render(): void {
  for (const id of ["server", "own_ai", "openrouter"] as Conn[]) {
    const s = savedSetup(id);
    const ok = s === testedFor[id] ? tested[id] : null;
    show(id, engineBadge(s !== "", ok, edits[id]));
  }
}

/** A Test of the saved settings finished (or the server's last health check came in). */
export function testResult(id: Conn, ok: boolean): void {
  testedFor[id] = savedSetup(id);
  tested[id] = ok;
  render();
}

/** The form's fields changed (not tested yet), or were saved (`on` false). */
export function setUnsaved(id: Conn, on: boolean): void {
  const next = on ? null : undefined;
  if (edits[id] === next) return;
  edits[id] = next;
  render();
}

/** A Test of the unsaved edits finished. */
export function editsTested(id: Conn, ok: boolean): void {
  edits[id] = ok;
  render();
}

/** New settings were saved: the last result no longer applies. */
export function forgetTest(id: Conn): void {
  tested[id] = null;
  render();
}

const local: Partial<Record<"device_speech" | "device_ai", Badge>> = {};

function showLocal(id: "device_speech" | "device_ai", m: Local): void {
  show(id, localModelBadge(m.state));
  // The This PC row on Engines (D194): an error or warning of either model, else the speech model's state.
  local[id] = localModelBadge(m.state);
  const both = [local.device_speech, local.device_ai].filter((b): b is Badge => !!b);
  show("pc", both.find((b) => b[1] === "destructive") ?? both.find((b) => b[1] === "warning") ?? both[0]);
  const stem = (m.path ?? "").split(/[\\/]/).pop() ?? "";
  const line = id === "device_ai" ? aiLine(m, stem.replace(/\.gguf$/i, "")) : (m.message ?? (m.state === "off" ? "Not loaded: no function uses it." : stem));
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

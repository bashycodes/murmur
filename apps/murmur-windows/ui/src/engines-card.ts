// The sidebar's Engines card: which engine turns speech into text and
// which cleans it up right now, from the Functions map (D177) like every
// function page's "Now" line; the dot is the engine's state (this PC's
// model, the Murmur server's health). Model names, never the server's host.
// A click opens Settings → Functions.

import { fnCtx } from "./features/functions.js";
import { $ } from "./lib/dom.js";
import { engineLabel } from "./lib/engine-status.js";
import { invoke, onEvent } from "./lib/ipc.js";
import { serverState } from "./lib/model-pages.js";
import { fnModel } from "./lib/privacy-rows.js";
import { prefsStore } from "./lib/prefs-store.js";
import { views } from "./lib/views.js";

type Load = { state: string; path?: string };

interface ModelInfo {
  status: Load;
  llm: Load;
}

let model: Load = { state: "loading" };
let llm: Load = { state: "off" };

const DOT: Record<string, string> = {
  ready: "var(--success-500)",
  loading: "var(--warning-400)",
  // Not loaded, loaded when needed (D24).
  idle: "var(--toggle-border)",
  missing: "var(--destructive-500)",
  failed: "var(--destructive-500)",
  plugin_missing: "var(--destructive-500)",
  off: "var(--toggle-border)",
};

function fileStem(path: string | undefined): string {
  const f = (path ?? "").split(/[\\/]/).pop() ?? "";
  return f.replace(/\.(gguf|bin)$/i, "");
}

/** "gemma-4 · Murmur server" and its dot, for Speech to text or AI cleanup. */
function label(f: "speech" | "cleanup"): [string, string] {
  if (f === "cleanup" && prefsStore.get()?.cleanup_level === "none") return ["Formatting rules only", DOT.off];
  const t = views.fns?.find((x) => x.function === f);
  if (!t?.engine) return ["Off", DOT.failed];
  const c = fnCtx();
  const named = (name: string): string => `${name ? `${name} · ` : ""}${engineLabel(t.engine ?? "")}`;
  if (t.engine === "server" && views.dev) {
    const s = serverState({ health: views.dev.route?.health, saved: views.dev.form });
    // The server names its speech model in its answers only; a server that is down runs none.
    const name = f === "speech" ? s.name : s.up === false ? "" : fnModel(t, c);
    return [named(name), s.up === null ? DOT.off : s.up ? DOT.ready : DOT.failed];
  }
  const text = named(t.engine === "device" && f === "cleanup" ? fileStem(llm.path) || "local model" : fnModel(t, c));
  if (t.engine === "device") return [text, DOT[(f === "speech" ? model : llm).state] ?? DOT.off];
  return [text, "var(--glow-300)"];
}

function render(): void {
  const card = $<HTMLElement>("engines_card");
  card.hidden = !views.dev;
  if (!views.dev) return;
  const [stt, sttDot] = label("speech");
  $<HTMLElement>("eng_stt").textContent = stt;
  $<HTMLElement>("eng_stt_dot").style.background = sttDot;
  const [ai, aiDot] = label("cleanup");
  $<HTMLElement>("eng_ai").textContent = ai;
  $<HTMLElement>("eng_ai_dot").style.background = aiDot;
}

export const enginesCard = {
  init(): void {
    views.onDev(render);
    views.onRoute(render);
    views.onOr(render);
    views.onFns(render);
    prefsStore.subscribe(render);
    void onEvent<Load>("model:status", (e) => {
      model = e.payload;
      render();
    });
    void onEvent<Load>("llm:status", (e) => {
      llm = e.payload;
      render();
    });
  },
  async load(): Promise<void> {
    const m = await invoke<ModelInfo>("get_model_status");
    model = m.status;
    llm = m.llm;
    render();
  },
};

// Settings → Functions (D177, pages/settings/functions.ts): each tile's
// engine dropdown from `dev_functions_get` (engines not set up are
// disabled, with a "Set up" link to Engines), saved at once with
// `dev_function_set`. OpenRouter asks its consent first (the dialogs of
// the AI provider page). Read aloud shows only its engine's voice options.

import { $, askDialog, setStatus } from "../lib/dom.js";
import { invoke } from "../lib/ipc.js";
import { prefsStore } from "../lib/prefs-store.js";
import type { Feature } from "../lib/router.js";
import type { DevView, Engine, FunctionTile, OrView } from "../lib/types.js";
import { views } from "../lib/views.js";
import { engineLabel } from "../lib/engine-status.js";
import { showOr } from "./openrouter.js";

let tiles: FunctionTile[] = [];

function render(): void {
  for (const t of tiles) {
    const sel = document.getElementById(`fn_engine_${t.function}`) as HTMLSelectElement | null;
    if (!sel || document.activeElement === sel) continue;
    const opts = t.options.map((o) => {
      const opt = new Option(o.missing ? `${engineLabel(o.engine)} · ${o.missing}` : engineLabel(o.engine), o.engine);
      opt.disabled = !!o.missing && o.engine !== t.engine;
      return opt;
    });
    if (!t.engine) {
      const none = new Option("Choose an engine", "");
      none.disabled = true;
      opts.unshift(none);
    }
    sel.replaceChildren(...opts);
    sel.value = t.engine ?? "";
    $<HTMLElement>(`fn_setup_${t.function}`).hidden = !t.options.some((o) => o.missing);
  }
  showVoiceRows();
}

/** Read aloud: the voice list for this PC or your server, the model fields for the own AI server. */
function showVoiceRows(): void {
  const e = tiles.find((t) => t.function === "read_aloud")?.engine ?? "device";
  for (const r of document.querySelectorAll<HTMLElement>("[data-fn-own]")) r.hidden = e !== "own_ai";
  for (const r of document.querySelectorAll<HTMLElement>("[data-fn-voice]")) r.hidden = e === "own_ai";
  for (const o of $<HTMLSelectElement>("read_aloud_voice").options) {
    o.hidden = o.value !== "" && o.value.startsWith("server:") !== (e === "server");
  }
}

async function load(): Promise<void> {
  try {
    tiles = await invoke<FunctionTile[]>("dev_functions_get");
    render();
  } catch {
    /* an older backend: the page stays empty */
  }
}

/** Save one dropdown; OpenRouter without its consent asks, then tries again. */
async function picked(f: string, sel: HTMLSelectElement): Promise<void> {
  const engine = sel.value as Engine;
  const set = (consent: boolean): Promise<{ tiles: FunctionTile[]; note: string | null }> =>
    invoke("dev_function_set", { function: f, engine, consent });
  try {
    let r;
    try {
      r = await set(false);
    } catch (e) {
      if (!String(e).startsWith("Accept sending")) throw e;
      const audio = f === "speech" || f === "meetings";
      const ok = audio
        ? await askDialog("or_stt_consent_dlg", "or_stt_consent_ok", "or_stt_consent_cancel")
        : await askDialog("or_cleanup_consent_dlg", "or_cleanup_consent_ok", "or_cleanup_consent_cancel");
      if (!ok) throw e;
      r = await set(true);
    }
    tiles = r.tiles;
    setStatus(`fn_msg_${f}`, r.note ?? "Saved", true);
    // The old lists, the AI model switch and Read aloud's voice changed with it.
    await prefsStore.load();
    views.setDev(await invoke<DevView>("dev_get"));
    if (views.or) showOr(await invoke<OrView>("dev_or_get"));
  } catch (e) {
    setStatus(`fn_msg_${f}`, String(e), false);
  }
  sel.blur();
  render();
}

export const functions: Feature = {
  init(): void {
    for (const sel of document.querySelectorAll<HTMLSelectElement>("[data-function]")) {
      sel.addEventListener("change", () => void picked(sel.dataset.function ?? "", sel));
    }
    // A key, address or model saved elsewhere can set an engine up.
    views.onDev(() => void load());
    views.onOr(() => void load());
    prefsStore.subscribe(showVoiceRows);
  },
  load,
  shown(page: string, opened: boolean): void {
    if (opened && page === "settings-functions") void load();
  },
};

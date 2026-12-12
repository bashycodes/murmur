// Settings → Functions (D177, pages/settings/functions.ts): each row's
// engine (the trailing value), the row opening its function's pane, and the
// pane's engine dropdown from `dev_functions_get` (engines not set up are
// disabled, with a "Set up" link to Engines), saved at once with
// `dev_function_set`. OpenRouter asks its consent first, and a pick that
// moves other functions asks once (the dialogs of the AI provider page). Read aloud shows only its engine's voice options.

import { $, askDialog, setStatus } from "../lib/dom.js";
import { invoke } from "../lib/ipc.js";
import { prefsStore } from "../lib/prefs-store.js";
import type { Feature } from "../lib/router.js";
import type { DevView, Engine, FunctionTile, OrView } from "../lib/types.js";
import { views } from "../lib/views.js";
import { engineLabel } from "../lib/engine-status.js";
import { CONFIRM, confirmMoves, showOr } from "./openrouter.js";

let tiles: FunctionTile[] = [];

/** `picked`: the dropdown just saved, refilled even though it has focus. */
function render(picked?: HTMLSelectElement): void {
  for (const t of tiles) {
    const sel = document.getElementById(`fn_engine_${t.function}`) as HTMLSelectElement | null;
    if (!sel) continue;
    // The row's value always follows; a focused dropdown is refilled only once saved.
    const value = $<HTMLElement>(`fn_value_${t.function}`);
    value.textContent = t.engine ? engineLabel(t.engine) : t.options.every((o) => o.missing) ? "Set up" : "Off";
    value.classList.toggle("is-off", !t.engine);
    if (document.activeElement === sel && sel !== picked) continue;
    const opts = t.options.map((o) => {
      const opt = new Option(o.missing ? `${engineLabel(o.engine)} · ${o.missing}` : engineLabel(o.engine), o.engine);
      opt.disabled = !!o.missing && o.engine !== t.engine;
      return opt;
    });
    if (!t.engine) {
      // Off (D177): nothing ran it at the migration; it fails named until picked.
      const none = new Option(t.automatic ? "Choose an engine" : "Off", "");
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

/** Save one dropdown. A pick that moves other functions (one cloud
 *  provider) or lands on OpenRouter without its consent asks once, then
 *  tries again; cancel changes nothing. */
async function picked(f: string, sel: HTMLSelectElement): Promise<void> {
  const engine = sel.value as Engine;
  const set = (answered: string): Promise<FunctionTile[]> => invoke("dev_function_set", { function: f, engine, answered });
  try {
    let r;
    let answered = "";
    // The error is the question to ask; the yes sends it back word for word,
    // so the backend knows the user saw exactly what changes.
    for (;;) {
      try {
        r = await set(answered);
        break;
      } catch (e) {
        const msg = String(e);
        if (msg === answered) throw e;
        const audio = f === "speech" || f === "meetings";
        let ok;
        if (msg.startsWith(CONFIRM)) ok = await confirmMoves(msg.slice(CONFIRM.length));
        else if (!msg.startsWith("Accept sending")) throw e;
        else if (audio) ok = await askDialog("or_stt_consent_dlg", "or_stt_consent_ok", "or_stt_consent_cancel");
        else ok = await askDialog("or_cleanup_consent_dlg", "or_cleanup_consent_ok", "or_cleanup_consent_cancel");
        if (!ok) {
          render(sel);
          return;
        }
        answered = msg;
      }
    }
    tiles = r;
    setStatus(`fn_msg_${f}`, "Saved", true);
    // The old lists, the AI model switch and Read aloud's voice changed with it.
    await prefsStore.load();
    views.setDev(await invoke<DevView>("dev_get"));
    if (views.or) showOr(await invoke<OrView>("dev_or_get"));
  } catch (e) {
    setStatus(`fn_msg_${f}`, String(e), false);
  }
  render(sel);
}

/** Show one function's pane (`f`), or the list (`null`, focus back on `from`'s row). */
function showPane(f: string | null, from?: string): void {
  $<HTMLElement>("fn_list").hidden = f !== null;
  for (const p of document.querySelectorAll<HTMLElement>("[data-fn-pane]")) p.hidden = p.dataset.fnPane !== f;
  document.getElementById("fn_list")?.closest(".fl-modal-body")?.scrollTo(0, 0);
  if (f) $<HTMLSelectElement>(`fn_engine_${f}`).focus();
  else if (from) $<HTMLElement>(`fn_row_${from}`).focus();
}

const openPane = (): string | undefined =>
  document.querySelector<HTMLElement>("[data-fn-pane]:not([hidden])")?.dataset.fnPane;

export const functions: Feature = {
  init(): void {
    for (const sel of document.querySelectorAll<HTMLSelectElement>("[data-function]")) {
      sel.addEventListener("change", () => void picked(sel.dataset.function ?? "", sel));
    }
    for (const b of document.querySelectorAll<HTMLElement>("[data-fn-open]")) {
      b.addEventListener("click", () => showPane(b.dataset.fnOpen ?? null));
    }
    for (const b of document.querySelectorAll<HTMLElement>("[data-fn-back]")) {
      b.addEventListener("click", () => showPane(null, openPane()));
    }
    // Esc on a pane goes back to the list, not out of Settings (settings.ts
    // skips a handled Esc); an open dialog gets it first.
    document.addEventListener("keydown", (e) => {
      const f = openPane();
      if (e.key !== "Escape" || !f || document.querySelector("dialog[open]")) return;
      if ($<HTMLElement>(`fn_pane_${f}`).offsetParent === null) return; // another page is on screen
      e.preventDefault();
      showPane(null, f);
    }, true);
    // A key, address or model saved elsewhere can set an engine up.
    views.onDev(() => void load());
    views.onOr((v) => {
      // The one-time notices (e.g. this PC no longer takes over from your server).
      $<HTMLElement>("fn_notice_box").hidden = !v?.notice;
      $<HTMLElement>("fn_notice").textContent = v?.notice ?? "";
      void load();
    });
    $<HTMLButtonElement>("fn_notice_ok").addEventListener("click", () =>
      void invoke<OrView>("dev_or_ack_notice").then(showOr, () => undefined),
    );
    prefsStore.subscribe(showVoiceRows);
  },
  load,
  shown(page: string, opened: boolean): void {
    if (opened && page === "settings-functions") {
      showPane(null); // back from another page: the list
      void load();
    }
  },
};

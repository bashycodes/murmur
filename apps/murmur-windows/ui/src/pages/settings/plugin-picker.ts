// The Plugins page: "New plugin" opens this template picker
// (lib/voice-action-templates.ts). A template copies its starter script, if
// any (`voice_action_template`), and hands its graph to the page's editor.
// A dialog of buttons: Tab or the arrow keys move, Enter picks, Esc closes.

import { $, el } from "../../lib/dom.js";
import { invoke } from "../../lib/ipc.js";
import { CARDS, templateAction } from "../../lib/voice-action-templates.js";
import type { VoiceAction } from "../../lib/voice-actions.js";

export const PICKER = `
<dialog id="va_pick" class="fl-dialog lw-tf-dialog" aria-labelledby="va_pick_title">
  <h3 id="va_pick_title">New plugin</h3>
  <p class="lw-tf-hint">Start from a template; you can change every step after.</p>
  <div class="lw-pick" id="va_pick_list" role="group" aria-label="Templates"></div>
  <p class="lw-tf-err" id="va_pick_err" role="alert"></p>
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-secondary" id="va_pick_cancel">Cancel</button>
  </div>
</dialog>`;

/** The arrow keys move between `list`'s buttons, round and round. */
export function arrowKeys(list: HTMLElement): void {
  list.addEventListener("keydown", (e) => {
    const d = (<Record<string, number>>{ ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 })[e.key];
    if (!d) return;
    e.preventDefault();
    const bs = [...list.querySelectorAll<HTMLButtonElement>("button:enabled")];
    const i = bs.indexOf(document.activeElement as HTMLButtonElement);
    bs[(i + d + bs.length) % bs.length].focus();
  });
}

/** Draw the templates; picking one calls `pick` with its graph for the
 *  new plugin id `fresh()`. */
export function initPicker(pick: (fresh: (id: string) => VoiceAction) => void): void {
  const dlg = $<HTMLDialogElement>("va_pick");
  const list = $<HTMLElement>("va_pick_list");
  list.replaceChildren(
    ...CARDS.map((c) => {
      const b = el("button", "fl-card lw-pick-card");
      b.type = "button";
      b.append(el("div", "fl-row-title", c.title), el("div", "fl-row-desc", c.desc));
      b.addEventListener("click", async () => {
        try {
          const path = c.script ? await invoke<string>("voice_action_template", { name: c.script }) : "";
          dlg.close();
          pick((id) => templateAction(c, path, id));
        } catch (e) {
          $<HTMLElement>("va_pick_err").textContent = String(e);
        }
      });
      return b;
    }),
  );
  arrowKeys(list);
  $<HTMLElement>("va_pick_cancel").addEventListener("click", () => dlg.close());
}

export function openPicker(): void {
  $<HTMLElement>("va_pick_err").textContent = "";
  $<HTMLDialogElement>("va_pick").showModal();
}

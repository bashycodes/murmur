// Settings → Voice actions: the template gallery (lib/voice-action-templates.ts).
// A card copies its starter script, if any (`voice_action_template`),
// and hands the pre-filled editor view to the page's editor.

import { $, el } from "../../lib/dom.js";
import { invoke } from "../../lib/ipc.js";
import { CARDS, prefill } from "../../lib/voice-action-templates.js";
import type { Linear } from "../../lib/voice-actions.js";

export const GALLERY = `
<section class="lw-section">
  <h2 class="fl-group-title">Start from a template</h2>
  <div class="lw-cards" id="va_gallery"></div>
</section>`;

/** Draw the cards; `pick` opens the editor with a card's pre-fill. */
export function initGallery(pick: (l: Linear, template: string) => void, fail: (msg: string) => void): void {
  $<HTMLElement>("va_gallery").replaceChildren(
    ...CARDS.map((c) => {
      const b = el("button", "fl-card lw-va-card");
      b.type = "button";
      b.append(el("div", "fl-row-title", c.title), el("div", "fl-row-desc", c.desc));
      b.addEventListener("click", async () => {
        try {
          const path = c.script ? await invoke<string>("voice_action_template", { name: c.script }) : "";
          pick(prefill(c, path), c.id);
        } catch (e) {
          fail(String(e));
        }
      });
      return b;
    }),
  );
}

/** No new action fits: the cards are off like "New voice action". */
export function galleryFull(full: boolean): void {
  for (const b of $<HTMLElement>("va_gallery").querySelectorAll("button")) b.disabled = full;
}

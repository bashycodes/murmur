// "What's new in Murmur 2.0" (D181): shown once over the window after an
// upgrade from 1.x (prefs `whats_new_2`: true only for a file 1.x wrote),
// never on a fresh install's first run; Settings → Appearance and app shows
// it again.
import { $, html } from "./lib/dom.js";
import { invoke } from "./lib/ipc.js";
import { prefsStore } from "./lib/prefs-store.js";
export const WHATS_NEW_TITLE = "What's new in Murmur 2.0";
/** [headline, one plain line]. */
export const WHATS_NEW = [
    ["Engines.", "Set up each engine once under Settings → Engines: this PC, your server, your own AI server and OpenRouter."],
    [
        "Functions.",
        "Settings → Functions picks one engine for each function. Nothing moves to another engine without you, and a failure names the engine.",
    ],
    ["Plugins and Auto.", "Plugins turn what you say into actions. Auto picks the plugin that fits; give it a shortcut under Shortcuts."],
];
/** Static text only (WHATS_NEW is this file's own). */
const MARKUP = `<dialog id="whats_new" class="fl-dialog" aria-labelledby="whats_new_title">
  <h3 id="whats_new_title">${WHATS_NEW_TITLE}</h3>
  <ul class="lw-whats-new">${WHATS_NEW.map(([h, t]) => `<li><b>${h}</b> ${t}</li>`).join("")}</ul>
  <p>Upgrading kept your setup: each function runs where it ran before.</p>
  <div class="lw-dialog-actions"><button type="button" class="fl-btn fl-btn-primary" id="whats_new_ok">Got it</button></div>
</dialog>`;
export const whatsNew = {
    init() {
        // On the body: a dialog inside a hidden page would not show.
        document.body.append(html(MARKUP));
        const d = $("whats_new");
        $("whats_new_ok").addEventListener("click", () => d.close());
        // Got it or Esc: seen, never shown by itself again. Only the flag is
        // written (the backend), never the page's whole cached prefs.
        d.addEventListener("close", () => {
            const p = prefsStore.get();
            if (!p?.whats_new_2)
                return;
            invoke("whats_new_seen").then(() => prefsStore.adopt({ ...(prefsStore.get() ?? p), whats_new_2: false }), (e) => console.error("whats_new_seen failed", e));
        });
        document.addEventListener("click", (e) => {
            if (e.target.closest("[data-whats-new]"))
                whatsNew.show();
        });
    },
    show() {
        const d = $("whats_new");
        if (!d.open)
            d.showModal();
    },
};

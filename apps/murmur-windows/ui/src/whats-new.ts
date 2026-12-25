// What's new: the newest release's notes, then the older ones folded
// (W27: from CHANGELOG.md at build time, `whats_new_notes`). Shown once
// over the window after an upgrade from 1.x (D181: prefs `whats_new_2`,
// true only for a file 1.x wrote), never on a fresh install's first run;
// Settings → Appearance and app shows it again. "Settings → Engines" and
// the like are links to the page.

import { $, el, html } from "./lib/dom.js";
import { invoke } from "./lib/ipc.js";
import { pageLinks, whatsNewTitle } from "./lib/page-links.js";
import { prefsStore } from "./lib/prefs-store.js";
import { views } from "./lib/views.js";

/** `whats_new::Release`. */
export interface Release {
  version: string;
  items: string[];
}

const MARKUP = `<dialog id="whats_new" class="fl-dialog" aria-labelledby="whats_new_title">
  <h3 id="whats_new_title">What's new</h3>
  <h4 class="lw-whats-new-ver" id="whats_new_ver" hidden></h4>
  <ul class="lw-whats-new" id="whats_new_items"></ul>
  <details class="lw-whats-new-older" id="whats_new_older" hidden>
    <summary>Older releases</summary>
    <div id="whats_new_older_list"></div>
  </details>
  <p id="whats_new_upgrade" hidden>Upgrading kept your setup: each function runs where it ran before.</p>
  <div class="lw-dialog-actions"><button type="button" class="fl-btn fl-btn-primary" id="whats_new_ok">Got it</button></div>
</dialog>`;

function items(r: Release): HTMLElement {
  const ul = el("ul", "lw-whats-new");
  ul.append(...r.items.map(item));
  return ul;
}

function item(text: string): HTMLElement {
  const li = el("li", "");
  for (const part of pageLinks(text)) {
    if (typeof part === "string") {
      li.append(part);
      continue;
    }
    // data-go: the app's page links (settings.ts) open it once the dialog closed.
    const a = el("button", "lw-link", part[0]);
    a.type = "button";
    a.dataset.go = part[1];
    a.addEventListener("click", () => $<HTMLDialogElement>("whats_new").close());
    li.append(a);
  }
  return li;
}

let newestVersion: string | undefined;
/** The installed app's own notes. */
let own: Release[] = [];

/** Title by the installed version; otherwise the notes name their own. */
function showTitle(): void {
  const title = whatsNewTitle(newestVersion, views.dev?.version);
  $<HTMLElement>("whats_new_title").textContent = title;
  const ver = $<HTMLElement>("whats_new_ver");
  ver.textContent = newestVersion ?? "";
  ver.hidden = !newestVersion || title !== "What's new";
}

function render(notes: Release[]): void {
  const [newest, ...older] = notes;
  if (!newest) return;
  newestVersion = newest.version;
  showTitle();
  $<HTMLElement>("whats_new_items").replaceChildren(...newest.items.map(item));
  $<HTMLElement>("whats_new_older_list").replaceChildren(
    ...older.flatMap((r) => [el("h4", "lw-whats-new-ver", r.version), items(r)]),
  );
  $<HTMLElement>("whats_new_older").hidden = older.length === 0;
}

export const whatsNew = {
  init(): void {
    // On the body: a dialog inside a hidden page would not show.
    document.body.append(html(MARKUP));
    const d = $<HTMLDialogElement>("whats_new");
    $<HTMLButtonElement>("whats_new_ok").addEventListener("click", () => d.close());
    invoke<Release[]>("whats_new_notes").then((r) => render((own = r)), (e) => console.error("whats_new_notes failed", e));
    // Got it or Esc: seen, never shown by itself again. Only the flag is
    // written (the backend), never the page's whole cached prefs.
    d.addEventListener("close", () => {
      const p = prefsStore.get();
      if (!p?.whats_new_2) return;
      invoke("whats_new_seen").then(
        () => prefsStore.adopt({ ...(prefsStore.get() ?? p), whats_new_2: false }),
        (e) => console.error("whats_new_seen failed", e),
      );
    });
    document.addEventListener("click", (e) => {
      if ((e.target as HTMLElement).closest("[data-whats-new]")) whatsNew.show();
    });
  },

  /** The app's own notes, or those of `update` (D232). */
  show(update?: Release): void {
    const d = $<HTMLDialogElement>("whats_new");
    render(update ? [update] : own);
    // The 2.0 upgrade line only over the upgrade's own showing.
    $<HTMLElement>("whats_new_upgrade").hidden = !prefsStore.get()?.whats_new_2;
    if (!d.open) d.showModal();
  },
};

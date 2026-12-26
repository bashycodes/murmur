// The search field at the top of the Settings sidebar: type, pick a
// suggestion, and the page opens with that setting scrolled into view and
// briefly highlighted. The index is read once from the mounted settings
// pages (each row's title and help text, as the DOM shows them), so it
// can't drift from what the pages show.

import type { Page } from "./router.js";

export interface SearchEntry {
  page: string;
  /** The page's heading, shown next to the label. */
  pageTitle: string;
  /** The row's title, as the page shows it. */
  label: string;
  help: string;
  /** The row on the mounted page (found once, at mount). */
  row: HTMLElement;
  /** Folded label, help, synonyms and page title, for matching. */
  hay: string;
  foldedLabel: string;
}

/** Most suggestions shown at once. */
export const MAX_SUGGESTIONS = 8;

/** Other words people use, keyed by page id (every row of the page) or by
 *  a row's label. tests/settings-search.test.mjs checks every key exists. */
export const SYNONYMS: Record<string, string> = {
  "settings-shortcuts": "hotkey hotkeys keybinding keyboard keys",
  "settings-read-aloud": "tts text to speech",
  "settings-speech": "stt transcription recognition asr",
  "settings-cleanup": "llm rewrite polish",
  "settings-engines": "connection credentials api key token address litellm",
  "settings-functions": "engine route fallback which voice translate summary commands",
  "settings-openrouter": "ai provider cloud budget spend",
  "settings-server": "murmur-server home",
  "settings-apps": "api openai integration localhost port key",
  Microphone: "audio input mic device",
  Languages: "language hebrew english",
  Theme: "dark mode light colour color",
  "Start when you sign in to Windows": "startup autostart launch login boot",
  "Dictation sounds": "beep chime",
  "Paste with": "insert clipboard",
  "Keep dictation history": "history",
  "Back up to a file": "backup export save move new pc",
  "Restore from a file": "backup import",
  "Debug log": "logging logs",
  "Murmur key": "access token password",
};

/** Case-insensitive and accent-blind, safe for Hebrew: niqqud is dropped
 *  and final letters match their usual form, so a prefix typed mid-word
 *  still matches. toLowerCase is locale-independent (no Turkish-i issue). */
export function fold(s: string): string {
  return s
    .normalize("NFKD")
    .replace(/\p{M}/gu, "")
    .toLowerCase()
    .replace(/[ךםןףץ]/g, (c) => "כמנפצ"["ךםןףץ".indexOf(c)])
    .replace(/\s+/g, " ")
    .trim();
}

/** Text of a node without the parts filled at run time (elements with an
 *  id: a model name, a host). The DOM has already decoded entities. */
export function staticText(n: Node): string {
  if (n.nodeType === 3) return n.nodeValue ?? "";
  if (n.nodeType !== 1 || (n as Element).id) return "";
  return [...n.childNodes].map(staticText).join("");
}

const textOf = (n: Node | null): string => (n ? staticText(n).replace(/\s+/g, " ").trim() : "");

/** One entry per titled row on every mounted settings page (a title
 *  repeated on one page is indexed once: the jump goes to its first row). */
export function buildIndex(pages: { id: string; root: ParentNode }[]): SearchEntry[] {
  const out: SearchEntry[] = [];
  for (const { id, root } of pages) {
    const pageTitle = textOf(root.querySelector("h2")) || id;
    const seen = new Set<string>();
    for (const row of root.querySelectorAll<HTMLElement>(".fl-row")) {
      const label = textOf(row.querySelector(".fl-row-title"));
      if (!label || seen.has(label)) continue;
      seen.add(label);
      const help = textOf(row.querySelector(".fl-row-desc"));
      const extra = `${SYNONYMS[label] ?? ""} ${SYNONYMS[id] ?? ""}`;
      out.push({
        page: id,
        pageTitle,
        label,
        help,
        row,
        foldedLabel: fold(label),
        hay: fold(`${label} ${help} ${extra} ${pageTitle}`),
      });
    }
  }
  return out;
}

/** Entries matching every word of `query`, best first: the label starts
 *  with the query, then a label word does, then the label has it, then
 *  only the help text, synonyms or page name. Ties keep page order. */
export function search(index: SearchEntry[], query: string): SearchEntry[] {
  const q = fold(query);
  if (!q) return [];
  const words = q.split(" ");
  const rank = (e: SearchEntry): number => {
    if (e.foldedLabel.startsWith(q)) return 0;
    if (words.every((w) => e.foldedLabel.split(" ").some((lw) => lw.startsWith(w)))) return 1;
    if (e.foldedLabel.includes(q)) return 2;
    return 3;
  };
  return index
    .filter((e) => words.every((w) => e.hay.includes(w)))
    .map((e, i) => ({ e, i, r: rank(e) }))
    .sort((a, b) => a.r - b.r || a.i - b.i)
    .map((x) => x.e);
}

/** The highlighted suggestion after an arrow key (-1 = none), wrapping
 *  around; null for any other key (Home / End stay with the text). */
export function moveActive(active: number, count: number, key: string): number | null {
  if (count === 0) return null;
  if (key === "ArrowDown") return (active + 1) % count;
  if (key === "ArrowUp") return active <= 0 ? count - 1 : active - 1;
  return null;
}

// ------------------------------------------------------------ the jump

/** Hidden by its build or state (inside `root`, which itself may be hidden). */
export function hiddenIn(e: HTMLElement, root: HTMLElement): boolean {
  for (let n: HTMLElement | null = e; n && n !== root; n = n.parentElement) if (n.hidden) return true;
  return false;
}

export const HIGHLIGHT_MS = 1500;

export interface Timers {
  wait: (fn: () => void, ms: number) => number;
  clear: (id: number) => void;
  /** Runs `fn` after the next paint. */
  frame: (fn: () => void) => void;
}

const browserTimers = (): Timers => ({
  wait: (fn, ms) => window.setTimeout(fn, ms),
  clear: (id) => window.clearTimeout(id),
  frame: (fn) => requestAnimationFrame(fn),
});

let hit: { row: HTMLElement; timer: number } | null = null;

/** Opens the row's Advanced fold, scrolls it into view and highlights it
 *  for HIGHLIGHT_MS (the CSS keeps it still under reduced motion). A new
 *  jump ends the previous highlight first. */
export function reveal(row: HTMLElement, reducedMotion: boolean, t: Timers = browserTimers()): void {
  if (hit) {
    t.clear(hit.timer);
    hit.row.classList.remove("lw-search-hit");
  }
  const details = row.closest("details");
  if (details) details.open = true;
  const scroll = (): void => row.scrollIntoView({ block: "center", behavior: reducedMotion ? "auto" : "smooth" });
  scroll();
  // Again after the next paint: the page that just opened may still be laying out.
  t.frame(scroll);
  void row.offsetWidth; // restart the animation on a second jump to the same row
  row.classList.add("lw-search-hit");
  const timer = t.wait(() => {
    row.classList.remove("lw-search-hit");
    hit = null;
  }, HIGHLIGHT_MS);
  hit = { row, timer };
}

// ------------------------------------------------------------ the field

/** Puts the search field at the top of `nav`, indexing the settings pages
 *  already mounted (`pageRoot(page)` is a page's container). `open(page)`
 *  shows a settings page; `focusKey(e)` says whether a keydown focuses the
 *  field (lib/app-keys.ts: shouldFocusSearch). */
export function mountSettingsSearch(
  nav: HTMLElement,
  pages: Page[],
  open: (page: string) => void,
  pageRoot: (page: string) => HTMLElement | null,
  focusKey: (e: KeyboardEvent) => boolean,
): void {
  const roots = new Map<string, HTMLElement>();
  for (const p of pages) {
    const r = p.area === "settings" ? pageRoot(p.id) : null;
    if (r) roots.set(p.id, r);
  }
  const index = buildIndex([...roots].map(([id, root]) => ({ id, root })));
  const box = document.createElement("div");
  box.className = "lw-settings-search";
  box.innerHTML =
    `<input id="settings_search" class="fl-input lw-search-input" type="search" placeholder="Search settings" autocomplete="off" spellcheck="false"` +
    ` role="combobox" aria-label="Search settings" aria-autocomplete="list" aria-expanded="false" aria-controls="settings_search_list" />` +
    `<ul id="settings_search_list" class="lw-search-list" role="listbox" aria-label="Matching settings" hidden></ul>` +
    `<div class="lw-search-empty" role="status" hidden>No settings match</div>`;
  nav.prepend(box);
  const input = box.querySelector("input")!;
  const list = box.querySelector("ul")!;
  const empty = box.querySelector<HTMLElement>(".lw-search-empty")!;
  let shown: SearchEntry[] = [];
  let active = -1;

  const parents = new Map(pages.map((p) => [p.id, p.parent]));
  /** Not reachable in this build and state: its nav item, or (a sub-page,
   *  D194) every row or link to it on its parent page, is hidden, or its
   *  parent is (Users & keys without an admin key, D39; an engine not in this build). */
  const pageHidden = (page: string): boolean => {
    const up = parents.get(page);
    if (!up) return !!nav.querySelector(`[data-page="${page}"]`)?.closest("[hidden]");
    const root = roots.get(up);
    const links = root?.querySelectorAll<HTMLElement>(`[data-go="${page}"]`) ?? [];
    return pageHidden(up) || ![...links].some((l) => !hiddenIn(l, root!));
  };

  function setActive(i: number): void {
    active = i;
    list.querySelectorAll("li").forEach((li, j) => li.setAttribute("aria-selected", String(j === i)));
    if (i >= 0) {
      input.setAttribute("aria-activedescendant", `settings_search_${i}`);
      list.children[i]?.scrollIntoView({ block: "nearest" });
    } else input.removeAttribute("aria-activedescendant");
  }

  function render(): void {
    const q = input.value;
    shown = [];
    for (const e of search(index, q)) {
      // Only what this build and state show (a hidden page or row is skipped).
      if (e.row.isConnected && !hiddenIn(e.row, roots.get(e.page)!) && !pageHidden(e.page)) shown.push(e);
      if (shown.length === MAX_SUGGESTIONS) break;
    }
    list.replaceChildren(
      ...shown.map((e, i) => {
        const li = document.createElement("li");
        li.id = `settings_search_${i}`;
        li.className = "lw-search-opt";
        li.setAttribute("role", "option");
        const label = document.createElement("span");
        label.className = "lw-search-label";
        label.textContent = e.label;
        const page = document.createElement("span");
        page.className = "lw-search-page";
        page.textContent = e.pageTitle;
        li.append(label, page);
        li.addEventListener("mousedown", (ev) => ev.preventDefault()); // keep focus in the field
        li.addEventListener("click", () => pick(i));
        return li;
      }),
    );
    const typed = fold(q) !== "";
    list.hidden = shown.length === 0;
    empty.hidden = !typed || shown.length > 0;
    input.setAttribute("aria-expanded", String(shown.length > 0));
    setActive(shown.length ? 0 : -1);
  }

  function clear(): void {
    input.value = "";
    render();
  }

  function pick(i: number): void {
    const e = shown[i];
    if (!e) return;
    clear();
    open(e.page);
    reveal(e.row, matchMedia("(prefers-reduced-motion: reduce)").matches);
  }

  input.addEventListener("input", render);
  input.addEventListener("keydown", (e) => {
    const next = moveActive(active, shown.length, e.key);
    if (next !== null) {
      e.preventDefault();
      setActive(next);
    } else if (e.key === "Enter") {
      e.preventDefault();
      pick(active);
    } else if (e.key === "Escape" && input.value) {
      // Clears the search; with nothing typed Esc closes Settings as usual.
      e.stopPropagation();
      clear();
    }
  });
  input.addEventListener("blur", () => {
    list.hidden = true;
    empty.hidden = true;
    input.setAttribute("aria-expanded", "false");
  });
  input.addEventListener("focus", () => {
    if (input.value) render();
  });
  document.addEventListener("keydown", (e) => {
    if (!focusKey(e)) return;
    e.preventDefault();
    input.focus();
    input.select();
  });
}

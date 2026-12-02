// The search field at the top of the Settings sidebar: type, pick a
// suggestion, and the page opens with that setting scrolled into view and
// briefly highlighted. The index is read from the settings pages' own
// templates (each row's title and help text), so it can't drift from what
// the pages show.

import type { Page } from "./router.js";

export interface SearchEntry {
  page: string;
  /** The page's heading, shown next to the label. */
  pageTitle: string;
  /** The row's title, as the page shows it. */
  label: string;
  help: string;
  /** Folded label, help, synonyms and page title, for matching. */
  hay: string;
  foldedLabel: string;
}

/** Most suggestions shown at once. */
export const MAX_SUGGESTIONS = 8;

/** Not indexed: moving out of Settings. */
const SKIP = new Set(["settings-voice-actions"]);

/** Other words people use, keyed by page id (every row of the page) or by
 *  a row's label. tests/settings-search.test.mjs checks every key exists. */
export const SYNONYMS: Record<string, string> = {
  "settings-shortcuts": "hotkey hotkeys keybinding keyboard keys",
  "settings-read-aloud": "tts text to speech",
  "settings-speech": "stt transcription recognition asr",
  "settings-cleanup": "llm rewrite polish",
  Microphone: "audio input mic device",
  Languages: "language hebrew english",
  Theme: "dark mode light colour color",
  "Start when you sign in to Windows": "startup autostart launch login boot",
  "Dictation sounds": "beep chime",
  "Paste with": "insert clipboard",
  "Keep dictation history": "history",
  "Debug log": "logging logs",
  "Access token": "password key",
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

const decode = (s: string): string =>
  s.replace(/&(amp|lt|gt|quot|#39|nbsp);/g, (_, e: string) => ({ amp: "&", lt: "<", gt: ">", quot: '"', "#39": "'", nbsp: " " })[e] ?? "");

/** Text of a fragment of page markup without the parts filled at run time
 *  (elements with an id: a model name, a host); same rule as staticText. */
function markupText(m: string): string {
  const noDynamic = m.replace(/<(\w+)[^>]*\sid="[^"]*"[^>]*>[\s\S]*?<\/\1>/g, "");
  return decode(noDynamic.replace(/<[^>]*>/g, "")).replace(/\s+/g, " ").trim();
}

/** One entry per titled row on every settings page (a title repeated on one
 *  page is indexed once: the jump goes to its first row). */
export function buildIndex(pages: Page[]): SearchEntry[] {
  const out: SearchEntry[] = [];
  for (const p of pages) {
    if (p.area !== "settings" || SKIP.has(p.id)) continue;
    const pageTitle = markupText(/<h2[^>]*>([\s\S]*?)<\/h2>/.exec(p.template)?.[1] ?? p.id);
    const seen = new Set<string>();
    const parts = p.template.split(/class="fl-row-title"[^>]*>/).slice(1);
    for (const part of parts) {
      const label = markupText(part.slice(0, part.indexOf("</div>")));
      if (!label || seen.has(label)) continue;
      seen.add(label);
      const desc = /^[\s\S]*?<\/div>\s*<div class="fl-row-desc"[^>]*>([\s\S]*?)<\/div>/.exec(part);
      const help = desc ? markupText(desc[1]) : "";
      const extra = `${SYNONYMS[label] ?? ""} ${SYNONYMS[p.id] ?? ""}`;
      out.push({
        page: p.id,
        pageTitle,
        label,
        help,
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

/** Ctrl+F (by the key's place too, so a Hebrew layout's כ matches). */
export function isFindKey(e: { key: string; code: string; ctrlKey: boolean; altKey: boolean; shiftKey: boolean; metaKey: boolean }): boolean {
  return e.ctrlKey && !e.altKey && !e.shiftKey && !e.metaKey && (e.code === "KeyF" || e.key.toLowerCase() === "f");
}

// ------------------------------------------------------------ the jump

/** Text of a row title without its run-time parts (elements with an id). */
export function staticText(n: Node): string {
  if (n.nodeType === 3) return n.nodeValue ?? "";
  if (n.nodeType !== 1 || (n as Element).id) return "";
  return [...n.childNodes].map(staticText).join("");
}

/** The first row on a page root whose title reads `label`. */
export function findRow(root: ParentNode, label: string): HTMLElement | null {
  for (const r of root.querySelectorAll<HTMLElement>(".fl-row")) {
    const t = r.querySelector(".fl-row-title");
    if (t && staticText(t).replace(/\s+/g, " ").trim() === label) return r;
  }
  return null;
}

/** Hidden by its build or state (inside `root`, which itself may be hidden). */
export function hiddenIn(e: HTMLElement, root: HTMLElement): boolean {
  for (let n: HTMLElement | null = e; n && n !== root; n = n.parentElement) if (n.hidden) return true;
  return false;
}

export const HIGHLIGHT_MS = 1500;

/** Opens the row's Advanced fold, scrolls it into view and highlights it
 *  for HIGHLIGHT_MS (the CSS keeps it still under reduced motion). */
export function reveal(row: HTMLElement, reducedMotion: boolean, wait: typeof setTimeout = setTimeout): void {
  const fold = row.closest("details");
  if (fold) fold.open = true;
  row.scrollIntoView({ block: "center", behavior: reducedMotion ? "auto" : "smooth" });
  row.classList.remove("lw-search-hit");
  void row.offsetWidth; // restart the animation on a second jump to the same row
  row.classList.add("lw-search-hit");
  wait(() => row.classList.remove("lw-search-hit"), HIGHLIGHT_MS);
}

// ------------------------------------------------------------ the field

/** Puts the search field at the top of `nav`. `open(page)` shows a
 *  settings page; `pageRoot(page)` is its mounted container. */
export function mountSettingsSearch(
  nav: HTMLElement,
  pages: Page[],
  open: (page: string) => void,
  pageRoot: (page: string) => HTMLElement | null,
  settingsOpen: () => boolean,
): void {
  const index = buildIndex(pages);
  const box = document.createElement("div");
  box.className = "lw-search";
  box.innerHTML =
    `<input id="settings_search" class="fl-input lw-search-input" type="search" placeholder="Search settings" autocomplete="off" spellcheck="false"` +
    ` role="combobox" aria-label="Search settings" aria-autocomplete="list" aria-expanded="false" aria-controls="settings_search_list" />` +
    `<ul id="settings_search_list" class="lw-search-list" role="listbox" aria-label="Matching settings" hidden></ul>` +
    `<div class="lw-search-empty" role="status" hidden>No settings match</div>`;
  nav.prepend(box);
  const input = box.querySelector("input")!;
  const list = box.querySelector("ul")!;
  const empty = box.querySelector<HTMLElement>(".lw-search-empty")!;
  let shown: { e: SearchEntry; row: HTMLElement }[] = [];
  let active = -1;

  const navHidden = (page: string): boolean =>
    !!nav.querySelector(`[data-page="${page}"]`)?.closest("[hidden]");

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
      const root = pageRoot(e.page);
      const row = root && findRow(root, e.label);
      // Only what this build and state show (a hidden page or row is skipped).
      if (row && root && !hiddenIn(row, root) && !navHidden(e.page)) shown.push({ e, row });
      if (shown.length === MAX_SUGGESTIONS) break;
    }
    list.replaceChildren(
      ...shown.map(({ e }, i) => {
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
    const hit = shown[i];
    if (!hit) return;
    clear();
    open(hit.e.page);
    reveal(hit.row, matchMedia("(prefers-reduced-motion: reduce)").matches);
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
    if (!isFindKey(e) || !settingsOpen()) return;
    e.preventDefault();
    input.focus();
    input.select();
  });
}

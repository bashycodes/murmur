// What's new (W27): page references in release notes ("Settings → Engines",
// "Settings › Shortcuts") become links that open the page.

import { MAIN_NAV, SETTINGS_NAV } from "../nav.js";

/** Page names a note may point at, by the label the app shows. */
export const PAGE_BY_LABEL: Record<string, string> = Object.fromEntries([
  ...[...MAIN_NAV, ...SETTINGS_NAV.flatMap(([, items]) => items)]
    .filter((n) => n.page)
    .map((n) => [n.label, n.page as string]),
  // Sub-pages (D194), reached from Engines or Functions.
  ["Speech to text", "settings-speech"],
  ["AI cleanup", "settings-cleanup"],
  ["Murmur server", "settings-server"],
  ["Users & keys", "settings-keys"],
  ["OpenRouter", "settings-openrouter"],
]);

const labels = Object.keys(PAGE_BY_LABEL)
  .sort((a, b) => b.length - a.length)
  .map((l) => l.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
/** "Settings → X", optionally "→ Y" more; the last known page wins. */
const REF = new RegExp(`Settings(?: (?:→|›) (?:${labels.join("|")}))+`, "g");

/** `text` cut into plain strings and [shown text, page id] links. */
export function pageLinks(text: string): (string | [string, string])[] {
  const out: (string | [string, string])[] = [];
  let at = 0;
  for (const m of text.matchAll(REF)) {
    const last = m[0].split(/ (?:→|›) /).pop() ?? "";
    if (m.index > at) out.push(text.slice(at, m.index));
    out.push([m[0], PAGE_BY_LABEL[last]]);
    at = m.index + m[0].length;
  }
  if (at < text.length) out.push(text.slice(at));
  return out;
}

/** The dialog's title: the newest notes' version only when it is the
 *  installed one (a release with no Windows entries has no section, so
 *  the newest notes can be older than the app). */
export function whatsNewTitle(newest: string | undefined, installed: string | undefined): string {
  const base = (installed ?? "").split("+")[0];
  return newest && newest === base ? `What's new in Murmur ${newest}` : "What's new";
}

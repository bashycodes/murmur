// Settings search: the index read from the settings pages' templates,
// matching, arrow-key movement, Ctrl+F and the jump-and-highlight. Runs on
// the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import {
  buildIndex, findRow, fold, hiddenIn, HIGHLIGHT_MS, isFindKey, MAX_SUGGESTIONS, moveActive, reveal, search, SYNONYMS,
} from "../dist/lib/settings-search.js";

const dir = new URL("../dist/pages/settings/", import.meta.url);
const PAGES = [];
for (const f of readdirSync(dir)) {
  for (const v of Object.values(await import(new URL(f, dir)))) if (v?.template && v.area === "settings") PAGES.push(v);
}
const INDEX = buildIndex(PAGES);

// A small element tree from a template, enough for findRow and hiddenIn
// (class selectors, ids, the hidden attribute, text): the same markup the
// app mounts, parsed independently of the index builder.
const VOID = new Set(["input", "br", "img", "hr", "meta", "link", "source", "wbr"]);
function parse(markup) {
  const make = (tag, attrs, parent) => {
    const cls = /\bclass="([^"]*)"/.exec(attrs)?.[1].split(/\s+/) ?? [];
    const n = {
      nodeType: 1, tag, id: /\sid="([^"]*)"/.exec(attrs)?.[1] ?? "", hidden: /\shidden\b/.test(attrs),
      cls, childNodes: [], parentElement: parent,
      querySelectorAll(sel) {
        const want = sel.slice(1);
        const out = [];
        const walk = (x) => x.childNodes.forEach((c) => c.nodeType === 1 && (c.cls.includes(want) && out.push(c), walk(c)));
        walk(this);
        return out;
      },
      querySelector(sel) {
        return this.querySelectorAll(sel)[0] ?? null;
      },
    };
    return n;
  };
  const root = make("root", "", null);
  let cur = root;
  for (const [tok] of markup.matchAll(/<[^>]+>|[^<]+/g)) {
    if (tok.startsWith("</")) {
      for (let n = cur; n !== root; n = n.parentElement) if (n.tag === tok.slice(2, -1).trim()) { cur = n.parentElement; break; }
    } else if (tok.startsWith("<!")) continue;
    else if (tok.startsWith("<")) {
      const m = /^<(\w+)([\s\S]*?)\/?>$/.exec(tok);
      const n = make(m[1].toLowerCase(), m[2], cur);
      cur.childNodes.push(n);
      if (!VOID.has(n.tag) && !tok.endsWith("/>")) cur = n;
    } else cur.childNodes.push({ nodeType: 3, nodeValue: tok, childNodes: [] });
  }
  return root;
}

test("every indexed entry resolves to a row on its page", () => {
  assert.ok(INDEX.length > 50, `only ${INDEX.length} entries`);
  for (const e of INDEX) {
    const page = PAGES.find((p) => p.id === e.page);
    assert.ok(findRow(parse(page.template), e.label), `${e.page}: ${e.label}`);
  }
});

test("pages are named by their heading; voice actions are not indexed", () => {
  assert.equal(INDEX.find((e) => e.label === "Microphone").pageTitle, "Dictation");
  assert.ok(!INDEX.some((e) => e.page === "settings-voice-actions"));
  assert.ok(!INDEX.some((e) => e.label === ""));
});

test("every synonym key is a settings page or an indexed label", () => {
  for (const k of Object.keys(SYNONYMS)) {
    assert.ok(PAGES.some((p) => p.id === k) || INDEX.some((e) => e.label === k), k);
  }
});

const labels = (q) => search(INDEX, q).map((e) => `${e.label} · ${e.pageTitle}`);

test("matches labels case-insensitively, label hits first", () => {
  assert.equal(labels("MICRO")[0], "Microphone · Dictation");
  assert.equal(labels("push to")[0], "Push to talk · Shortcuts");
  assert.equal(labels("theme")[0], "Theme · Appearance and app");
});

test("matches help text and synonyms", () => {
  assert.ok(labels("ctrl+v").includes("Paste with · Dictation"));
  assert.equal(search(INDEX, "hotkey")[0].page, "settings-shortcuts");
  assert.equal(labels("audio input")[0], "Microphone · Dictation");
  assert.ok(labels("dark mode").includes("Theme · Appearance and app"));
});

test("no match and an empty query give nothing", () => {
  assert.deepEqual(search(INDEX, "qwertyzz"), []);
  assert.deepEqual(search(INDEX, "   "), []);
  assert.equal(MAX_SUGGESTIONS, 8);
});

test("Hebrew-safe folding: niqqud and final letters", () => {
  assert.equal(fold("שָׁלוֹם"), fold("שלומ"));
  const idx = buildIndex([
    { id: "x", area: "settings", template: `<h2>הגדרות</h2><div class="fl-row"><div class="fl-row-text"><div class="fl-row-title">מצב כהה</div></div></div>` },
  ]);
  assert.equal(search(idx, "מצב")[0].label, "מצב כהה");
  assert.equal(search(idx, "הגדרות").length, 1);
  assert.equal(fold("İSTANBUL I"), fold("i̇stanbul i"));
});

test("arrow keys move through the suggestions and wrap", () => {
  assert.equal(moveActive(-1, 3, "ArrowDown"), 0);
  assert.equal(moveActive(0, 3, "ArrowDown"), 1);
  assert.equal(moveActive(2, 3, "ArrowDown"), 0);
  assert.equal(moveActive(0, 3, "ArrowUp"), 2);
  assert.equal(moveActive(-1, 3, "ArrowUp"), 2);
  assert.equal(moveActive(1, 3, "a"), null);
  assert.equal(moveActive(-1, 0, "ArrowDown"), null);
});

test("Ctrl+F, also by key place on a Hebrew layout", () => {
  const k = { key: "f", code: "KeyF", ctrlKey: true, altKey: false, shiftKey: false, metaKey: false };
  assert.ok(isFindKey(k));
  assert.ok(isFindKey({ ...k, key: "כ" }));
  assert.ok(!isFindKey({ ...k, ctrlKey: false }));
  assert.ok(!isFindKey({ ...k, shiftKey: true }));
});

test("a row in a hidden part of its page counts as hidden", () => {
  const root = parse(`<div hidden><div class="fl-row"><div class="fl-row-title">A</div></div></div><div class="fl-row"><div class="fl-row-title">B</div></div>`);
  assert.ok(hiddenIn(findRow(root, "A"), root));
  assert.ok(!hiddenIn(findRow(root, "B"), root));
});

test("the jump opens the fold, scrolls the row into view and highlights it briefly", () => {
  const fold = { open: false };
  const classes = new Set();
  const scrolls = [];
  const row = {
    closest: (s) => (s === "details" ? fold : null),
    scrollIntoView: (o) => scrolls.push(o),
    classList: { add: (c) => classes.add(c), remove: (c) => classes.delete(c) },
    offsetWidth: 0,
  };
  let later;
  reveal(row, false, (fn, ms) => (later = [fn, ms]));
  assert.equal(fold.open, true);
  assert.deepEqual(scrolls, [{ block: "center", behavior: "smooth" }]);
  assert.ok(classes.has("lw-search-hit"));
  assert.equal(later[1], HIGHLIGHT_MS);
  later[0]();
  assert.ok(!classes.has("lw-search-hit"));

  reveal(row, true, () => {});
  assert.equal(scrolls[1].behavior, "auto");
});

// Settings search: the index read from the settings pages' templates,
// matching, arrow-key movement, Ctrl+F and the jump-and-highlight. Runs on
// the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  buildIndex, fold, hiddenIn, HIGHLIGHT_MS, MAX_SUGGESTIONS, moveActive, reveal, search, staticText, SYNONYMS,
} from "../dist/lib/settings-search.js";

// A small element tree from a template, standing in for the mounted page
// (class and tag selectors, ids, the hidden attribute, text with entities
// decoded as the browser does). buildIndex reads it as it reads the DOM.
const ENTITY = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", nbsp: "\u00a0" };
const decode = (s) =>
  s.replace(/&(#x[0-9a-f]+|#\d+|\w+);/gi, (m, e) =>
    e[0] === "#" ? String.fromCodePoint(e[1] === "x" || e[1] === "X" ? parseInt(e.slice(2), 16) : +e.slice(1)) : ENTITY[e] ?? m);
const VOID = new Set(["input", "br", "img", "hr", "meta", "link", "source", "wbr"]);
function parse(markup) {
  const make = (tag, attrs, parent) => {
    const cls = /\bclass="([^"]*)"/.exec(attrs)?.[1].split(/\s+/) ?? [];
    const n = {
      nodeType: 1, tag, id: /\sid="([^"]*)"/.exec(attrs)?.[1] ?? "", hidden: /\shidden\b/.test(attrs),
      cls, childNodes: [], parentElement: parent,
      querySelectorAll(sel) {
        const is = sel.startsWith(".") ? (c) => c.cls.includes(sel.slice(1)) : (c) => c.tag === sel;
        const out = [];
        const walk = (x) => x.childNodes.forEach((c) => c.nodeType === 1 && (is(c) && out.push(c), walk(c)));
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
    } else cur.childNodes.push({ nodeType: 3, nodeValue: decode(tok), childNodes: [] });
  }
  return root;
}

const dir = new URL("../dist/pages/settings/", import.meta.url);
const PAGES = [];
const TREES = new Map();
for (const f of readdirSync(fileURLToPath(dir))) {
  for (const v of Object.values(await import(new URL(f, dir).href))) {
    if (v?.template && v.area === "settings") {
      PAGES.push(v);
      TREES.set(v.id, parse(v.template));
    }
  }
}
const INDEX = buildIndex([...TREES].map(([id, root]) => ({ id, root })));
const within = (n, root) => {
  for (; n; n = n.parentElement) if (n === root) return true;
  return false;
};

test("every indexed entry resolves to a row on its page", () => {
  assert.ok(INDEX.length > 50, `only ${INDEX.length} entries`);
  for (const e of INDEX) {
    assert.ok(within(e.row, TREES.get(e.page)), `${e.page}: ${e.label}`);
    assert.equal(staticText(e.row.querySelector(".fl-row-title")).replace(/\s+/g, " ").trim(), e.label);
  }
});

test("pages are named by their heading; untitled rows are skipped", () => {
  assert.equal(INDEX.find((e) => e.label === "Microphone").pageTitle, "Dictation");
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
  const root = parse(`<h2>הגדרות</h2><div class="fl-row"><div class="fl-row-text"><div class="fl-row-title">מצב כהה</div></div></div>`);
  const idx = buildIndex([{ id: "x", root }]);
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

test("entities in a title read as the browser shows them", () => {
  const root = parse(`<h2>A &amp; B</h2><div class="fl-row"><div class="fl-row-title">Users &amp; keys <span id="x">dyn</span></div></div>`);
  const [e] = buildIndex([{ id: "y", root }]);
  assert.equal(e.label, "Users & keys");
  assert.equal(e.pageTitle, "A & B");
});

test("a row in a hidden part of its page counts as hidden", () => {
  const root = parse(`<div hidden><div class="fl-row"><div class="fl-row-title">A</div></div></div><div class="fl-row"><div class="fl-row-title">B</div></div>`);
  const [a, b] = buildIndex([{ id: "z", root }]);
  assert.ok(hiddenIn(a.row, root));
  assert.ok(!hiddenIn(b.row, root));
});

function fakeRow(details = null) {
  const classes = new Set();
  const scrolls = [];
  return {
    classes,
    scrolls,
    closest: (sel) => (sel === "details" ? details : null),
    scrollIntoView: (o) => scrolls.push(o),
    classList: { add: (c) => classes.add(c), remove: (c) => classes.delete(c) },
    offsetWidth: 0,
  };
}
function fakeTimers() {
  const t = { waits: [], cleared: [], frames: [], next: 1 };
  t.wait = (fn, ms) => (t.waits.push({ fn, ms, id: t.next }), t.next++);
  t.clear = (id) => t.cleared.push(id);
  t.frame = (fn) => t.frames.push(fn);
  return t;
}

test("the jump opens the fold, scrolls the row into view (again after a frame) and highlights it briefly", () => {
  const details = { open: false };
  const row = fakeRow(details);
  const t = fakeTimers();
  reveal(row, false, t);
  assert.equal(details.open, true);
  assert.deepEqual(row.scrolls, [{ block: "center", behavior: "smooth" }]);
  t.frames[0]();
  assert.equal(row.scrolls.length, 2);
  assert.ok(row.classes.has("lw-search-hit"));
  assert.equal(t.waits[0].ms, HIGHLIGHT_MS);
  t.waits[0].fn();
  assert.ok(!row.classes.has("lw-search-hit"));

  const still = fakeRow();
  reveal(still, true, t);
  assert.equal(still.scrolls[0].behavior, "auto");
});

test("a new jump clears the previous highlight and its timer", () => {
  const t = fakeTimers();
  const first = fakeRow();
  const second = fakeRow();
  reveal(first, false, t);
  const firstTimer = t.waits.at(-1).id;
  reveal(second, false, t);
  assert.ok(t.cleared.includes(firstTimer));
  assert.ok(!first.classes.has("lw-search-hit"));
  assert.ok(second.classes.has("lw-search-hit"));
  t.waits.at(-1).fn();
});

test("the search box's class is its own: no other page's styles reach it", () => {
  // A shared class once pulled in the History search's flex row and squeezed
  // the field and its suggestions into two narrow columns.
  const SRC = fileURLToPath(new URL("../src/", import.meta.url));
  const cls = /box\.className = "([^"]+)"/.exec(readFileSync(join(SRC, "lib/settings-search.ts"), "utf8"))[1];
  const used = new RegExp(`class="[^"]*(?<![\\w-])${cls}(?![\\w-])`);
  const others = readdirSync(SRC, { recursive: true })
    .filter((f) => f.endsWith(".ts") && !f.endsWith("settings-search.ts"))
    .filter((f) => used.test(readFileSync(join(SRC, f), "utf8")));
  assert.deepEqual(others, []);
});

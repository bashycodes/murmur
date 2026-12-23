// The Notetaker ships as Beta (D136): the Meetings page is in the sidebar
// with a Beta badge, the page heading carries one too, and call detection
// starts at "Do nothing". Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { MAIN_NAV } from "../dist/nav.js";
import { findText, languageRows, meetingsPage } from "../dist/pages/meetings.js";
import { NOTETAKER_ENABLED } from "../dist/pages/notetaker.js";

test("Meetings is in the sidebar, marked Beta", () => {
  assert.equal(NOTETAKER_ENABLED, true);
  const item = MAIN_NAV.find((n) => n.page === "meetings");
  assert.ok(item, "no Meetings entry");
  assert.equal(item.beta, true);
  assert.ok(!item.later);
});

test("the Meetings page heading shows a Beta badge", () => {
  assert.match(meetingsPage.template, /fl-badge[^"]*">Beta</);
});

test("call detection starts at Do nothing", () => {
  const select = meetingsPage.template.match(/<select id="mt_detect"[\s\S]*?<\/select>/)[0];
  const first = select.match(/<option value="(\w+)"[^>]*>([^<]+)</);
  assert.deepEqual([first[1], first[2]], ["off", "Do nothing"]);
});

test("the language menu: Automatic, Hebrew, English, own languages, Mixed (D215)", () => {
  const labels = (own, picked) => languageRows(own, picked).map((r) => r[1]);
  assert.deepEqual(labels([], "auto"), ["Automatic", "Hebrew", "English", "Mixed"]);
  assert.deepEqual(labels(["en", "fr-FR", "he"], "mixed"), ["Automatic", "Hebrew", "English", "French", "Mixed"]);
  // None stored: a first row that is not a language, so Automatic is a pick.
  assert.deepEqual(languageRows([], "").slice(0, 2), [["", "Language"], ["auto", "Automatic"]]);
  // A pick made with other dictation languages still shows.
  assert.deepEqual(languageRows([], "ru")[3], ["ru", "Russian"]);
});

test("search marks: any case, Hebrew vowel marks, special characters", () => {
  const found = (text, query) => findText(text, query).map(([a, b]) => text.slice(a, b));
  assert.deepEqual(findText("Plan the plan", " PLAN "), [[0, 4], [9, 13]]);
  // With marks in the text, in the query, or in both; a match takes its marks.
  assert.deepEqual(found("שָׁלוֹם, פְּגִישָׁה מָחָר.", "מחר"), ["מָחָר"]);
  assert.deepEqual(found("ניפגש מחר", "מָחָר"), ["מחר"]);
  assert.deepEqual(found("שָׁלוֹם", "שלו"), ["שָׁלוֹ"]);
  // Characters HTML or a pattern would read as something else.
  for (const q of ["<b>", "& (a", "(a+b)*", "[x]", "\\d"]) {
    assert.deepEqual(found("<b>1</b> & (a+b)* [x] \\d", q), [q]);
  }
  assert.deepEqual(findText("a.b", "a+b"), []);
  assert.deepEqual(findText("some text", ".*"), []);
  assert.deepEqual(findText("aaaa", "aa"), [[0, 2], [2, 4]]);
  // Characters of two code units, before the match and in it.
  assert.deepEqual(found("🎉 İstanbul İ", "i"), ["İ", "İ"]);
  assert.deepEqual(found("🎉🎉 done", "🎉 d"), ["🎉 d"]);
  for (const q of ["", "  ", "\u05b8"]) assert.deepEqual(findText("a text", q), []);
});

test("the search box is named for screen readers", () => {
  assert.match(meetingsPage.template, /<input id="mt_query"[^>]*type="search"[^>]*aria-label="Search your meetings"/);
  assert.match(meetingsPage.template, /id="mt_found"[^>]*role="status"/);
});

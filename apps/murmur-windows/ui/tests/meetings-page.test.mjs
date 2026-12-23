// The Notetaker ships as Beta (D136): the Meetings page is in the sidebar
// with a Beta badge, the page heading carries one too, and call detection
// starts at "Do nothing". Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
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

// The cases MeetingStore::list runs too (src/meetings/store.rs).
const CASES = JSON.parse(readFileSync(new URL("../../tests/fixtures/meeting-search.json", import.meta.url), "utf8"));

test("the search marks what the list finds", () => {
  assert.ok(CASES.length > 20);
  for (const { name, text, query, found } of CASES) {
    assert.deepEqual(findText(text, query).map(([a, b]) => text.slice(a, b)), found, name);
  }
  assert.deepEqual(findText("Plan the plan", "plan"), [[0, 4], [9, 13]]);
  for (const q of ["", "  ", "\u05b8"]) assert.deepEqual(findText("a text", q), []);
});

test("the search box is named for screen readers", () => {
  assert.match(meetingsPage.template, /<input id="mt_query"[^>]*type="search"[^>]*aria-label="Search your meetings"/);
  assert.match(meetingsPage.template, /id="mt_found"[^>]*role="status"/);
});

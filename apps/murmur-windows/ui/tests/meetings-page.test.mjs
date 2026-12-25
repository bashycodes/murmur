// The Notetaker ships as Beta (D136): the Meetings page is in the sidebar
// with a Beta badge, the page heading carries one too, and call detection
// starts at "Do nothing". Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { MAIN_NAV } from "../dist/nav.js";
import { direction, findText, languageRows, meetingsPage, questionCopyText, summaryByText, who } from "../dist/pages/meetings.js";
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

test("a turn says who spoke (Turn::who, D223)", () => {
  assert.deepEqual([{ speaker: "me" }, { speaker: "others" }, { speaker: "others", voice: 2 }].map(who), ["Me", "Others", "Speaker 2"]);
});

test("a named speaker reads as the name, everyone else as before (D226)", () => {
  const names = { 2: "דנה לוי" };
  const turns = [{ speaker: "me" }, { speaker: "others" }, { speaker: "others", voice: 1 }, { speaker: "others", voice: 2 }];
  assert.deepEqual(turns.map((t) => who(t, names)), ["Me", "Others", "Speaker 1", "דנה לוי"]);
});

// That it is asked: tools/settings_mock/check_meeting_speakers.py.
test("the question before transcribing again says that the names go (D226)", () => {
  const dlg = meetingsPage.template.match(/<dialog id="mt_again_dlg"[\s\S]*?<\/dialog>/)[0];
  assert.match(dlg, /without the names you gave/);
});

test("the name box holds what the app keeps", () => {
  const read = (p) => readFileSync(new URL(p, import.meta.url), "utf8");
  const kept = read("../../src/meetings/transcript.rs").match(/NAME_MAX: usize = (\d+)/)[1];
  assert.match(read("../src/pages/meetings.ts"), new RegExp(`box\\.maxLength = ${kept};`));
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

test("the summary says what of the user's it was written without (D216, D221)", () => {
  const by = (summary, context) => summaryByText("the Murmur server", summary, context);
  const plain = "by the Murmur server";
  assert.equal(by({}, undefined), plain);
  assert.equal(by({ context: "Dana was there" }, "Dana was there"), plain);
  // Edited, added or emptied since.
  for (const [used, now] of [["Dana", "Omer"], [undefined, "Omer"], ["Dana", undefined]]) {
    assert.equal(by({ context: used }, now), `${plain}, before the context changed`);
  }
  // An older server.
  assert.equal(by({ prompt_ignored: true }, undefined), `${plain}, with its own prompt. Update it to use yours.`);
  assert.equal(by({ context_ignored: true }, "Dana"), `${plain}, without your context. Update it to use yours.`);
  assert.equal(by({ prompt_ignored: true, context_ignored: true }, "Dana"), `${plain}, with its own prompt and without your context. Update it to use yours.`);
  assert.equal(by({ context_ignored: true }, undefined), plain, "emptied since: nothing missed");
});

test("the Context box is named, with one short line of copy and the core's limit", () => {
  assert.match(meetingsPage.template, /<label for="mt_context"[^>]*>Context<\/label>/);
  const box = meetingsPage.template.match(/<textarea id="mt_context"[^>]*>/)[0];
  const hint = box.match(/placeholder="([^"]*)"/)[1];
  assert.ok(hint.length <= 60, hint);
  // UTF-16 units, never fewer than the core's characters: no text is refused.
  const core = readFileSync(new URL("../../../../crates/murmur-core/src/summary.rs", import.meta.url), "utf8");
  const limit = core.match(/MAX_CONTEXT_CHARS: usize = ([\d_]+)/)[1].replace("_", "");
  assert.equal(box.match(/maxlength="(\d+)"/)[1], limit);
});

// Asking, cancelling and failing: tools/settings_mock/check_meeting_ask.py.
test("the question box is named, cuts no text off, and each answer is announced (D229)", () => {
  const box = meetingsPage.template.match(/<textarea id="mt_question"[^>]*>/)[0];
  assert.match(box, /aria-label="Ask about this meeting"/);
  assert.match(box, /dir="auto"/);
  assert.doesNotMatch(box, /maxlength/);
  assert.match(meetingsPage.template, /id="mt_ask_said" role="status"/);
});

test("an answer runs the way of its question's language (D229)", () => {
  assert.equal(direction("Who books the hall?"), "ltr");
  assert.equal(direction("מי מזמין את האולם?"), "rtl");
  assert.equal(direction("Dana אמרה מתי היא מגיעה?"), "rtl");
  assert.equal(direction("What does שלום mean here?"), "ltr");
  assert.equal(direction("?"), "ltr");
});

test("copying an answer takes its question along (D229)", () => {
  assert.equal(questionCopyText({ question: "Who books the hall?", answer: "Omer." }), "Who books the hall?\n\nOmer.");
});

test("the search box is named for screen readers", () => {
  assert.match(meetingsPage.template, /<input id="mt_query"[^>]*type="search"[^>]*aria-label="Search your meetings"/);
  assert.match(meetingsPage.template, /id="mt_found"[^>]*role="status"/);
});

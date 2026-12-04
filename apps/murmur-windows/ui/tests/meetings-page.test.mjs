// The Notetaker ships as Beta (D136): the Meetings page is in the sidebar
// with a Beta badge, the page carries a Beta banner, and call detection
// starts at "Do nothing". Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { MAIN_NAV } from "../dist/nav.js";
import { meetingsPage } from "../dist/pages/meetings.js";
import { NOTETAKER_ENABLED } from "../dist/pages/notetaker.js";

test("Meetings is in the sidebar, marked Beta", () => {
  assert.equal(NOTETAKER_ENABLED, true);
  const item = MAIN_NAV.find((n) => n.page === "meetings");
  assert.ok(item, "no Meetings entry");
  assert.equal(item.beta, true);
  assert.ok(!item.later);
});

test("the Meetings page shows a Beta badge and banner", () => {
  assert.match(meetingsPage.template, /fl-badge[^"]*">Beta</);
  assert.match(meetingsPage.template, /id="mt_beta"/);
});

test("call detection starts at Do nothing", () => {
  const select = meetingsPage.template.match(/<select id="mt_detect"[\s\S]*?<\/select>/)[0];
  const first = select.match(/<option value="(\w+)"[^>]*>([^<]+)</);
  assert.deepEqual([first[1], first[2]], ["off", "Do nothing"]);
});

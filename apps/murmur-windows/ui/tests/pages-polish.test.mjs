// W22 / W25 / W27: Notes out of Beta with one New note button, the
// meeting route line in words, and page references in What's new as links.
// Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { MAIN_NAV } from "../dist/nav.js";
import { scratchpadPage } from "../dist/pages/scratchpad.js";
import { routesText } from "../dist/pages/meetings.js";
import { pageLinks, whatsNewTitle } from "../dist/lib/page-links.js";
import { displayName } from "../dist/pages/style.js";

test("Notes is not Beta and has one New note button", () => {
  assert.ok(!MAIN_NAV.find((n) => n.page === "scratchpad").beta);
  assert.doesNotMatch(scratchpadPage.template, />Beta</);
  assert.doesNotMatch(scratchpadPage.template, /fl-banner/);
  assert.equal(scratchpadPage.template.match(/New note/g).length, 1);
});

test("the meeting route line says where its parts were transcribed", () => {
  assert.equal(routesText({ remote: 7, local: 1 }), "7 parts on the Murmur server, 1 on this PC");
  assert.equal(routesText({ local: 1, remote: 1, none: 3 }), "1 part on this PC, 1 on the Murmur server");
  assert.equal(routesText({ local: 12 }), "Transcribed on this PC");
  assert.equal(routesText({}), "");
});

test("What's new links page references to their page", () => {
  assert.deepEqual(pageLinks("Set up each engine under Settings → Engines."), [
    "Set up each engine under ",
    ["Settings → Engines", "settings-engines"],
    ".",
  ]);
  assert.deepEqual(pageLinks("Settings › Functions › Read aloud and Settings → Nowhere"), [
    ["Settings › Functions › Read aloud", "settings-read-aloud"],
    " and Settings → Nowhere",
  ]);
  assert.deepEqual(pageLinks("No links here"), ["No links here"]);
});

test("What's new names a version only when it is the installed one", () => {
  assert.equal(whatsNewTitle("2.1.1", "2.1.1"), "What's new in Murmur 2.1.1");
  assert.equal(whatsNewTitle("2.1.1", "2.1.1+abc1234"), "What's new in Murmur 2.1.1");
  assert.equal(whatsNewTitle("2.1.0", "2.1.1"), "What's new");
  assert.equal(whatsNewTitle("2.1.1", undefined), "What's new");
});

test("an app without a known name is shown capitalised, a web host as typed", () => {
  assert.equal(displayName("mychat"), "Mychat");
  assert.equal(displayName("mail.example.com"), "mail.example.com");
});

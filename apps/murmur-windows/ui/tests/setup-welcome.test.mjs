// Setup's first screen (D243): two equal choices, and one without the
// organization feature. tools/settings_mock/check_first_screen.py has the
// clicks, the keys and the sizes.
import { test } from "node:test";
import assert from "node:assert/strict";
import { TEMPLATE } from "../dist/onboarding/templates.js";

const welcome = TEMPLATE.match(/data-ob-step="welcome">[\s\S]*?<\/section>/)[0];
const buttons = [...welcome.matchAll(/<button ([^>]*)>([\s\S]*?)<\/button>/g)].map(([, attrs, body]) => ({
  act: attrs.match(/data-ob="(\w+)"/)[1],
  cls: attrs.match(/class="([^"]*)"/)[1],
  hidden: /\bhidden\b/.test(attrs),
  title: body.match(/card-title">([^<]*)/)?.[1] ?? body,
}));

test("this PC and the organization are two choices of the same look, then Set up later", () => {
  assert.deepEqual(buttons.map((b) => [b.act, b.title]), [
    ["next", "Use this PC only"],
    ["org", "Set up with my organization"],
    ["skip", "Set up later"],
  ]);
  assert.equal(buttons[0].cls, buttons[1].cls);
});

test("the organization stays hidden until the build is known to have it", () => {
  assert.deepEqual(buttons.filter((b) => !b.hidden).map((b) => b.act), ["next", "skip"]);
});

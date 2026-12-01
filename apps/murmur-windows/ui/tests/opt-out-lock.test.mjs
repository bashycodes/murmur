// An opted-out feature's page is locked (the cloud switches use it). Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { applyOptOut, optOutMarkup, wireOptOut } from "../dist/lib/opt-out-lock.js";

/** The pieces optOutMarkup("cs", …) names plus the feature's switch, as plain objects. */
function fakePage() {
  const clicks = [];
  const focused = [];
  const els = {
    cs_off: { hidden: true },
    cs_region: { disabled: false },
    cs_turn_on: { addEventListener: (type, fn) => clicks.push([type, fn]) },
    cs_enabled: { focus: () => focused.push("cs_enabled") },
  };
  return {
    els,
    focused,
    find: (id) => els[id],
    click: () => clicks.filter(([t]) => t === "click").forEach(([, fn]) => fn()),
  };
}

test("the markup: a banner hidden until locked, a named fieldset around the controls", () => {
  const m = optOutMarkup("cs", "Cloud speech", "Your settings are kept.");
  assert.match(m.banner, /id="cs_off"[^>]*hidden/);
  assert.match(m.banner, /<button type="button"[^>]*id="cs_turn_on">Turn on Cloud speech<\/button>/);
  assert.match(m.open, /^<fieldset [^>]*id="cs_region" aria-label="Cloud speech settings">$/);
  assert.equal(m.close, "</fieldset>");
});

test("only the text is in the status region, the button is outside it", () => {
  const m = optOutMarkup("cs", "Cloud speech", "Your settings are kept.");
  const status = m.banner.match(/<p [^>]*role="status"[^>]*>(.*?)<\/p>/);
  assert.ok(status, m.banner);
  assert.equal(status[1], "<strong>Cloud speech is off.</strong> Your settings are kept.");
  assert.doesNotMatch(status[1], /button/);
  assert.match(m.banner, /<\/p><button/);
});

test("off: the controls are disabled and the banner shows; on: unlocked, banner gone", () => {
  const view = { banner: { hidden: true }, region: { disabled: false } };
  applyOptOut(view, false);
  assert.deepEqual(view, { banner: { hidden: false }, region: { disabled: true } });
  applyOptOut(view, true);
  assert.deepEqual(view, { banner: { hidden: true }, region: { disabled: false } });
});

test("the banner's button turns the feature on, unlocks at once and focuses the switch", () => {
  const page = fakePage();
  let on = false;
  const apply = wireOptOut("cs", page.find, {
    turnOn: () => {
      on = true;
      apply(on); // the page re-renders from the saved state
    },
    switchId: "cs_enabled",
  });
  apply(on);
  assert.equal(page.els.cs_region.disabled, true, "locked while opted out");
  assert.equal(page.els.cs_off.hidden, false);
  page.click();
  assert.equal(on, true, "turned on through the feature's own path");
  assert.equal(page.els.cs_region.disabled, false, "unlocked without a reload");
  assert.equal(page.els.cs_off.hidden, true);
  assert.deepEqual(page.focused, ["cs_enabled"], "focus lands on the switch, not on a hidden button");
  apply(false);
  assert.equal(page.els.cs_region.disabled, true, "opting out again locks it again");
});

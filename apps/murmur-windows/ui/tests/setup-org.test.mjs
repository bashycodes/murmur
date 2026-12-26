// "Set up with my organization" (D222): what the page shows for each state
// of the three steps. Runs on the built dist: `npm test`. The clicks are
// counted in tools/settings_mock/check_org_setup.py.
import { test } from "node:test";
import assert from "node:assert/strict";
import { asFailure, failureLine, isError, leftLine, orgView } from "../dist/lib/setup-org.js";

const at = (step, more = {}) => ({ step, running: false, failed: null, model: true, onboarded: false, ...more });
const failed = (step, code, more = {}) => at(step, { failed: { code, text: "x" }, ...more });

test("nothing is listed before the first click", () => {
  assert.deepEqual(orgView(at(0)), { next: "Connect", back: "Back", backOff: false, anyway: false, fingerprint: false, marks: [null, null, null] });
});

test("a failed step keeps the ones before it done and offers a retry", () => {
  assert.deepEqual(orgView(failed(1, "throttled")).marks, ["Done", "Not done", ""]);
  assert.deepEqual(orgView(failed(2, "")).marks, ["Done", "Done", "Not done"]);
  for (const step of [0, 1, 2]) assert.equal(orgView(failed(step, "")).next, "Try again");
});

test("a question names what the click does", () => {
  assert.equal(orgView(failed(2, "folder")).next, "Open folder");
  assert.equal(orgView(failed(1, "no_setup")).next, "Continue");
  assert.equal(orgView(failed(1, "no_setup", { onboarded: true })).next, "Close");
});

test("the main button is never the yes to an unencrypted address", () => {
  for (const code of ["plaintext", "ai_plaintext"]) {
    const v = orgView(failed(0, code));
    assert.deepEqual([v.next, v.anyway, v.back, v.backOff], ["Try again", true, "Cancel", false]);
  }
  for (const v of [orgView(at(0)), orgView(failed(0, "connect_failed"))]) assert.deepEqual([v.anyway, v.back], [false, "Back"]);
});

test("the AI server is named before the yes to it", () => {
  const f = { code: "ai_plaintext", text: "http://ai.example.com:4000/v1" };
  assert.equal(failureLine(f), `AI server ${f.text} isn't encrypted: others could read your key and text.`);
});

test("the fingerprint is asked for only when the certificate is the problem", () => {
  assert.ok(orgView(failed(0, "cert_untrusted")).fingerprint);
  assert.ok(orgView(failed(0, "cert_mismatch")).fingerprint);
  assert.ok(!orgView(failed(0, "connect_failed")).fingerprint);
});

test("only the download can be stopped", () => {
  const back = (step) => [orgView(at(step, { running: true })).back, orgView(at(step, { running: true })).backOff];
  assert.deepEqual([0, 1, 2].map(back), [["Back", true], ["Back", true], ["Stop", false]]);
});

test("a setup without a speech model doesn't list one", () => {
  assert.deepEqual(orgView(at(3, { model: false })).marks, ["Done", "Done", null]);
  assert.equal(orgView(at(3)).next, "Finish");
});

test("the folder is named before it is opened, and is not an error", () => {
  const f = { code: "folder", text: "\\\\files.example.com\\models" };
  assert.ok(failureLine(f).includes(f.text));
  assert.ok(!isError(f));
  assert.ok(isError({ code: "unauthorized", text: "x" }));
});

test("a download names its size before it starts, and is not an error", () => {
  const f = { code: "size", text: "734567890" };
  assert.equal(failureLine(f), "Download 735 MB of speech models from your Murmur server?");
  assert.ok(!isError(f));
  assert.equal(orgView(failed(2, "size")).next, "Download");
  assert.deepEqual(orgView(failed(2, "size")).marks, ["Done", "Done", ""]);
});

test("a question about OpenRouter hides no note", () => {
  const note = "No speech model yet.";
  assert.equal(leftLine([], 0), "");
  assert.equal(leftLine([note], 0), note);
  assert.ok(leftLine([note], 1).startsWith(`${note} Your organization uses OpenRouter.`));
});

test("a plain text error is a failure too", () => {
  assert.deepEqual(asFailure("boom"), { code: "", text: "boom" });
  assert.deepEqual(asFailure({ code: "throttled", text: "Wait." }), { code: "throttled", text: "Wait." });
});

// Regression (D75, Windows setup on a clean install): the "Now try it" step
// stayed silent when a press could not start (no speech model, no server),
// because it only showed a finished dictation. It now says up front why it
// cannot work, and follows the pill (listening, working, the error). Runs
// on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { arrived, notHeard, pillLine, readinessErrorLine, readinessLine } from "../dist/lib/setup-try.js";

test("ready: nothing to say before the user talks", () => {
  assert.equal(readinessLine({ state: "ready", engine: "local" }), null);
});

test("not ready: the backend's reason, in a bad line", () => {
  const l = readinessLine({
    state: "not_ready",
    message: "There's no speech model on this PC yet (nothing at C:\\models\\ggml-base.bin).",
  });
  assert.ok(l?.bad);
  assert.match(l.text, /^Dictation can't work yet\. There's no speech model on this PC yet/);
  assert.match(l.text, /fix it later in Settings/);
});

test("not ready while the model downloads: wait, not an error", () => {
  const l = readinessLine({ state: "not_ready", message: "There's no speech model on this PC yet." }, true);
  assert.equal(l?.bad, false);
  assert.match(l.text, /still downloading/);
  assert.equal(readinessLine({ state: "ready", engine: "remote" }, true), null);
});

test("a failed check still says something", () => {
  const l = readinessErrorLine("The app is still starting.");
  assert.ok(l.bad);
  assert.match(l.text, /still starting/);
});

test("a press shows listening, then working", () => {
  assert.deepEqual(pillLine({ state: "active_ptt" }), { text: "Listening… let go when you're done.", bad: false });
  assert.equal(pillLine({ state: "active_locked" })?.bad, false);
  assert.equal(pillLine({ state: "processing" })?.bad, false);
});

test("a start failure on the pill reaches the step, one full stop", () => {
  const l = pillLine({ state: "error", message: "Speech model not found: x. Nothing is downloaded automatically." });
  assert.ok(l?.bad);
  assert.match(l.text, /^That didn't work: Speech model not found: x\. Nothing is downloaded automatically\. Try again/);
  assert.doesNotMatch(l.text, /\.\./);
});

test("a notice (no speech) is shown; resting keeps the current line", () => {
  assert.match(pillLine({ state: "notice", message: "No speech heard" })?.text ?? "", /^No speech heard\. Hold the shortcut/);
  assert.equal(pillLine({ state: "resting" }), null);
});

test("a History change says it works only for a dictation that did, made since setup opened", () => {
  assert.equal(arrived({ ts: 10 }, 5), true);
  assert.equal(arrived({ ts: 10, error: null }, 10), true);
  assert.equal(arrived({ ts: 10, error: "The Murmur server can't be reached." }, 5), false);
  assert.equal(arrived({ ts: 4 }, 5), false);
  assert.equal(arrived(undefined, 5), false);
});

test("a dictation without text says why, a start that failed too", () => {
  const l = { status: "ERROR", notice: null, empty_reason: null };
  assert.equal(notHeard({ ...l, error: "The Murmur server can't be reached." }), "That didn't work: The Murmur server can't be reached. Try again.");
  assert.equal(notHeard({ ...l, status: "EMPTY", empty_reason: "no_speech" }), "That didn't work: no_speech. Try again.");
  assert.equal(notHeard(l), "That didn't work: ERROR. Try again.");
});

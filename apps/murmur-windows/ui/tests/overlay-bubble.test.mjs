// Command Mode's answer to a question shows as a card in the Murmur bar's
// bubble, never with a "Fix →" link (its text is the AI's). Runs on the
// built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { bubbleFor, reading, READING_CHARS } from "../dist/lib/overlay-bubble.js";

test("an answer is a card without a fix link", () => {
  const text = "It asks the server team to move the meeting.\nNothing else.";
  assert.deepEqual(bubbleFor({ state: "answer", message: text }), { text, kind: "answer", fix: null });
});

test("errors and notices keep their dot and fix link", () => {
  assert.deepEqual(bubbleFor({ state: "error", message: "Couldn't reach the Murmur server" }), {
    text: "Couldn't reach the Murmur server",
    kind: "error",
    fix: { page: "settings-server", label: "Fix →" },
  });
  assert.equal(bubbleFor({ state: "notice", message: "No speech heard" })?.kind, "notice");
  assert.equal(bubbleFor({ state: "notice", message: "No speech heard" })?.fix, null);
});

test("states without a message have no bubble of their own", () => {
  for (const state of ["resting", "active_ptt", "processing", "command_processing"]) {
    assert.equal(bubbleFor({ state }), null, state);
  }
  assert.equal(bubbleFor({ state: "answer", message: "" }), null);
});

test("read aloud shows the start of the selection, on one line", () => {
  assert.deepEqual(bubbleFor({ state: "speaking", message: " The meeting\nmoved  to Friday. " }), {
    text: "Reading aloud: The meeting moved to Friday.",
    kind: "speaking",
    fix: null,
    pause: "pause",
  });
  const long = bubbleFor({ state: "speaking", message: "word ".repeat(100) });
  assert.ok(long.text.startsWith("Reading aloud: word word"));
  assert.ok(long.text.endsWith("…"));
  assert.ok(long.text.length <= "Reading aloud: ".length + READING_CHARS + 1);
  assert.equal(bubbleFor({ state: "speaking", message: "" }), null);
  assert.equal(reading(" The meeting\nmoved. ", "Paused"), "Paused: The meeting moved.");
});

test("read aloud says Generating… with only Stop until its first audio plays", () => {
  const s = { state: "speaking", message: "Synthetic text.", paused: false, generating: true };
  assert.deepEqual(bubbleFor(s), { text: "Generating…", kind: "speaking", fix: null, generating: true });
  assert.equal(bubbleFor({ ...s, generating: false })?.text, "Reading aloud: Synthetic text.");
  assert.equal(bubbleFor({ ...s, generating: false })?.pause, "pause");
});

test("a missing voice says so while the default voice reads", () => {
  const s = { state: "speaking", message: "Synthetic text.", paused: false, notice: "No Hebrew voice installed" };
  assert.equal(bubbleFor(s)?.text, "No Hebrew voice installed · Reading aloud: Synthetic text.");
  assert.equal(bubbleFor({ ...s, paused: true })?.text, "Paused: Synthetic text.");
});

test("a status pushed while paused keeps Paused and Resume", () => {
  // The paused state comes from Rust in every speaking status, so a
  // re-sent status can't flip the card back to Pause.
  const held = { state: "speaking", message: "The meeting moved to Friday.", paused: true };
  for (let i = 0; i < 2; i++) {
    assert.deepEqual(bubbleFor(held), {
      text: "Paused: The meeting moved to Friday.",
      kind: "speaking",
      fix: null,
      pause: "resume",
    });
  }
  assert.equal(bubbleFor({ ...held, paused: false })?.pause, "pause");
});

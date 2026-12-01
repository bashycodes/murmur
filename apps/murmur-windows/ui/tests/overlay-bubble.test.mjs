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
  assert.deepEqual(bubbleFor({ state: "error", message: "Couldn't reach your server" }), {
    text: "Couldn't reach your server",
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
  });
  const long = bubbleFor({ state: "speaking", message: "word ".repeat(100) });
  assert.ok(long.text.startsWith("Reading aloud: word word"));
  assert.ok(long.text.endsWith("…"));
  assert.ok(long.text.length <= "Reading aloud: ".length + READING_CHARS + 1);
  assert.equal(bubbleFor({ state: "speaking", message: "" }), null);
  assert.equal(reading(" The meeting\nmoved. ", "Paused"), "Paused: The meeting moved.");
});

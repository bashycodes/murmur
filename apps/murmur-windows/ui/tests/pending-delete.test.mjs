// "Deleted · Undo" (UX W7): the real delete waits out the toast, a second
// delete sends the first at once, Undo keeps the row. Runs on the built
// dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { PendingDelete } from "../dist/lib/pending-delete.js";

const wait = (ms) => new Promise((r) => setTimeout(r, ms));

function make(ms = 30) {
  const sent = [];
  const toast = [];
  return { sent, toast, p: new PendingDelete((id) => sent.push(id), ms, (s) => toast.push(s)) };
}

test("the delete is sent only when the wait ends", async () => {
  const { sent, toast, p } = make();
  p.start(1);
  assert.equal(p.id, 1);
  assert.deepEqual(sent, []);
  await wait(60);
  assert.deepEqual(sent, [1]);
  assert.equal(p.id, null);
  assert.deepEqual(toast, [true, false]);
});

test("a second delete sends the first at once", async () => {
  const { sent, p } = make();
  p.start(1);
  p.start(2);
  assert.deepEqual(sent, [1]);
  assert.equal(p.id, 2);
  await wait(60);
  assert.deepEqual(sent, [1, 2], "the first is not sent twice");
});

test("undo keeps the row and nothing is sent", async () => {
  const { sent, toast, p } = make();
  p.start(1);
  assert.equal(p.undo(), true);
  assert.equal(p.undo(), false);
  await wait(60);
  assert.deepEqual(sent, []);
  assert.deepEqual(toast, [true, false]);
});

test("flush sends the waiting delete now", () => {
  const { sent, p } = make(10_000);
  p.flush();
  p.start(3);
  p.flush();
  assert.deepEqual(sent, [3]);
});

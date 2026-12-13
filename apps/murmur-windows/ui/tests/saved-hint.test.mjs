// The "Saved" hint (UX W17): the check sits on the changed row for the wait,
// moves to a newer row, and a burst of saves is announced once. Runs on the
// built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { SavedHint } from "../dist/lib/saved-hint.js";

const wait = (ms) => new Promise((r) => setTimeout(r, ms));

function make(ms = 30) {
  const marks = [];
  const said = [];
  return { marks, said, h: new SavedHint((row, on) => marks.push([row, on]), (on) => said.push(on), ms) };
}

test("the check shows on the row, then goes", async () => {
  const { marks, said, h } = make();
  h.saved("a");
  assert.deepEqual(marks, [["a", true]]);
  assert.deepEqual(said, [true]);
  await wait(60);
  assert.deepEqual(marks, [["a", true], ["a", false]]);
  assert.deepEqual(said, [true, false]);
});

test("a burst of saves is announced once and the check moves", async () => {
  const { marks, said, h } = make();
  h.saved("a");
  h.saved("a");
  h.saved("b");
  assert.deepEqual(said, [true], "one announcement");
  assert.deepEqual(marks, [["a", true], ["a", true], ["a", false], ["b", true]]);
  await wait(60);
  assert.deepEqual(marks.at(-1), ["b", false]);
  assert.deepEqual(said, [true, false]);
  h.saved("c");
  assert.deepEqual(said, [true, false, true], "a later save is announced again");
});

test("a save with no row is still announced", async () => {
  const { marks, said, h } = make();
  h.saved(null);
  assert.deepEqual(marks, []);
  assert.deepEqual(said, [true]);
  await wait(60);
  assert.deepEqual(said, [true, false]);
});

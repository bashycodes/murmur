// The Context box of the Meetings page (D221): what was typed for a meeting is
// saved for that meeting, whatever is typed or saved next. Runs on the built
// dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { Drafts } from "../dist/lib/drafts.js";

/** Drafts over a made-up store whose writes end when the test says so. */
function rig() {
  const files = new Map();
  const running = [];
  const drafts = new Drafts((id, text) => new Promise((done) => {
    running.push((ok) => {
      if (ok) files.set(id, text);
      done(ok);
    });
  }));
  const settle = () => new Promise((r) => setImmediate(r));
  return {
    files, drafts, running, settle,
    async end(ok = true) {
      await settle();
      running.shift()(ok);
      await settle();
    },
  };
}

test("an undo while a save runs is saved after it", async () => {
  const { files, drafts, end } = rig();
  files.set("a", "X");
  drafts.type("a", "XY");
  void drafts.save("a");
  drafts.type("a", "X"); // the text the page last read from the file
  const last = drafts.save("a");
  await end();
  assert.equal(files.get("a"), "XY");
  assert.equal(drafts.typed("a"), "X", "the box keeps the undo");
  await end();
  assert.ok(await last);
  assert.equal(files.get("a"), "X");
});

test("a text behind a slow save is not lost to the next meeting's", async () => {
  const { files, drafts, end } = rig();
  drafts.type("a", "Dana");
  void drafts.save("a");
  drafts.type("a", "Dana and Omer");
  void drafts.save("a"); // waits for the first
  drafts.type("b", "Budget");
  void drafts.save("b");
  await end();
  await end();
  await end();
  assert.deepEqual([...files], [["a", "Dana and Omer"], ["b", "Budget"]]);
});

test("a save that failed keeps its text, also after another meeting's", async () => {
  const { files, drafts, end } = rig();
  drafts.type("a", "Dana");
  const failed = drafts.save("a");
  await end(false);
  assert.equal(await failed, false);
  drafts.type("b", "Budget");
  void drafts.save("b");
  await end();
  assert.equal(drafts.typed("a"), "Dana");
  void drafts.save("a");
  await end();
  assert.equal(files.get("a"), "Dana");
});

test("each meeting's text is saved half a second after its own last key", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const saved = [];
  const drafts = new Drafts(async (id, text) => (saved.push([id, text]), true));
  const settle = () => new Promise((r) => setImmediate(r));
  drafts.type("a", "D");
  t.mock.timers.tick(400);
  drafts.type("a", "Da");
  drafts.type("b", "B");
  t.mock.timers.tick(499);
  await settle();
  assert.deepEqual(saved, []);
  t.mock.timers.tick(1);
  await settle();
  assert.deepEqual(saved, [["a", "Da"], ["b", "B"]]);
  assert.ok(await drafts.save("c"), "nothing typed, nothing to save");
  assert.equal(saved.length, 2);
});

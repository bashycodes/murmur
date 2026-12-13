// showSaved (UX W17) on a fake page: the check goes on the changed control's
// row, an old or removed change marks nothing, and each change marks once.
// Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";

const classes = () => {
  const on = new Set();
  return { on, toggle: (c, v) => (v ? on.add(c) : on.delete(c)) };
};
const node = () => ({ classList: classes(), textContent: "", setAttribute() {} });
let onChange = null;
const body = [];
globalThis.document = {
  addEventListener: (type, fn) => type === "change" && (onChange = fn),
  getElementById: () => node(),
  createElement: () => node(),
  body: { append: (n) => body.push(n) },
};
const { showSaved } = await import("../dist/lib/dom.js");

function control(row, connected = true) {
  return { isConnected: connected, closest: () => row };
}
const marked = (row) => row.classList.on.has("is-saved");

test("the changed control's row is marked, once", () => {
  const a = node();
  onChange({ target: control(a) });
  showSaved("status");
  assert.ok(marked(a));
  const b = node();
  showSaved("status"); // no new change: the last one is used up
  assert.ok(!marked(a), "the check left the old row");
  assert.ok(!marked(b));
  assert.equal(body.length, 1, "one live region");
});

test("a given row wins over the last change", () => {
  const a = node();
  const card = node();
  onChange({ target: control(a) });
  showSaved("status", card);
  assert.ok(marked(card));
  assert.ok(!marked(a));
});

test("a change older than the dialog window marks nothing", () => {
  const a = node();
  const now = Date.now;
  onChange({ target: control(a) });
  Date.now = () => now() + 16000;
  try {
    showSaved("status");
  } finally {
    Date.now = now;
  }
  assert.ok(!marked(a));
});

test("a change after a confirm dialog (a few seconds) still marks its row", () => {
  const a = node();
  const now = Date.now;
  onChange({ target: control(a) });
  Date.now = () => now() + 8000;
  try {
    showSaved("status");
  } finally {
    Date.now = now;
  }
  assert.ok(marked(a));
});

test("a removed control marks nothing", () => {
  const a = node();
  onChange({ target: control(a, false) });
  showSaved("status");
  assert.ok(!marked(a));
});

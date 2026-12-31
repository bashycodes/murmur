// The settings page's saves (src/lib/prefs-store.ts): only what changed goes
// to the backend, also while an earlier save is under way.
import assert from "node:assert/strict";
import { test } from "node:test";

let saved = { enable_sounds: true, model_path: null, theme: "system" };
const sent = [];
const waiting = [];
globalThis.window = {
  __TAURI__: {
    core: {
      invoke(cmd, args) {
        if (cmd === "get_prefs") return Promise.resolve(structuredClone(saved));
        assert.equal(cmd, "set_prefs");
        sent.push(args.prefs);
        return new Promise((ok, fail) => waiting.push({ ok, fail }));
      },
    },
  },
};
const { prefsStore } = await import("../dist/lib/prefs-store.js");

test("a page sends the fields it changed, not the others it shows", async () => {
  const page = await prefsStore.load();
  const on = prefsStore.saveShown({ ...page, enable_sounds: false });
  // Back again before the first save ended: that is a change too.
  const off = prefsStore.saveShown({ ...page, enable_sounds: true });
  assert.deepEqual(sent, [{ enable_sounds: false }, { enable_sounds: true }]);
  waiting.splice(0).forEach((w) => w.ok());
  await Promise.all([on, off]);
  assert.equal(prefsStore.get().enable_sounds, true);

  // A save that failed is sent again.
  const failed = prefsStore.saveShown({ ...page, theme: "dark" });
  waiting.pop().fail("no");
  await assert.rejects(failed);
  void prefsStore.saveShown({ ...page, theme: "dark" });
  assert.deepEqual(sent.slice(2), [{ theme: "dark" }, { theme: "dark" }]);
});

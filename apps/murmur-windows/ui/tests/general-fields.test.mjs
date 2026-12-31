// The settings pages' prefs fields (src/features/general.ts) on a fake page:
// a saved microphone that isn't plugged in now survives other changes. Runs
// on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";

/** An element with whatever is asked of it. */
const node = (own = {}) =>
  new Proxy(own, {
    get: (o, k) => (k in o ? o[k] : k === "value" ? "" : k === "classList" || k === "dataset" ? node() : () => undefined),
  });
/** A select as in a browser: a value that is no option reads as "". */
const select = () => {
  let picked = "";
  return node({
    options: [],
    add(o) {
      this.options.push(o);
    },
    replaceChildren(...o) {
      this.options = o;
      picked = o[0]?.value ?? "";
    },
    get value() {
      return picked;
    },
    set value(v) {
      picked = this.options.some((o) => o.value === v) ? v : "";
    },
  });
};
const page = { microphone: select(), read_aloud_voice: select() };
globalThis.Option = class {
  constructor(text, value) {
    Object.assign(this, { text, value });
  }
};
globalThis.document = {
  addEventListener() {},
  getElementById: (id) => (page[id] ??= node({ options: [], hidden: false, checked: false })),
  querySelector: () => null,
  querySelectorAll: () => [],
};
const prefs = {
  microphone: "Desk Mic",
  read_aloud_voice: "",
  shortcuts: { ptt: "Ctrl+Win", hands_free: "", command: "", paste_last: "", copy_last: "" },
  languages: [],
  hands_free_silence_ms: 0,
  max_dictation_minutes: 20,
  enable_sounds: true,
};
const answers = {
  get_prefs: prefs,
  list_microphones: ["Webcam"],
  list_voices: [],
  get_model_status: { status: { state: "ready" }, default_path: "", default_parakeet_dir: "", models_dir: "" },
};
globalThis.window = {
  matchMedia: () => ({ matches: false, addEventListener() {} }),
  addEventListener() {},
  __TAURI__: { core: { invoke: async (cmd) => answers[cmd] ?? null }, event: { listen: async () => () => {} } },
};
const { general, collectGeneral } = await import("../dist/features/general.js");
const { prefsStore } = await import("../dist/lib/prefs-store.js");

test("a saved microphone that isn't there now stays chosen", async () => {
  general.init();
  await prefsStore.load();
  assert.equal(collectGeneral().microphone, "Desk Mic", "before the list came");
  await general.load();
  assert.deepEqual(page.microphone.options.map((o) => o.value), ["", "Webcam", "Desk Mic"]);
  assert.equal(collectGeneral().microphone, "Desk Mic");
});

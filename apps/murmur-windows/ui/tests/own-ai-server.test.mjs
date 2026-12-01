// D121: setting up your own AI server: the recommended address only fills an
// empty field, the model is preselected from Test connection's list, it
// becomes the first cleaner, and only OpenRouter asks for consent. Runs on
// the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { addressValue, modelsArgs, ownServerFirst, pickCleanupModel, plainHttpLine } from "../dist/lib/own-ai-server.js";

const REC = "http://ai.example.lan:4000";

test("the recommended address prefills an empty field and never overwrites the user's", () => {
  assert.equal(addressValue("", false, REC), REC);
  assert.equal(addressValue("", false, null), "");
  assert.equal(addressValue("", false, undefined), "");
  assert.equal(addressValue(" ", false, REC), REC);
  // Saved: kept, whatever the server recommends.
  assert.equal(addressValue("http://10.0.0.5:4000/v1", false, REC), "http://10.0.0.5:4000/v1");
  // Edited this session: left alone, typed or saved.
  assert.equal(addressValue("http://10.0.0.5:4000/v1", true, REC), null);
});

test("an address the user cleared stays empty: the recommendation does not come back", () => {
  // Cleared, then saved as none: still edited, so nothing refills it.
  assert.equal(addressValue("", true, REC), null);
});

test("a test sends only a key typed with it, never asks to move the saved one", () => {
  // Recommended address, key saved for another one, nothing typed: no key
  // goes with the test (the backend withholds the saved one) and no consent.
  assert.deepEqual(modelsArgs(` ${REC} `, ""), { baseUrl: REC, key: null });
  assert.deepEqual(modelsArgs(REC, "   "), { baseUrl: REC, key: null });
  // A key typed with the new address goes with its test.
  assert.deepEqual(modelsArgs(REC, " sk-typed "), { baseUrl: REC, key: "sk-typed" });
  assert.ok(!("consent" in modelsArgs(REC, "")));
});

test("the cleanup model is preselected from the server's list", () => {
  const ids = ["text-embedding-3-small", "whisper-large", "llama-3.1-8b-instruct", "qwen2.5-7b"];
  assert.equal(pickCleanupModel(ids, ["whisper-large"], ""), "llama-3.1-8b-instruct");
  // A speech model the server listed is never the cleanup pick, even with a chat-like name.
  assert.equal(pickCleanupModel(["local-stt", "chat"], ["local-stt"], ""), "chat");
  // The saved model stays while the server still lists it.
  assert.equal(pickCleanupModel(ids, [], "qwen2.5-7b"), "qwen2.5-7b");
  // Gone from the list: a fresh pick.
  assert.equal(pickCleanupModel(ids, [], "gone-model"), "llama-3.1-8b-instruct");
  // Only non-chat ids: the first one rather than nothing.
  assert.equal(pickCleanupModel(["text-embedding-3-small"], [], ""), "text-embedding-3-small");
  assert.equal(pickCleanupModel([], [], ""), "");
  assert.equal(pickCleanupModel([], [], "kept"), "kept");
});

test("the own AI server goes first in the cleanup order, the rest after it as fallbacks", () => {
  const e = (route, enabled = true) => ({ route, enabled });
  assert.deepEqual(ownServerFirst([e("server"), e("local", false), e("cloud", false)]), ["cloud", "server", "local"]);
  assert.deepEqual(ownServerFirst([e("cloud"), e("local"), e("server")]), ["cloud", "local", "server"]);
});

test("plain http gets a one-line warning, https none", () => {
  assert.match(plainHttpLine("http://ai.example.lan:4000"), /unencrypted/);
  assert.match(plainHttpLine("  HTTP://ai.example.lan"), /unencrypted/);
  assert.equal(plainHttpLine("https://ai.example.lan"), "");
  assert.equal(plainHttpLine(""), "");
});

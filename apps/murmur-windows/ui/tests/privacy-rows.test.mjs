// D96, D177: what leaves this PC follows the Functions map, not the old
// OpenRouter allow flags. Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { serverCleanupOn } from "../dist/lib/cleanup-order.js";
import { fnNow, fnPage, homePrivacy, leaveRows, spendLabel, unencryptedLine } from "../dist/lib/privacy-rows.js";

const order = (...routes) => routes.map(([route, enabled]) => ({ route, enabled }));

const TITLES = { speech: "Speech to text", meetings: "Meetings", cleanup: "AI cleanup", commands: "Commands & plugins", read_aloud: "Read aloud" };
const tiles = (map) => Object.entries(map).map(([f, engine]) => ({ function: f, title: TITLES[f], engine, automatic: false, options: [] }));

// The OpenRouter flags are off on purpose: the map alone decides.
const or = (provider = "openrouter") => ({
  privacy: { zdr: true },
  stt: { allow: false, model: "openai/whisper", custom_model: "whisper-1" },
  cleanup: {
    allow: false,
    provider,
    model: "google/gemma-4-31b-it",
    status: { server_llm_model: "qwen-7b" },
    custom: { host: "10.0.0.5", model: "gpt-4o-mini", plain_http: true },
  },
});
const ctx = (host = "10.1.1.1") => ({ host, or: or(), pcSpeech: "Parakeet", pcAi: "" });

test("server cleanup is on only with its switch, a host and no known missing model", () => {
  const on = order(["server", true], ["local", true]);
  assert.equal(serverCleanupOn(on, "10.1.1.1", true, null), true);
  assert.equal(serverCleanupOn(on, "10.1.1.1", true, false), false);
  assert.equal(serverCleanupOn(on, "", true, true), false);
  assert.equal(serverCleanupOn(on, "10.1.1.1", false, true), false);
  assert.equal(serverCleanupOn(order(["server", false]), "10.1.1.1", true, true), false);
});

test("one row per function off this PC, named by function and engine", () => {
  const rows = leaveRows(tiles({ speech: "device", meetings: "server", cleanup: "server", commands: "openrouter", read_aloud: "own_ai" }), ctx());
  assert.deepEqual(
    rows.map((r) => r.title),
    ["Audio to your server: Meetings", "Text to your server: AI cleanup", "Text to OpenRouter: Commands & plugins", "Text to your own AI server: Read aloud"],
  );
  const [meet, clean, cmd, read] = rows;
  assert.equal(cmd.desc, "gemma-4-31b-it · zero-retention only");
  assert.equal(cmd.cloud, true);
  assert.equal(cmd.page, "settings-fn-commands");
  assert.equal(clean.page, "settings-cleanup");
  assert.equal(fnPage("read_aloud"), "settings-fn-read-aloud");
  // The unencrypted warning sits on the functions it concerns.
  assert.equal(meet.warn, true);
  assert.equal(meet.desc, "10.1.1.1");
  assert.equal(clean.desc, "10.1.1.1 · qwen-7b");
  assert.equal(read.warn, true);
  assert.equal(leaveRows(tiles({ meetings: "server" }), ctx("https://box.example.org"))[0].warn, false);
  assert.deepEqual(leaveRows(tiles({ speech: "device", cleanup: "device", commands: null }), ctx()), []);
});

test("Home says nothing goes to a third party only while no function uses OpenRouter", () => {
  const third = homePrivacy(tiles({ speech: "device", cleanup: "server", commands: "openrouter" }));
  assert.equal(third.title, "Some text goes to OpenRouter");
  assert.equal(third.line, "Sent to OpenRouter: Commands & plugins.");
  assert.doesNotMatch(third.line, /third party/);
  assert.equal(homePrivacy(tiles({ speech: "openrouter" })).title, "Your voice can go to OpenRouter");
  assert.match(homePrivacy(tiles({ speech: "device", cleanup: "server" })).line, /Nothing goes to a third party/);
  assert.equal(homePrivacy(tiles({ speech: "device", cleanup: "device" })).title, "Your voice stays on this PC");
});

test("the Now line and the page warning", () => {
  const [speech, cleanup, cmd, meet] = tiles({ speech: "device", cleanup: "server", commands: null, meetings: "server" });
  assert.equal(fnNow(speech, ctx()), "Now: This PC · Parakeet");
  assert.equal(fnNow(cleanup, ctx()), "Now: Your server · qwen-7b");
  assert.equal(fnNow(cmd, ctx()), "Now: Off");
  assert.equal(unencryptedLine(meet, ctx()), "Audio goes to your server unencrypted.");
  assert.equal(unencryptedLine(speech, ctx()), "");
  assert.equal(unencryptedLine(meet, ctx("wss://box.example.org")), "");
});

test("spend is labelled by the functions on OpenRouter", () => {
  const t = tiles({ speech: "device", cleanup: "openrouter", commands: "openrouter" });
  assert.equal(spendLabel(t, false, "Text"), "AI cleanup, Commands & plugins");
  assert.equal(spendLabel(t, true, "Speech"), "Speech");
});

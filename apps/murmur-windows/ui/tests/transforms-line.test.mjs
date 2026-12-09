// D96: the Transforms banner follows the router. Each case below is one
// of murmur-router's `command_cleaner_follows_the_cleanup_route`
// (crates/murmur-router/tests/cleanup_policy.rs) or `legacy_plan` branches
// (router.rs): if the router changes, these must change with it. Runs on
// the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { commandCloudReady, transformEngines, transformsEngineLine } from "../dist/lib/transforms-line.js";

const order = (...routes) => routes.map(([route, enabled]) => ({ route, enabled }));
const t = (engines, over = {}) => ({ engines, cloudAllowed: true, provider: "openrouter", local: true, server: false, ...over });

test("pinned to the router's command_cleaner cases", () => {
  // Cloud first with consent + key: the cloud gate, this PC as its fallback.
  assert.deepEqual(transformEngines(t(order(["cloud", true], ["local", true], ["server", true]))), ["cloud", "local"]);
  // Cloud cleanup not allowed: the on-device LLM only, never the cloud.
  assert.deepEqual(transformEngines(t(order(["cloud", true], ["local", true]), { cloudAllowed: false })), ["local"]);
  // ...and no LLM at all: nothing.
  assert.deepEqual(transformEngines(t(order(["cloud", true], ["local", true]), { cloudAllowed: false, local: false })), []);
  // Local first: the loaded LLM wins (alone, no cloud fallback); without one, the cloud.
  assert.deepEqual(transformEngines(t(order(["local", true], ["cloud", true]))), ["local"]);
  assert.deepEqual(transformEngines(t(order(["local", true], ["cloud", true]), { local: false })), ["cloud"]);
});

test("wanted = allowed and listed, ready or not; the server never runs transforms", () => {
  // The cloud is wanted even when it can't answer yet (no key): it is still tried first.
  assert.deepEqual(transformEngines(t(order(["server", true], ["cloud", true], ["local", true]))), ["cloud", "local"]);
  // Cloud first but this PC switched off: the cloud alone.
  assert.deepEqual(transformEngines(t(order(["cloud", true], ["local", false]))), ["cloud"]);
  // Cloud switched off in the order: not wanted, so this PC answers even with its switch off.
  assert.deepEqual(transformEngines(t(order(["cloud", false], ["local", false]))), ["local"]);
  // Only the server on: nothing runs transforms.
  assert.deepEqual(transformEngines(t(order(["server", true], ["cloud", false], ["local", false]), { local: false, server: true })), []);
});

test("the banner sentence", () => {
  assert.equal(
    transformsEngineLine(t(order(["cloud", true], ["local", true]))),
    "Uses OpenRouter in the cloud, then this PC.",
  );
  // The issue: your server is the live cleaner, then the own AI server, then this PC.
  assert.equal(
    transformsEngineLine(t(order(["server", true], ["cloud", true], ["local", true]), { provider: "custom", server: true })),
    "Uses your own AI server, then this PC. Your server doesn't run transforms.",
  );
  assert.equal(
    transformsEngineLine(t(order(["server", true], ["local", true], ["cloud", false]), { cloudAllowed: false, local: false, server: true })),
    "Needs an AI model on this PC or OpenRouter in the cloud: choose one for Commands & plugins on Functions. Your server doesn't run transforms.",
  );
});

test("D126: a chosen engine alone, never another", () => {
  const all = order(["cloud", true], ["local", true]);
  // The own AI server, set up, while the switch says OpenRouter and cloud cleanup is off.
  const own = { command: "own_server", commandReady: true, cloudAllowed: false };
  assert.deepEqual(transformEngines(t(all, own)), ["cloud"]);
  assert.equal(transformsEngineLine(t(all, own)), "Uses your own AI server.");
  // Not set up: nothing, never this PC.
  assert.deepEqual(transformEngines(t(all, { command: "own_server" })), []);
  assert.deepEqual(transformEngines(t(all, { command: "openrouter", commandReady: true, provider: "custom" })), ["cloud"]);
  assert.deepEqual(transformEngines(t(all, { command: "local" })), ["local"]);
  assert.deepEqual(transformEngines(t(all, { command: "local", local: false })), []);
  assert.deepEqual(transformEngines(t(all, { command: "cleanup" })), ["cloud", "local"]);
  assert.equal(
    transformsEngineLine(t(all, { command: "own_server" })),
    "Set to your own AI server, which isn't set up: choose another engine for Commands & plugins on Functions.",
  );
});

test("D126: commandCloudReady ignores the provider switch", () => {
  const v = (own, or) => ({ supported: true, key: { set: or }, cleanup: { consent: or, provider: "openrouter", custom: { base_url: own ? "http://ai.example/v1" : "", model: "m", consent: own } } });
  assert.equal(commandCloudReady(v(true, false), "own_server"), true);
  assert.equal(commandCloudReady(v(false, true), "own_server"), false);
  assert.equal(commandCloudReady(v(false, true), "openrouter"), true);
  assert.equal(commandCloudReady(v(true, false), "openrouter"), false);
  assert.equal(commandCloudReady(v(true, true), "cleanup"), false);
  // D121: no consent recorded, no key: ready; a saved key needs its bound host.
  const bare = v(true, false);
  bare.cleanup.custom.consent = false;
  assert.equal(commandCloudReady(bare, "own_server"), true);
  bare.cleanup.custom.key = { set: true, masked: "" };
  assert.equal(commandCloudReady(bare, "own_server"), false);
});

// D96, D198: "OpenRouter" by name; the OpenAI-compatible path is "AI
// server" everywhere (engine rows, Insights, Meetings, setup). Runs on
// the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  cloudRouteTitle,
  cloudShortName,
  cloudWhere,
  ownServerOr,
  providerOf,
  setupCloudCopy,
} from "../dist/lib/provider-names.js";
import { routeLabel, splitKey } from "../dist/lib/insights-text.js";

test("Cloud names OpenRouter only; the custom path is the AI server", () => {
  assert.equal(cloudRouteTitle("openrouter"), "OpenRouter");
  assert.equal(cloudRouteTitle("custom"), "AI server");
  assert.equal(cloudWhere("custom"), "on the AI server");
  assert.equal(cloudWhere("openrouter"), "in the cloud");
  assert.equal(providerOf(null), "openrouter");
  // D200: speech and AI cleanup each have their own engine.
  const mixed = { stt: { provider: "custom" }, cleanup: { provider: "openrouter" } };
  assert.equal(providerOf(mixed), "custom");
  assert.equal(providerOf(mixed, "cleanup"), "openrouter");
  for (const p of ["custom", "openrouter"]) assert.doesNotMatch(cloudRouteTitle(p), /LiteLLM|proxy/);
});

test("a Murmur server is never 'Cloud' or 'online' in short labels or setup", () => {
  assert.equal(cloudShortName("custom"), "AI server");
  assert.equal(cloudShortName("openrouter"), "OpenRouter");
  const own = setupCloudCopy("custom");
  for (const s of [own.sttTitle, own.sttDesc, ...own.sttFacts, own.cleanTitle, own.cleanDesc]) {
    assert.doesNotMatch(s, /\bcloud\b|online|account key|pay per use/i, s);
  }
  assert.equal(setupCloudCopy("openrouter").cleanTitle, "OpenRouter");
  // Insights.
  assert.equal(routeLabel("cloud", "custom"), "AI server");
  assert.equal(routeLabel("cloud"), "OpenRouter");
  assert.deepEqual(splitKey({ pc: 0, server: 0, cloud: 2, unknown: 0 }, "custom"), [{ route: "cloud", text: "AI server 100%" }]);
});

test("one host fallback", () => {
  assert.equal(ownServerOr(""), "the AI server");
  assert.equal(ownServerOr(undefined), "the AI server");
  assert.equal(ownServerOr("10.0.0.5"), "10.0.0.5");
});

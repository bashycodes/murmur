// Error texts open the settings page that fixes them. Runs on the built
// dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { fixFor } from "../dist/lib/fix-for.js";

test("needs-AI text opens the AI cleanup page", () => {
  assert.deepEqual(
    fixFor("Command Mode needs AI: turn on AI cleanup (local model) or cloud text cleanup"),
    { page: "settings-cleanup", label: "Fix →" },
  );
});

test("other texts keep their pages", () => {
  assert.equal(fixFor("Cloud STT failed (timeout); used your server")?.page, "settings-openrouter");
  assert.equal(fixFor("Cloud STT failed (key rejected)")?.page, "settings-openrouter");
  assert.equal(fixFor("Cloud STT failed (this PC doesn't trust the provider's certificate)")?.page, "settings-openrouter");
  assert.equal(fixFor("Speech to text is set to OpenRouter, which isn't set up.")?.page, "settings-openrouter");
  assert.equal(fixFor("No speech heard"), null);
});

// D194: each engine's errors open that engine's page under Engines.
test("server errors open their engine's page", () => {
  assert.equal(fixFor("Server unreachable (no server address set under Settings → Engines → Your server)")?.page, "settings-server");
  assert.equal(fixFor("Your own AI server has no speech model set. Press Test connection under Settings → Engines → Your own AI server to find one, or pick OpenRouter")?.page, "settings-own-ai");
});

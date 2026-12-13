// The decluttered Speech to text and AI cleanup pages: the This PC model
// chip, the "AI engines are skipped" warning, no formatting-rules switch
// (D199) and the one "Give up after" for every engine.
// Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  cloudTimeout,
  llmModelChip,
  pcModelChip,
  pcModelEntry,
  skippedWarning,
  timeoutNote,
} from "../dist/lib/model-pages.js";

const DIR = "C:\\Users\\you\\AppData\\Roaming\\Murmur\\models";
const catalog = [
  { id: "pk", engine: "parakeet", dest: `${DIR}\\parakeet-folder`, installed: true, size: 661e6 },
  { id: "wb", engine: "whisper", dest: `${DIR}\\ggml-base.bin`, installed: false, size: 148e6 },
  { id: "ws", engine: "whisper", dest: `${DIR}\\ggml-small.bin`, installed: true, size: 190e6 },
  { id: "he", engine: "whisper", dest: `${DIR}\\ggml-base.bin`, language: "he", installed: true, size: 1e6 },
];

test("the model in use: the set path, else the default; never a Hebrew model; any slash or case", () => {
  assert.equal(pcModelEntry(catalog, "whisper", "", `${DIR}\\ggml-base.bin`)?.id, "wb");
  assert.equal(pcModelEntry(catalog, "whisper", `${DIR.toLowerCase().replace(/\\/g, "/")}/ggml-small.bin`, "")?.id, "ws");
  assert.equal(pcModelEntry(catalog, "parakeet", "", `${DIR}\\parakeet-folder`)?.id, "pk");
  assert.equal(pcModelEntry(catalog, "whisper", "D:\\mine.bin", `${DIR}\\ggml-base.bin`), undefined);
  assert.equal(pcModelEntry(catalog, "whisper", "", ""), undefined);
});

test("chip: an installed model reads Installed while This PC is off (status stays loading)", () => {
  assert.deepEqual(pcModelChip({ status: "loading", entry: catalog[0], canDownload: true, busy: false }), {
    text: "Installed",
    kind: "light",
    download: false,
  });
  assert.equal(pcModelChip({ status: "ready", entry: catalog[0], canDownload: true, busy: false }).text, "Ready");
});

test("chip: a model not here yet offers Download, or says so when it can't be downloaded", () => {
  assert.equal(pcModelChip({ status: "missing", entry: catalog[1], canDownload: true, busy: false }).download, true);
  const no = pcModelChip({ status: "missing", entry: catalog[1], canDownload: false, busy: false });
  assert.deepEqual([no.text, no.download], ["Not downloaded", false]);
  assert.equal(pcModelChip({ status: "loading", entry: catalog[1], canDownload: true, busy: true }).text, "Downloading…");
});

test("chip: a custom file shows only a problem", () => {
  assert.equal(pcModelChip({ status: "loading", canDownload: false, busy: false }).text, "");
  assert.equal(pcModelChip({ status: "missing", canDownload: false, busy: false }).kind, "destructive");
  assert.equal(pcModelChip({ status: "failed", canDownload: false, busy: false }).text, "Failed");
  assert.equal(pcModelChip({ status: "idle", entry: catalog[0], canDownload: true, busy: false }).text, "On standby");
});

test("cleanup chip: In use or Installed for a model here; none while downloading or not here", () => {
  assert.deepEqual(llmModelChip({ installed: true, inUse: true, busy: false }), { text: "In use", kind: "success", download: false });
  assert.deepEqual(llmModelChip({ installed: true, inUse: false, busy: false }), { text: "Installed", kind: "light", download: false });
  assert.equal(llmModelChip({ installed: true, inUse: true, busy: true }), null);
  assert.equal(llmModelChip({ installed: false, inUse: false, busy: false }), null);
});

test("warning: an AI engine on at a level without AI is skipped", () => {
  assert.equal(skippedWarning("none", "Rules only", true), "AI engines are skipped at Rules only.");
  assert.equal(skippedWarning("none", "Rules only", false), "");
  for (const l of ["light", "medium", "high"]) assert.equal(skippedWarning(l, l, true), "");
});

test("the formatting rules have no switch (D199)", () => {
  const page = readFileSync(new URL("../src/pages/settings/cleanup.ts", import.meta.url), "utf8");
  assert.doesNotMatch(page, /spoken_cleanup|Formatting rules first/);
});

test("AI cleanup offers no Verbatim level (D130)", () => {
  const page = readFileSync(new URL("../src/pages/settings/cleanup.ts", import.meta.url), "utf8");
  assert.deepEqual([...page.matchAll(/data-level="(\w+)"/g)].map((m) => m[1]), ["none", "light", "medium", "high"]);
  const select = page.slice(page.indexOf('id="cleanup_level"'), page.indexOf("</select>", page.indexOf('id="cleanup_level"')));
  assert.deepEqual([...select.matchAll(/<option value="(\w+)"/g)].map((m) => m[1]), ["none", "light", "medium", "high"]);
});

test("one Give up after: the cloud gets the same time within its provider's range", () => {
  assert.equal(cloudTimeout("openrouter", 3000), 3000);
  assert.equal(cloudTimeout("openrouter", 15000), 8000);
  assert.equal(cloudTimeout("custom", 15000), 15000);
  assert.equal(cloudTimeout("custom", 200), 800);
});

test("the note shows only while the cloud is on with its own, different limit", () => {
  assert.equal(timeoutNote(3000, "openrouter", null), "");
  assert.equal(timeoutNote(3000, "openrouter", 3000), "");
  // Clamped to the provider's maximum: already the same limit.
  assert.equal(timeoutNote(15000, "openrouter", 8000), "");
  assert.equal(timeoutNote(3000, "openrouter", 2500), "The cloud still waits 2.5 seconds; pick a time to use one for all.");
});

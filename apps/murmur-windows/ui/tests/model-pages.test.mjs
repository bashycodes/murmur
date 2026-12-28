// The decluttered Speech to text and AI cleanup pages: the This PC model
// chip, the "AI engines are skipped" warning, no formatting-rules switch
// (D199) and the one "Give up after" for every engine.
// Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  cloudTimeout,
  currentAnswer,
  llmModelChip,
  pcModelChip,
  pcModelEntry,
  serverDownAt,
  serverInUse,
  serverKey,
  serverSpeechModel,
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

test("the server's models in use: by title, each language by name", () => {
  const h = {
    ok: true,
    asr_model: "parakeet-en",
    llm: false,
    models: {
      speech: { id: "parakeet-en", title: "Parakeet (English)" },
      languages: { fr: { id: "whisper-fr" }, he: { id: "zipformer-he", title: "Zipformer" } },
      cleanup: { id: "gemma", title: "Gemma" },
    },
  };
  assert.deepEqual(serverInUse(h), { speech: "Parakeet (English) · French: whisper-fr · Hebrew: Zipformer", cleanup: "" });
  assert.equal(serverInUse({ ...h, llm: true }).cleanup, "Gemma");
  assert.equal(serverInUse({ ...h, llm: true, models: { speech: h.models.speech } }).cleanup, "");
  // No default named, only a language's: the default is still `asr_model`.
  assert.equal(serverInUse({ ...h, models: { languages: { he: { id: "z" } } } }).speech, "parakeet-en · Hebrew: z");
});

test("the server's models in use: an older server, none, unreachable, a very long title", () => {
  const old = { ok: true, asr_model: "whisper-small", llm: true };
  assert.deepEqual(serverInUse(old), { speech: "whisper-small", cleanup: "" });
  assert.equal(serverInUse({ ...old, asr_model: null }).speech, "");
  assert.deepEqual(serverInUse({ ...old, ok: false }), { speech: "", cleanup: "" });
  assert.equal(serverInUse(null).speech, "");
  assert.equal(serverInUse({ ...old, models: { speech: { id: "x", title: "x".repeat(5000) } } }).speech.length, 81);
});

test("a server with very many languages is cut", () => {
  const languages = Object.fromEntries(Array.from({ length: 500 }, (_, i) => [`x${i}`, { id: `m${i}` }]));
  assert.equal(serverInUse({ ok: true, asr_model: "a", llm: false, models: { languages } }).speech.length, 301);
});

test("the sidebar's name: the default model alone, by the same rules", () => {
  assert.equal(serverSpeechModel({ ok: true, asr_model: "w", models: { speech: { id: "p", title: "P" }, languages: { he: { id: "z" } } } }), "P");
  assert.equal(serverSpeechModel({ ok: true, asr_model: "w" }), "w");
  assert.equal(serverSpeechModel({ ok: false, asr_model: "w" }), "");
  assert.equal(serverSpeechModel(null), "");
});

const answer = (asr_model, checked_at_ms) => ({ ok: true, asr_model, checked_at_ms });
const base = { fields: "A", saved: "A", health: null, tested: null, downAt: 0 };

test("current answer: the newest of the router's and the Test's; no health keeps the Test's", () => {
  const [old, late] = [answer("old", 1), answer("late", 2)];
  assert.equal(currentAnswer({ ...base, health: old, tested: { server: "A", health: late } }), late);
  assert.equal(currentAnswer({ ...base, health: late, tested: { server: "A", health: old } }), late);
  assert.equal(currentAnswer({ ...base, tested: { server: "A", health: late } }), late);
  assert.equal(currentAnswer(base), null);
});

test("current answer: only the server in the fields", () => {
  const [a, b] = [answer("a", 1), answer("b", 2)];
  assert.equal(currentAnswer({ ...base, fields: "B", health: a }), null);
  // A Test that ends after the address was typed back.
  assert.equal(currentAnswer({ ...base, health: a, tested: { server: "B", health: b } }), a);
  assert.equal(currentAnswer({ ...base, fields: "B", health: a, tested: { server: "B", health: b } }), b);
});

test("current answer: none after the saved server failed, until a newer one", () => {
  assert.equal(currentAnswer({ ...base, health: answer("a", 5), downAt: 9 }), null);
  assert.equal(currentAnswer({ ...base, health: answer("a", 10), downAt: 9 })?.asr_model, "a");
  // The saved server's failure says nothing about another one tested.
  assert.equal(currentAnswer({ ...base, fields: "B", tested: { server: "B", health: answer("b", 5) }, downAt: 9 })?.asr_model, "b");
});

test("server down: an open circuit, or the last dictation's failure after it closed", () => {
  const last = { engine: "remote", status: "ERROR", fallback: "disconnected", at_ms: 7 };
  const closed = { open: false };
  assert.equal(serverDownAt({ circuit: { open: true }, last: null }, 50), 50);
  assert.equal(serverDownAt({ circuit: closed, last }, 50), 7);
  for (const l of [null, { ...last, engine: "cloud" }, { ...last, status: "FORMATTED" }, { ...last, fallback: "busy" }, { ...last, fallback: null }])
    assert.equal(serverDownAt({ circuit: closed, last: l }, 50), 0);
});

test("server key: address, port, fingerprint and key; never the timeouts", () => {
  const f = { host: "a", port: 1, tls_pin_sha256: "", token: "", token_saved: true, connect_timeout_ms: 5 };
  assert.equal(serverKey(f), serverKey({ ...f, connect_timeout_ms: 9 }));
  for (const other of [{ host: "b" }, { port: 2 }, { tls_pin_sha256: "x" }, { token: "k" }, { token_saved: false }])
    assert.notEqual(serverKey(f), serverKey({ ...f, ...other }));
});

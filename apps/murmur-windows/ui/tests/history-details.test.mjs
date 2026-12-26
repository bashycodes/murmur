// Home's history Details panel (D131): rows from before the details were
// recorded show "Not recorded" and never throw. Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { detailRows, NOT_RECORDED, NOT_USED, shownText } from "../dist/lib/history-details.js";

const TS = new Date(2026, 10, 3, 14, 5).getTime();
const value = (rows, label) => rows.find(([k]) => k === label)?.[1];

test("an old row with the fields missing renders, unknowns as Not recorded", () => {
  // Shape of a row stored before D131 (and before route, lang, words).
  const rows = detailRows({ ts: TS, app: "notepad.exe", pasted: "Hello there." }, null, "en-US");
  assert.equal(value(rows, "Type"), "Dictation");
  assert.equal(value(rows, "App"), "notepad");
  assert.equal(value(rows, "Pasted"), "Yes");
  for (const label of [
    "Speech ran on",
    "Speech model",
    "AI cleanup model",
    "Cleanup level",
    "Style",
    "Language",
    "Words",
    "Audio length",
    "Processing time",
  ]) {
    assert.equal(value(rows, label), NOT_RECORDED, label);
  }
});

test("a bare row (only the time) still renders", () => {
  const rows = detailRows({ ts: TS }, null);
  assert.equal(value(rows, "App"), NOT_RECORDED);
  assert.equal(value(rows, "Pasted"), NOT_RECORDED);
});

test("a recorded row names everything", () => {
  const rows = detailRows(
    {
      ts: TS,
      app: "mail.exe",
      url: "mail.example.com",
      formatted: "Hi.",
      pasted: null,
      duration_ms: 2400,
      words: 1,
      lang: "en",
      stt_model: "example/speech-1",
      llm_model: "example/cleanup-2",
      level: "medium",
      style: "very_casual",
      total_ms: 512,
    },
    "OpenRouter",
  );
  assert.equal(value(rows, "App"), "mail (mail.example.com)");
  assert.equal(value(rows, "Speech ran on"), "OpenRouter");
  assert.equal(value(rows, "Speech model"), "example/speech-1");
  assert.equal(value(rows, "AI cleanup model"), "example/cleanup-2");
  assert.equal(value(rows, "Cleanup level"), "Medium");
  assert.equal(value(rows, "Style"), "Very casual");
  assert.equal(value(rows, "Audio length"), "2.4 s");
  assert.equal(value(rows, "Processing time"), "512 ms");
  assert.equal(value(rows, "Pasted"), "No");
});

test("no AI text on a recorded row: cleanup was not used; Command Mode kinds", () => {
  assert.equal(value(detailRows({ ts: TS, level: "light", formatted: null }, null), "AI cleanup model"), NOT_USED);
  // Cleaned, but no model named: unknown, not "not used" (same rule as Android).
  assert.equal(value(detailRows({ ts: TS, level: "light", formatted: "Hi." }, null), "AI cleanup model"), NOT_RECORDED);
  assert.equal(value(detailRows({ ts: TS, command: true, total_ms: 300 }, null), "Processing time"), undefined, "commands hide it");
  assert.equal(value(detailRows({ ts: TS, command: true, spoken: true }, null), "Type"), "Command Mode (read aloud)");
  assert.equal(value(detailRows({ ts: TS, command: true, transform: "Polish" }, null), "Type"), "Plugin: Polish");
});

test("the cleanup outcome names the model and how it went", () => {
  const row = (cleanup, llm_model, cleanup_label) =>
    value(detailRows({ ts: TS, level: "light", cleanup, llm_model, cleanup_label }, "This PC"), "AI cleanup model");
  assert.equal(row("server:formatted", "Example 1.5B", "AI cleaned"), "Example 1.5B · AI cleaned");
  assert.equal(
    row("server:llm_timeout", "Example 1.5B", "AI too slow, formatted text used"),
    "Example 1.5B · AI too slow, formatted text used",
  );
  assert.equal(row("server:llm_timeout", null, "AI too slow, formatted text used"), "the Murmur server · AI too slow, formatted text used");
  assert.equal(row("cloud:formatted", "m", null), "m");
});

test("a failed dictation says why, any other row shows its text (D246)", () => {
  assert.equal(shownText({ final_text: "", error: "It took too long." }), "Not transcribed. It took too long.");
  assert.equal(shownText({ final_text: "Hello.", error: null }), "Hello.");
  assert.equal(shownText({ final_text: "" }), "");
});

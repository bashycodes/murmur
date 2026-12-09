// Settings → AI cleanup (design: SettingsCleanup.dc.html). Markup only: the
// behaviour is in features/ai.ts, features/models.ts and features/openrouter.ts.
// The engine is chosen on Settings → Functions (D177); cloud cleanup goes to
// the Cloud provider (D78): OpenRouter, or the user's own server (D52).
// D138: the text on screen is always read; with cloud cleanup on, the cloud
// always gets the text around the cursor and the words on screen (never the
// app name).

import { advanced, group, heading, row, toggle } from "../../lib/markup.js";
import type { Page } from "../../lib/router.js";
import { browseButton, LLM_DOWNLOAD_ROW } from "../../features/models.js";
import { functionsLink } from "./functions.js";

export const settingsCleanupPage: Page = {
  id: "settings-cleanup",
  area: "settings",
  template: `
${heading(
  "AI cleanup",
  `Fixes punctuation, filler words and self-corrections. Tone per app is in <button type="button" class="lw-link" data-go="style">Style →</button>`,
)}
<section class="lw-section">
  <h3 class="fl-group-title">How much to change</h3>
  <div class="fl-group lw-pad">
    <div class="lw-seg" role="radiogroup" aria-label="Cleanup level" id="level_seg">
      <button type="button" role="radio" data-level="none">Rules only</button>
      <button type="button" role="radio" data-level="light">Light</button>
      <button type="button" role="radio" data-level="medium">Medium</button>
      <button type="button" role="radio" data-level="high">High</button>
    </div>
    <select id="cleanup_level" data-save="prefs" hidden>
      <option value="none">Rules only</option>
      <option value="light">Light</option>
      <option value="medium">Medium</option>
      <option value="high">High</option>
    </select>
    <div class="lw-level-text">
      <div class="fl-row-title" id="level_title"></div>
      <div class="fl-row-desc" id="level_desc"></div>
    </div>
    <div class="lw-samples" aria-label="Example">
      <div class="lw-sample"><div class="fl-overline">You said</div><div class="lw-sample-said">um so the meeting is on tuesday no wait thursday at 3 and uh bring the the slides</div></div>
      <div class="lw-sample"><div class="fl-overline">Pasted</div><div class="lw-sample-out" id="level_sample"></div></div>
    </div>
  </div>
</section>

${group(
  "",
  row(
    "Engine",
    `Which engine cleans your dictations, and which runs commands and plugins, is chosen on Functions. If it fails, you get the text with formatting rules only. <span id="or_cleanup_consent"></span>`,
    functionsLink,
  ),
)}
<ul id="ai_warnings" class="lw-warnings" role="status"></ul>

${group("", LLM_DOWNLOAD_ROW, `data-needs="local"`)}

<section class="lw-section" id="or_cleanup_group" data-needs="cloud">
  <h3 class="fl-group-title lw-title-badge" id="or_cleanup_title"><span id="or_cleanup_title_name">Cloud · OpenRouter</span> <button type="button" class="lw-link lw-link-sm" data-go="settings-openrouter">Change provider →</button></h3>
  <div class="fl-group" id="or_cleanup_box">
    ${row(
      `<code id="cu_model_name" class="lw-mono"></code>`,
      "The model on your own AI server. Pick another on the AI provider page.",
      `<button type="button" class="fl-btn fl-btn-secondary lw-btn-160" data-go="settings-openrouter">Change</button>`,
      `data-provider="custom"`,
    )}
    ${row(
      `<span id="or_cleanup_model_name"></span> <span id="or_cleanup_model_badges" class="pills"></span>`,
      `<span id="or_cleanup_model_desc"></span> <code id="or_cleanup_model_id" class="lw-mono"></code>`,
      `<button type="button" class="fl-btn fl-btn-secondary lw-btn-160" id="or_cleanup_change">Change</button>`,
      `data-provider="openrouter"`,
    )}
    ${row(
      "Prefer providers that are",
      "",
      `<select id="or_cleanup_sort" class="fl-select lw-w160">
        <option value="latency">Fastest</option>
        <option value="price">Cheapest</option>
        <option value="throughput">Highest throughput</option>
        <option value="">OpenRouter default</option>
      </select>`,
      `data-provider="openrouter"`,
    )}
    ${row(
      "Try it",
      `<span id="or_cleanup_test_out"></span> <span id="or_cleanup_state"></span> <span id="or_cleanup_msg"></span>`,
      `<button type="button" class="fl-btn fl-btn-secondary" id="or_cleanup_test">Test</button>`,
    )}
  </div>
</section>

${advanced(
  row(
    `<label for="llm_timeout_ms">Give up after</label>`,
    `Then you get the text with formatting rules only.<span class="lw-status-sub" id="cleanup_timeout_note" hidden></span>`,
    `<select id="llm_timeout_ms" class="fl-select lw-w160" data-save="prefs">
      <option value="1500">1.5 seconds</option>
      <option value="3000">3 seconds</option>
      <option value="5000">5 seconds</option>
      <option value="8000">8 seconds</option>
      <option value="15000">15 seconds</option>
    </select>`,
  ) +
    row(
      "Formatting rules first",
      "Off: the AI gets your words as heard.",
      toggle("spoken_cleanup", "Formatting rules first", `data-save="prefs"`),
      `id="rules_row"`,
    ) +
    row(
      "Model file",
      "Empty = the default model.",
      `<input id="llm_model_path" class="fl-input is-wide lw-mono-input" data-save="prefs" spellcheck="false" aria-label="AI cleanup model file" />${browseButton("llm_model_path")}`,
      `data-needs="local"`,
    ),
  `id="cleanup_advanced"`,
)}`,
};

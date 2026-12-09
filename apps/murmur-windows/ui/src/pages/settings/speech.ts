// Settings → Speech to text (design: SettingsSpeech.dc.html): a link to
// Functions, where its engine is chosen (D177), the model on
// this PC with its status chip (features/general.ts), cloud speech to
// text on OpenRouter or (D85) the LiteLLM proxy (features/openrouter.ts),
// and an Advanced fold with the model plumbing
// (Hebrew model, keep loaded, download source, other models, a folder of
// model files (features/model-folder.ts), model file).
// The server's model library is on Settings → Your server. Markup only.

import { advanced, group, heading, row, toggle } from "../../lib/markup.js";
import type { Page } from "../../lib/router.js";
import { functionsLink } from "./functions.js";
import { FOLDER_ROW } from "../../features/model-folder.js";
import { browseButton, DOWNLOAD_ROW, HEBREW_ROW, SOURCE_ROW } from "../../features/models.js";

export const settingsSpeechPage: Page = {
  id: "settings-speech",
  area: "settings",
  template: `
${heading("Speech to text", "Turns your voice into words on one engine. If it fails, nothing else is tried.")}
${group(
  "",
  row(
    "Engine",
    `Which engine turns your voice, and your meetings, into words is chosen on Functions. <ul id="dev_warnings" class="lw-warnings"></ul>`,
    functionsLink,
  ),
)}

${group(
  "",
  row(
    `<label for="asr_engine">This PC model</label>`,
    `Parakeet is English only; Whisper speaks many languages.<span class="lw-status-sub"><span id="model_status"></span></span>`,
    `<select id="asr_engine" class="fl-select lw-model-select" data-save="prefs">
      <option value="parakeet">Parakeet · English, fastest</option>
      <option value="whisper">Whisper · many languages</option>
    </select>
    <span class="fl-badge fl-badge-light" id="pc_model_chip" hidden></span>
    <button type="button" class="fl-btn fl-btn-secondary" id="pc_model_dl" hidden>Download…</button>`,
    `id="pc_model_row"`,
  ),
  `data-needs="local"`,
)}

<section class="lw-section" id="or_stt_group" data-needs="cloud">
  <h3 class="fl-group-title lw-title-badge"><span id="or_stt_provider_name">Cloud · OpenRouter</span> <span class="fl-badge fl-badge-light" id="or_stt_used_badge">Used only when chosen on Functions</span> <button type="button" class="lw-link lw-link-sm" data-go="settings-openrouter">Change provider →</button></h3>
  <div class="fl-group" id="or_stt_box">
    ${row(
      `<span id="or_stt_model_name"></span> <span id="or_stt_model_badges" class="pills"></span>`,
      `<span id="or_stt_model_desc"></span> <code id="or_stt_model_id" class="lw-mono"></code>`,
      `<button type="button" class="fl-btn fl-btn-secondary lw-btn-160" id="or_stt_change">Change</button>`,
      `data-stt-provider="openrouter"`,
    )}
    ${row(
      `<code id="cu_stt_model_name" class="lw-mono"></code>`,
      `Speech model on your own AI server at <span id="cu_stt_host" class="lw-mono"></span>. Pick another on the AI provider page.`,
      "",
      `data-stt-provider="custom" hidden`,
    )}
    ${row("Language", "", `<input id="or_stt_language" class="fl-input lw-w160" spellcheck="false" placeholder="Automatic" aria-label="Language (empty = Automatic)" />`, `data-stt-provider="openrouter"`)}
    ${row(
      "Speech path",
      "A chat model with audio input may paraphrase.",
      `<select id="or_stt_path" class="fl-select is-wide">
        <option value="auto">Auto (from the catalogue)</option>
        <option value="transcriptions">Transcription endpoint</option>
        <option value="chat_audio">Chat model with audio input</option>
      </select>`,
      `data-stt-provider="openrouter"`,
    )}
    ${row(
      "Send dictionary words",
      "Helps it spell names your way.",
      toggle("or_stt_send_dictionary", "Send dictionary words"),
      `data-stt-provider="openrouter"`,
    )}
    ${row(
      "Try it",
      `<span id="or_stt_consent"></span> <span id="or_stt_test_out"></span> <span id="or_stt_status"></span>`,
      `<button type="button" class="fl-btn fl-btn-secondary" id="or_stt_test">Test</button>`,
    )}
  </div>
</section>

${advanced(
  HEBREW_ROW +
    row(
      "Keep model loaded",
      "Ready at once when you switch to this PC, uses more memory.",
      toggle("dev_keep_local_warm", "Keep model loaded", `data-save="dev"`),
      `data-needs="remote"`,
    ) +
    SOURCE_ROW +
    DOWNLOAD_ROW +
    FOLDER_ROW +
    row(
      "Model file",
      `Empty = the default. Your models folder: <code class="lw-mono" data-models-dir></code>`,
      `<input id="model_path" class="fl-input is-wide lw-mono-input" data-save="prefs" spellcheck="false" aria-label="Whisper model file" />${browseButton("model_path")}`,
      `data-engine="whisper"`,
    ) +
    row(
      "Model folder",
      `Empty = the default. Your models folder: <code class="lw-mono" data-models-dir></code>`,
      `<input id="parakeet_model_dir" class="fl-input is-wide lw-mono-input" data-save="prefs" spellcheck="false" aria-label="Parakeet model folder" />${browseButton("parakeet_model_dir")}`,
      `data-engine="parakeet"`,
    ),
  `id="stt_advanced" data-needs="local"`,
)}`,
};

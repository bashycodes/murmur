// Settings → Engines (D167, D194): where Murmur's functions can run, a
// compact list with each engine's status badge (features/engine-cards.ts).
// A row opens the engine's sub-page, where it is set up once: this PC's
// models (here), your server's address and token (server.ts, with
// SERVER_SETUP), your own AI server's address and key (here), the
// OpenRouter key (openrouter.ts, with OPENROUTER_SETUP). The fields keep
// their ids: features/engines.ts wires the server form,
// features/openrouter.ts the own AI server and OpenRouter. Which engine
// each function uses stays on that function's page. The Cloud provider
// switch (D78: AI cleanup, Translate, Summaries and speech share one) sits
// above the list; features/openrouter.ts saves it. Markup only.

import { ICON } from "../../lib/icons.js";
import { advanced, crumbs, heading, linkRow, row } from "../../lib/markup.js";
import type { Page } from "../../lib/router.js";
import { extLink, SERVER_HELP } from "../../features/models.js";
import { OWN_AI_SERVER } from "../../lib/provider-names.js";

const err = (field: string): string => `<small class="field-err" data-err="${field}"></small>`;

/** A preset timeout list; features/engines.ts adds the saved value when it is not a preset. */
const choice = (id: string, label: string, opts: [number, string][]): string =>
  `<select id="dev_${id}" class="fl-select lw-w160" data-dev-field aria-label="${label}">${opts
    .map(([v, t]) => `<option value="${v}">${t}</option>`)
    .join("")}</select>`;

/** A status badge that screen readers announce when it changes. */
const badge = (id: string): string =>
  `<span class="fl-badge fl-badge-light" id="engine_badge_${id}" role="status" aria-live="polite"></span>`;

/** One engine's setup: a titled group of its rows (its badge is on its Engines row). */
const card = (name: string, rows: string): string =>
  `<section class="lw-section"><h3 class="fl-group-title">${name}</h3><div class="fl-group">${rows}</div></section>`;

/** An engine's sub-page under Engines. */
export const enginePage = (id: string, title: string, body: string, intro = ""): Page => ({
  id,
  area: "settings",
  parent: "settings-engines",
  template: `
${crumbs([["settings-engines", "Engines"]], title, intro)}
${body}`,
});

/** A model on this PC: its line, badge and where it is managed. */
const localModel = (id: string, title: string, page: string): string =>
  row(
    title,
    `<span id="engine_${id}_text"></span>`,
    `${badge(id)}<button type="button" class="lw-link" data-go="${page}" aria-label="Manage ${title.toLowerCase()}s">Manage models →</button>`,
  );

/** Your server's address, token and fingerprint, Save and Tests, timeouts (Engines › Your server). */
export const SERVER_SETUP = `
${card(
  "Connection",
  row(
    `<label for="dev_host">Address</label>`,
    `murmur-server on a computer you own. Name or IP address, e.g. homeserver. Start with https:// when your server has a certificate: then audio, text and the access token cross the network encrypted. ${extLink(SERVER_HELP, "Set up a server →")} ${err("host")}${err("port")}`,
    `<input id="dev_host" class="fl-input lw-w220" data-dev-field spellcheck="false" placeholder="100.64.0.10 or https://mybox" />
     <input id="dev_port" class="fl-input lw-w72" data-dev-field type="number" min="1" max="65535" aria-label="Port" />`,
  ) +
    row(
      `<label for="dev_token">Access token</label>`,
      `From <code>murmur-server gen-token</code>. Stored encrypted for your Windows account; never logged. ${err("token")}`,
      `<input id="dev_token" class="fl-input lw-w180" data-dev-field type="password" autocomplete="off" spellcheck="false" placeholder="from murmur-server gen-token" />
       <button type="button" class="fl-btn fl-btn-secondary" id="dev_token_paste">Paste</button>
       <span class="lw-row-extra">
         <button type="button" class="fl-btn fl-btn-ghost fl-btn-sm" id="dev_token_show">Show</button>
         <button type="button" class="fl-btn fl-btn-ghost fl-btn-sm" id="dev_token_clear">Clear</button>
       </span>`,
    ) +
    row(
      `<label for="dev_tls_pin_sha256">Certificate fingerprint</label>`,
      `Optional. Pins this exact server. ${err("tls_pin_sha256")}`,
      `<input id="dev_tls_pin_sha256" class="fl-input lw-w300 lw-mono-input" data-dev-field spellcheck="false" placeholder="SHA-256" />`,
      `id="dev_pin_row"`,
    ),
)}
<div class="lw-actions lw-actions-tight">
  <button type="button" id="dev_save" class="fl-btn fl-btn-primary">Save</button>
  <button type="button" id="dev_test_conn" class="fl-btn fl-btn-outline">Test connection</button>
  <button type="button" id="srv_test_dictation" class="fl-btn fl-btn-outline">Test a dictation</button>
  <span id="dev_status" class="lw-status"></span>
</div>
<div id="dev_test" class="lw-result" role="status" hidden>
  <span class="lw-dot"></span><span class="lw-result-text" id="dev_test_text"></span>
</div>
${advanced(
  row(
    "Give up connecting after",
    `Then the dictation fails with a message. ${err("connect_timeout_ms")}`,
    choice("connect_timeout_ms", "Give up connecting after", [
      [500, "0.5 seconds"],
      [800, "0.8 seconds"],
      [1500, "1.5 seconds"],
      [3000, "3 seconds"],
      [5000, "5 seconds"],
    ]),
  ) +
    row(
      "Wait for an answer up to",
      `Grows with the length of the dictation. ${err("commit_timeout_base_ms")}`,
      choice("commit_timeout_base_ms", "Wait for an answer up to", [
        [2000, "2 seconds"],
        [3000, "3 seconds"],
        [4000, "4 seconds"],
        [8000, "8 seconds"],
        [15000, "15 seconds"],
      ]),
    ),
)}`;

/** The OpenRouter key and its credit (Engines › OpenRouter). */
export const OPENROUTER_SETUP = `
${card(
  "Key",
  row(
    `<span id="or_key_state" class="lw-key-state">No key saved</span>`,
    "Saved in Windows Credential Manager. Never written to settings files or logs; only ever sent to openrouter.ai.",
    `<span class="lw-key-saved" id="or_key_saved_ctl" hidden>
       <button type="button" class="fl-btn fl-btn-ghost" id="or_key_clear">Remove</button>
       <button type="button" class="fl-btn fl-btn-secondary" id="or_key_check">Test connection</button>
     </span>`,
  ) +
    row(
      `<label for="or_key" id="or_key_label">Paste a key</label>`,
      `From ${extLink("https://openrouter.ai/settings/keys", "openrouter.ai → Keys")}. Set a credit limit on the key.`,
      `<input id="or_key" class="fl-input lw-w220 lw-mono-input" type="password" autocomplete="off" spellcheck="false" placeholder="sk-or-v1-…" />
       <button type="button" class="fl-btn fl-btn-secondary" id="or_key_paste">Paste</button>
       <button type="button" class="fl-btn fl-btn-primary" id="or_key_save">Save</button>`,
      `id="or_key_entry"`,
    ) +
    row(
      "Credit",
      `<span id="or_key_info" hidden></span><span id="or_key_warn" class="hint warn" hidden> This key has no credit limit; OpenRouter recommends setting one.</span> <span id="or_key_status"></span>`,
      `<span class="fl-badge fl-badge-light" id="or_key_badge">Not checked</span>`,
      `id="or_credit_row"`,
    ),
)}`;

const value = (id: string): string => `<span class="lw-link-value">${badge(id)}</span>`;

export const settingsEnginesPage: Page = {
  id: "settings-engines",
  area: "settings",
  template: `
${heading(
  "Engines",
  "Where speech to text, AI cleanup and the other functions can run. Set each one up here once; each function's page picks the engine it uses.",
)}
<section class="lw-section" data-needs="cloud">
  <h3 class="fl-group-title">Cloud provider</h3>
  <div class="fl-group lw-pad">
    <div class="lw-seg" role="radiogroup" aria-label="AI provider" id="cloud_provider_seg">
      <button type="button" role="radio" data-cloud-provider="custom">Your own AI server</button>
      <button type="button" role="radio" data-cloud-provider="openrouter">OpenRouter</button>
    </div>
    <p class="fl-row-desc" id="cloud_provider_desc"></p>
    <p class="fl-row-desc" id="cloud_provider_offers"></p>
  </div>
</section>
<div class="fl-list lw-section">${
    linkRow("settings-engine-pc", ICON.system, "This PC", value("pc"), `id="engine_row_pc" data-needs="local"`) +
    linkRow("settings-server", ICON.server, "Your server", value("server"), `id="engine_row_server" data-needs="remote"`) +
    linkRow("settings-own-ai", ICON.chip, OWN_AI_SERVER, value("own_ai"), `id="engine_row_own_ai" data-needs="cloud"`) +
    linkRow("settings-openrouter", ICON.cloud, "OpenRouter", value("openrouter"), `id="engine_row_openrouter"`)
  }</div>`,
};

/** Engines › This PC: its speech and AI models, managed on their functions' pages. */
export const settingsEnginePcPage: Page = enginePage(
  "settings-engine-pc",
  "This PC",
  card("Models", localModel("device_speech", "Speech model", "settings-speech") + localModel("device_ai", "AI model", "settings-cleanup")),
  "Models that run on this PC: private, and they work offline.",
);

/** Engines › Own AI server: its address, key and Test; its models and privacy (openrouter.ts) join it. */
export const ownAiSetup = (more: string): Page =>
  enginePage(
    "settings-own-ai",
    OWN_AI_SERVER,
    `
${card(
  "Connection",
  row(
    "Address",
    `Any OpenAI-compatible server, such as LiteLLM. We add <code class="lw-mono">/v1</code> if you leave it off. <span id="cu_url_norm" class="hint lw-mono"></span>`,
    `<input id="cu_base_url" class="fl-input lw-w220 lw-mono-input" spellcheck="false" autocomplete="off" placeholder="http://192.168.1.20:4000" aria-label="AI server address" />`,
  ) +
    row(
      "API key",
      `<span id="cu_key_state" class="lw-key-state">No key saved</span> Optional. Saved in Windows Credential Manager, sent only to this address.`,
      `<span id="cu_key_saved_ctl" hidden><button type="button" class="fl-btn fl-btn-ghost" id="cu_key_clear">Remove</button></span>
       <span id="cu_key_entry"><input id="cu_key" class="fl-input lw-w160 lw-mono-input" type="password" autocomplete="off" spellcheck="false" placeholder="sk-…" aria-label="API key (optional)" />
       <button type="button" class="fl-btn fl-btn-primary" id="cu_key_save">Save</button></span>`,
    ) +
    row(
      "Connection",
      `<span id="cu_test_out"></span>`,
      `<button type="button" class="fl-btn fl-btn-secondary" id="cu_test">Test connection</button>`,
    ) +
    `<div class="fl-callout fl-callout-peach" id="cu_http_warn" hidden><div class="fl-grow"><div class="fl-callout-body">This address starts with http, so your key and your words cross the network unencrypted. Use https if your AI server supports it.</div></div></div>`,
)}
${more}`,
    "Any OpenAI-compatible server you run, such as a LiteLLM proxy.",
  );

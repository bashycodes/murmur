// Settings → Read aloud: how Command Mode reads a selection to you.
// Fields: features/general.ts (prefs).

import { group, heading, row, select } from "../../lib/markup.js";
import { PROVIDER_PAGE } from "../../lib/provider-names.js";
import type { Page } from "../../lib/router.js";

export const settingsReadAloudPage: Page = {
  id: "settings-read-aloud",
  area: "settings",
  template: `
${heading("Read aloud", "Select text, hold Command Mode and say \"read this to me\".")}
${group(
  "",
  row(
    "Reading speed",
    "How fast the selection is read.",
    select("read_aloud_speed", [
      ["0.5", "0.5×"],
      ["0.75", "0.75×"],
      ["1", "1× (normal)"],
      ["1.25", "1.25×"],
      ["1.5", "1.5×"],
      ["1.75", "1.75×"],
      ["2", "2×"],
    ]),
  ) +
    row(
      "Voice",
      "Automatic reads with the Speech model below when it is set, else with your server's voice when it has one, else with a voice for the selection's language on this PC. A server voice you pick here wins over the Speech model. The one it picks is the only one used: if it fails, the reading stops and says why. Text the server's voice can't read, such as Hebrew, is read on this PC.",
      `<select id="read_aloud_voice" class="fl-select is-wide" data-save="prefs" aria-label="Voice"><option value="">Automatic</option></select>`,
    ),
)}
${group(
  "Your own AI server",
  row(
    "Speech model",
    `Optional: read aloud with a voice from your own AI server <span style="white-space:nowrap">(<button type="button" class="lw-link" data-go="settings-openrouter">${PROVIDER_PAGE}</button>).</span> Used unless Voice is one of your server's voices. Empty = no own AI server voice. If it fails, the reading stops and says why.`,
    `<input id="read_aloud_server_model" class="fl-input lw-w220 lw-mono-input" data-save="prefs" spellcheck="false" autocomplete="off" placeholder="tts-1" aria-label="Own AI server speech model" />`,
  ) +
    row(
      "Server voice",
      "A voice that model offers. Empty = the server's default.",
      `<input id="read_aloud_server_voice" class="fl-input lw-w220 lw-mono-input" data-save="prefs" spellcheck="false" autocomplete="off" placeholder="alloy" aria-label="Own AI server voice" />`,
    ),
)}`,
};

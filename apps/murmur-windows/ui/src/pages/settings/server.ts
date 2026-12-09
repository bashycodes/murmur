// Settings → Your server (design: SettingsServer.dc.html): its users and
// keys and the models in its library (features/models.ts). The connection
// (address, token, fingerprint) is on Settings → Engines.
// Markup only.

import { group, heading, row } from "../../lib/markup.js";
import { setUpInEngines } from "./engines.js";
import type { Page } from "../../lib/router.js";
import { extLink, SERVER_HELP, SERVER_MODELS_GROUP } from "../../features/models.js";

export const settingsServerPage: Page = {
  id: "settings-server",
  area: "settings",
  template: `
${heading(
  "Your server",
  `Run murmur-server on a faster computer you own, at home or on a VPN like Tailscale, and this PC sends it the audio. It keeps nothing, and nothing goes to a third party. ${extLink(SERVER_HELP, "Set up a server →")}`,
)}
${group(
  "Connection",
  setUpInEngines("Address, token and fingerprint", "Saved and tested on the Engines page."),
)}
${group(
  "Users & keys",
  row(
    "Keys for people and devices",
    `This app's key is an admin key, so you can give each person or device its own key and revoke it. <span id="srv_keys_who"></span>`,
    `<button type="button" class="fl-btn fl-btn-outline" data-go="settings-keys">Manage keys</button>`,
  ),
  `id="srv_keys" hidden`,
)}
${SERVER_MODELS_GROUP}`,
};

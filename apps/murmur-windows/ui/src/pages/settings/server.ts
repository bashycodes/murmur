// Engines › Your server (design: SettingsServer.dc.html; a sub-page of
// Engines since D194): the connection (address, token, fingerprint, Save
// and Tests: SERVER_SETUP, features/engines.ts), its users and keys (D39:
// admin keys only, Engines › Your server › Users & keys) and the models in
// its library (features/models.ts). Markup only.

import { group, row } from "../../lib/markup.js";
import { enginePage, SERVER_SETUP } from "./engines.js";
import type { Page } from "../../lib/router.js";
import { extLink, SERVER_HELP, SERVER_MODELS_GROUP } from "../../features/models.js";

export const settingsServerPage: Page = enginePage(
  "settings-server",
  "Your server",
  `${SERVER_SETUP}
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
  `Run murmur-server on a faster computer you own, at home or on a VPN like Tailscale, and this PC sends it the audio. It keeps nothing, and nothing goes to a third party. ${extLink(SERVER_HELP, "Set up a server →")}`,
);

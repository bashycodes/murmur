// Engines › Murmur server (design: SettingsServer.dc.html; a sub-page of
// Engines since D194): the connection (address, token, fingerprint, Save
// and Tests: SERVER_SETUP, features/engines.ts), its users and keys (D39:
// admin keys only, Engines › Murmur server › Users & keys) and the models in
// its library (features/models.ts). Markup only.

import { group, row } from "../../lib/markup.js";
import { enginePage, SERVER_SETUP } from "./engines.js";
import type { Page } from "../../lib/router.js";
import { extLink, SERVER_HELP, SERVER_MODELS_GROUP } from "../../features/models.js";

export const settingsServerPage: Page = enginePage(
  "settings-server",
  "Murmur server",
  `${SERVER_SETUP}
${group(
  "Organization",
  row(
    "Set up with my organization",
    "Sets the server, engines and speech model for you.",
    `<button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" data-run-setup="org">Set up</button>`,
    `id="org_setup"`,
  ) +
    row(
      "Reset to organization defaults",
      `<span id="org_name"></span>`,
      `<button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" data-run-setup="reset">Reset</button>`,
      `id="org_reset" hidden`,
    ),
)}
${group(
  "Users & keys",
  row(
    "Keys for people and devices",
    `Give each person or device its own key. <span id="srv_keys_who"></span>`,
    `<button type="button" class="fl-btn fl-btn-outline" data-go="settings-keys">Manage keys</button>`,
  ),
  `id="srv_keys" hidden`,
)}
${SERVER_MODELS_GROUP}`,
  `murmur-server on a computer you own. ${extLink(SERVER_HELP, "Set up a server →")}`,
);

// Settings → Read aloud: how Command Mode reads a selection to you. Its
// engine and voice are chosen on Settings → Functions (D177).
// Fields: features/general.ts (prefs).

import { group, heading, row, select } from "../../lib/markup.js";
import type { Page } from "../../lib/router.js";
import { functionsLink } from "./functions.js";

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
  ) + row("Engine and voice", "Chosen on Functions. If the engine fails, the reading stops and says why.", functionsLink),
)}`,
};

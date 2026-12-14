// The sidebar's main pages and the Settings dialog's sub-navigation (pure
// data, so tests can read it without a DOM).

import { ICON } from "./lib/icons.js";
import { NOTETAKER_ENABLED } from "./pages/notetaker.js";

export interface NavItem {
  page?: string;
  label: string;
  icon: string;
  /** Element id (for pages shown only in some builds). */
  id?: string;
  /** Id of a count badge filled by the page. */
  badge?: string;
  /** Not built yet: a "Later" badge (disabled unless it has a page). */
  later?: boolean;
  /** Shipped but new: a "Beta" badge (D136). */
  beta?: boolean;
}

export const MAIN_NAV: NavItem[] = [
  { page: "home", label: "Dictation", icon: ICON.dictation },
  NOTETAKER_ENABLED
    ? { page: "meetings", label: "Meetings", icon: ICON.notetaker, beta: true }
    : { page: "notetaker", label: "Notetaker", icon: ICON.notetaker, later: true },
  { page: "insights", label: "Insights", icon: ICON.insights },
  { page: "dictionary", label: "Dictionary", icon: ICON.dictionary, badge: "sugg_badge" },
  { page: "snippets", label: "Snippets", icon: ICON.snippets },
  { page: "style", label: "Style", icon: ICON.style },
  { page: "plugins", label: "Plugins", icon: ICON.plugins },
  { page: "scratchpad", label: "Notes", icon: "M5 4h14v16H5zM8.5 9h7M8.5 13h4" },
];

export const SETTINGS_NAV: [string, NavItem[], string?][] = [
  [
    "Settings",
    [
      { page: "settings-dictation", label: "Dictation", icon: ICON.dictation },
      { page: "settings-shortcuts", label: "Shortcuts", icon: ICON.keyboard },
      { page: "settings-read-aloud", label: "Read aloud", icon: ICON.readAloud },
      { page: "settings-app", label: "Appearance and app", icon: ICON.system },
      { page: "settings-privacy", label: "Data and privacy", icon: ICON.privacy },
      { page: "settings-apps", label: "Apps", icon: ICON.apps },
    ],
  ],
  [
    // D194: the engines and what runs on them; their sub-pages hold the rest
    // (Speech to text, AI cleanup, Murmur server, Users & keys, OpenRouter).
    "Engines & functions",
    [
      { page: "settings-engines", label: "Engines", icon: ICON.chip, badge: "or_badge" },
      { page: "settings-functions", label: "Functions", icon: ICON.general },
    ],
  ],
];

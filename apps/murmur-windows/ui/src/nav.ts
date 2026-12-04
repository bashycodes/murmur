// The sidebar's main pages and the Settings dialog's sub-navigation (pure
// data, so tests can read it without a DOM).

import { ICON } from "./lib/icons.js";
import { PROVIDER_PAGE } from "./lib/provider-names.js";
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
  { page: "transforms", label: "Transforms", icon: ICON.cleanup },
  { page: "scratchpad", label: "Scratchpad", icon: "M5 4h14v16H5zM8.5 9h7M8.5 13h4" },
];

export const SETTINGS_NAV: [string, NavItem[], string?][] = [
  [
    "Settings",
    [
      { page: "settings-dictation", label: "Dictation", icon: ICON.notetaker },
      { page: "settings-shortcuts", label: "Shortcuts", icon: ICON.general },
      { page: "settings-read-aloud", label: "Read aloud", icon: "M4 9h4l5-4v14l-5-4H4zM16 9a4 4 0 0 1 0 6M19 6a8 8 0 0 1 0 12" },
      { page: "settings-app", label: "Appearance and app", icon: ICON.system },
      { page: "settings-privacy", label: "Data and privacy", icon: ICON.privacy },
    ],
  ],
  [
    "Models",
    [
      { page: "settings-speech", label: "Speech to text", icon: ICON.dictation },
      { page: "settings-cleanup", label: "AI cleanup", icon: ICON.cleanup },
    ],
  ],
  [
    "Connections",
    [
      { page: "settings-server", label: "Your server", icon: ICON.server, id: "tab_server" },
      // D39: only when this app's server token is an admin key.
      { page: "settings-keys", label: "Users & keys", icon: ICON.keys, id: "tab_keys" },
      { page: "settings-openrouter", label: PROVIDER_PAGE, icon: ICON.cloud, id: "tab_openrouter", badge: "or_badge" },
    ],
    "nav_connections",
  ],
  ["Developer", [{ page: "settings-developer", label: "Developer", icon: ICON.developer, id: "tab_developer" }], "nav_developer"],
];

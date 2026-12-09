// Settings → Engines: the badge each engine card shows. Pure, so `npm test`
// checks it on the built dist.

export type BadgeKind = "success" | "warning" | "destructive" | "light";
export type Badge = [string, BadgeKind];

/** A connection engine (own AI server, OpenRouter): not set up wins, then
 *  the last Test (`null` = not tested since it was set up or changed). */
export function engineBadge(setUp: boolean, test: boolean | null): Badge {
  if (!setUp) return ["Not set up", "light"];
  if (test === null) return ["Not tested", "light"];
  return test ? ["Connected", "success"] : ["Error", "destructive"];
}

/** A model on this PC (speech `ModelStatus` or AI `LlmStatus` state). */
export function localModelBadge(state: string): Badge {
  switch (state) {
    case "ready":
      return ["Loaded", "success"];
    case "idle":
      return ["Installed", "light"];
    case "loading":
      return ["Loading", "light"];
    case "off":
      return ["Off", "light"];
    case "missing":
      return ["Not installed", "warning"];
    default:
      return ["Error", "destructive"];
  }
}

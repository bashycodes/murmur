// Settings → Engines: the badge each engine card shows. Pure, so `npm test`
// checks it on the built dist.

export type BadgeKind = "success" | "warning" | "destructive" | "light";
export type Badge = [string, BadgeKind];

/** A connection engine (own AI server, OpenRouter): not set up wins, then
 *  the last Test (`null` = not tested since it was set up or changed). */
export function engineBadge(setUp: boolean, test: boolean | null, edits?: boolean | null): Badge {
  if (!setUp) return ["Not set up", "light"];
  // `edits`: unsaved edits, their Test result (null = not tested yet).
  if (edits === false) return ["Test failed", "destructive"];
  if (edits === true) return ["Test passed", "success"];
  if (test === null) return ["Not tested", "light"];
  // Edited, not tested: the result is the saved settings', not the fields'.
  if (test && edits === null) return ["Saved settings: connected", "success"];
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

/** An engine's name in Settings → Functions' dropdowns (D177). */
export function engineLabel(e: string): string {
  return ({ device: "This PC", server: "Your server", own_ai: "Your own AI server", openrouter: "OpenRouter" } as Record<string, string>)[e] ?? e;
}

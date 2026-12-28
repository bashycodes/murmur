// Setup's "Polish what you say?" step: the "Murmur server" choice (D36 server
// cleanup), which option carries "Recommended", which one starts selected,
// and the cleanup order a choice saves. Pure, so `npm test` runs it on the
// built dist without a page.

import type { CleanupEngine, CloudProvider, Engine } from "./types.js";

/** `cloud` is OpenRouter; `own` the user's own AI server (D121). */
export type SetupCleanup = "rules" | "pc" | "server" | "cloud" | "own";

/** What setup knows about the user's server. */
export interface ServerFacts {
  /** This build talks to servers (`caps.remote`). */
  build: boolean;
  /** An address is saved (step 2, `hasServer`). */
  saved: boolean;
  /** The server can clean text (`CleanupStatus.server_llm`; null = not known yet). */
  llm: boolean | null | undefined;
}

/** How the "Murmur server" option shows: hidden, or disabled with the reason, or usable. */
export interface ServerOption {
  hidden: boolean;
  disabled: boolean;
  /** Under the title instead of the usual description (empty = the usual one). */
  reason: string;
}

export function serverOption(s: ServerFacts): ServerOption {
  if (!s.build) return { hidden: true, disabled: true, reason: "" };
  if (!s.saved) return { hidden: false, disabled: true, reason: "Set up the Murmur server in step 2 first (Back), or later in Settings." };
  if (s.llm === false) return { hidden: false, disabled: false, reason: "The Murmur server has no AI cleanup model yet." };
  return { hidden: false, disabled: false, reason: "" };
}

/**
 * The option setup recommends: the Murmur server when one is saved and not known to
 * lack a cleanup model (the server's answer is only known once the app has
 * talked to it), else this PC when the build has local cleanup and the
 * machine-class table picks a cleanup model for it (`pcFits`, D117: below
 * 8 GB RAM it picks none, so nothing is recommended).
 */
export function recommendedCleanup(s: ServerFacts, hasPc: boolean, pcFits = true): SetupCleanup | null {
  if (s.build && s.saved && s.llm !== false) return "server";
  if (hasPc && pcFits) return "pc";
  return null;
}

/**
 * The option step 4 starts on. A fresh install (setup never finished) starts
 * on the machine-class table's pick (D117): This PC when the build has local
 * cleanup and the table picks a cleanup model for it (8 GB RAM, or RAM not
 * known yet), else Rules only. A server or Cloud the settings already turn on
 * stays, and so does every saved choice on a re-run.
 */
export function startCleanup(saved: SetupCleanup, onboarded: boolean, hasPc: boolean, pcFits: boolean): SetupCleanup {
  if (onboarded || saved === "server" || saved === "cloud" || saved === "own") return saved;
  return hasPc && pcFits ? "pc" : "rules";
}

/** The AI cleanup strength when none is set (a fresh install, or AI turned on from "none"). */
export const DEFAULT_LEVEL = "medium";

/** The level setup saves when it turns AI cleanup on: the saved strength, else {@link DEFAULT_LEVEL}. */
export function levelWhenOn(saved: string): string {
  return saved === "none" ? DEFAULT_LEVEL : saved;
}

/** What the saved settings say about cleanup, for the option selected when the step opens. */
export interface SavedCleanup {
  cloudAllow: boolean;
  /** AI cleanup's cloud engine behind `cloudAllow` (D121: `custom` is the `own` option). */
  provider?: CloudProvider;
  /** The cleanup level is not "none" (Rules only). */
  aiLevel: boolean;
  /** This PC's switch (the `llm_enabled` pref). */
  llmEnabled: boolean;
  /** The D36 cleanup order. */
  engines: CleanupEngine[];
  /** AI cleanup's engine on Settings → Functions (null: off; undefined: the old lists decide). */
  chosen?: Engine | null;
}

/**
 * The option selected when the step opens: Cloud (OpenRouter) or your own
 * AI server when the cloud cleaner is on, Rules when
 * the level has no AI, else whichever of this PC and the Murmur server comes first
 * in the cleanup order and is on (the server only when one is saved).
 * An engine chosen on Functions wins over the old lists, off too (D253).
 */
export function initialCleanup(saved: SavedCleanup, serverSaved: boolean): SetupCleanup {
  if (saved.chosen !== undefined) {
    if (!saved.aiLevel || !saved.chosen) return "rules";
    if (saved.chosen === "device") return saved.llmEnabled ? "pc" : "rules";
    return ({ server: "server", own_ai: "own", openrouter: "cloud" } as const)[saved.chosen];
  }
  if (saved.cloudAllow) return saved.provider === "custom" ? "own" : "cloud";
  if (!saved.aiLevel) return "rules";
  for (const e of saved.engines) {
    if (e.route === "local" && saved.llmEnabled) return "pc";
    if (e.route === "server" && e.enabled && serverSaved) return "server";
  }
  return "rules";
}

/**
 * The cleanup order a setup choice saves, or null when it stays as it is.
 * Murmur server: its switch on and first, so it cleans before this PC (which
 * stays a backup when it is on). This PC: ahead of the Murmur server again if the
 * server was first. Rules, Cloud and the AI server keep the order (they
 * save their own).
 */
export function enginesFor(choice: SetupCleanup, list: CleanupEngine[]): CleanupEngine[] | null {
  if (choice === "server") {
    const next: CleanupEngine[] = [
      { route: "server", enabled: true },
      ...list.filter((x) => x.route !== "server").map((x) => ({ ...x })),
    ];
    return same(next, list) ? null : next;
  }
  if (choice === "pc") {
    const li = list.findIndex((e) => e.route === "local");
    const si = list.findIndex((e) => e.route === "server");
    if (li < 0 || si < 0 || li < si) return null;
    const next = list.map((e) => ({ ...e }));
    const [local] = next.splice(li, 1);
    next.splice(si, 0, local);
    return next;
  }
  return null;
}

/** A cloud engine, as setup's Cloud or AI server option sees it. */
export interface CloudFacts {
  provider: "openrouter" | "custom";
  /** An OpenRouter key is saved. */
  keySet: boolean;
  /** LiteLLM: the saved address and model. */
  baseUrl: string;
  model: string;
}

/**
 * Why Cloud cleanup would be on but skipped (null = ready to clean): setup
 * asks only for consent; the key or the address is added under Settings → Engines.
 * Shown with the option, so the fallback to the next cleaner is not silent.
 */
export function cloudMissingLine(c: CloudFacts): string | null {
  if (c.provider === "custom") {
    return c.baseUrl.trim() && c.model.trim() ? null : "Needs the AI server's address.";
  }
  return c.keySet ? null : "Needs an OpenRouter key.";
}

function same(a: CleanupEngine[], b: CleanupEngine[]): boolean {
  return a.length === b.length && a.every((e, i) => e.route === b[i].route && e.enabled === b[i].enabled);
}

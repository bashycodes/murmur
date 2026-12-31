// D96, D198: what the cloud route is called, from the saved provider:
// "OpenRouter", or "AI server" for the OpenAI-compatible path (D52, wire
// "custom", e.g. a LiteLLM proxy); "Murmur server" is murmur-server. D200:
// each function picks one of the two on Settings → Functions.
// Pure, so `npm test` runs it on the built dist without a page.

import type { CloudProvider, OrView, Purpose } from "./types.js";

export const OWN_AI_SERVER = "AI server";
export const OWN_AI_SERVER_FULL = "AI server (OpenAI-compatible)";
const OWN_IN_SENTENCE = "the AI server";

const isOwn = (p: CloudProvider | undefined): boolean => p === "custom";

/** The cloud engine speech (default) or AI cleanup runs on (D200); OpenRouter when unknown. */
export function providerOf(or: OrView | null | undefined, purpose: Purpose = "stt"): CloudProvider {
  return (purpose === "stt" ? or?.stt.provider : or?.cleanup.provider) ?? "openrouter";
}

/** The cloud route's short name (Insights, Meetings, history): "OpenRouter" / "AI server". */
export function cloudShortName(p: CloudProvider | undefined): string {
  return isOwn(p) ? OWN_AI_SERVER : "OpenRouter";
}

/** The cloud route's title in an engine list or a card heading. */
export function cloudRouteTitle(p: CloudProvider | undefined): string {
  return isOwn(p) ? OWN_AI_SERVER : "OpenRouter";
}

/** The cloud route inside a sentence: "OpenRouter in the cloud" / "the AI server". */
export function cloudRouteInSentence(p: CloudProvider | undefined): string {
  return isOwn(p) ? OWN_IN_SENTENCE : "OpenRouter in the cloud";
}

/** Where the cloud route did the work: "in the cloud" / "on the AI server". */
export function cloudWhere(p: CloudProvider | undefined): string {
  return isOwn(p) ? `on ${OWN_IN_SENTENCE}` : "in the cloud";
}

/** The own AI server by its host, or by name while no host is set. */
export function ownServerOr(host: string | undefined): string {
  return host || OWN_IN_SENTENCE;
}

/** Setup's copy for the cloud speech card and cleanup option (D96: never "Cloud" or "online" for a Murmur server). */
export interface SetupCloudCopy {
  sttTitle: string;
  sttDesc: string;
  sttFacts: string[];
  cleanTitle: string;
  cleanDesc: string;
}

export function setupCloudCopy(p: CloudProvider | undefined): SetupCloudCopy {
  if (isOwn(p)) {
    return {
      sttTitle: OWN_AI_SERVER,
      sttDesc: "The OpenAI-compatible server you set up. Audio goes to it.",
      sttFacts: ["Needs a speech model on that server", "Set up in Settings → Engines", "Nothing to download"],
      cleanTitle: OWN_AI_SERVER,
      cleanDesc: "Your OpenAI-compatible server. Sends text, never audio.",
    };
  }
  return {
    sttTitle: "OpenRouter",
    sttDesc: "Best accuracy. Audio is sent online.",
    sttFacts: ["Needs an account key", "Pay per use, a few cents an hour of audio", "Nothing to download"],
    cleanTitle: "OpenRouter",
    cleanDesc: "A large online AI model. Best quality. Sends text, never audio.",
  };
}
